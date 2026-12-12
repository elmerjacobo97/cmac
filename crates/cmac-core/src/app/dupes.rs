//! Duplicate files: size -> hash of both ends -> full hash. One copy per group is kept.

use super::clean::item_id;
use super::guard::{check_live, dispose};
use super::walk::{FindError, find_files, reachable, validate_roots};
use crate::domain::{CleanPlan, CleanReport, Disposal, DupeGroup, DupesPlan, ItemOutcome, NodeKind, Outcome, PlanItem, ScanIssue, Skipped};
use crate::ports::{ContentHasher, FileCloner, FileId, FileSystem, FsEntry, Trasher};
use crate::rules::files::DUPLICATE;
use crate::safety::is_protected;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Bytes hashed at each end of a file in the cheap first pass.
const ENDS_CHUNK: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DupeKeep {
    #[default]
    Balanced,
    Oldest,
    Newest,
    Shortest,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DupeOptions<'a> {
    pub keep: DupeKeep,
    pub prefer: Option<&'a Path>,
}

/// Groups `files` by `key`, dropping groups with a single member. Files whose key
/// cannot be computed are reported in `issues`.
fn regroup<K: std::hash::Hash + Eq + Send>(
    groups: Vec<Vec<FsEntry>>,
    key: impl Fn(&FsEntry) -> std::io::Result<K> + Sync,
    issues: &Mutex<Vec<ScanIssue>>,
) -> Vec<Vec<FsEntry>> {
    groups
        .into_par_iter()
        .flat_map_iter(|group| {
            let mut by: HashMap<K, Vec<FsEntry>> = HashMap::new();
            for f in group {
                match key(&f) {
                    Ok(k) => by.entry(k).or_default().push(f),
                    Err(e) => issues.lock().unwrap().push(ScanIssue::from_io(f.path.clone(), &e)),
                }
            }
            by.into_values().filter(|g| g.len() > 1)
        })
        .collect()
}

/// Which copy stays: not in Downloads or the Trash, then the oldest, then the shortest path.
fn keeper_rank(f: &FsEntry, home: &Path) -> (bool, bool, std::time::SystemTime, usize, PathBuf) {
    let transient = f.path.starts_with(home.join("Downloads")) || f.path.starts_with(home.join(".Trash"));
    let modified = f.modified.unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    (transient, f.modified.is_none(), modified, f.path.as_os_str().len(), f.path.clone())
}

fn compare_keeper(a: &FsEntry, b: &FsEntry, home: &Path, keep: DupeKeep, prefer: Option<&Path>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if let Some(prefer) = prefer {
        let preferred = b.path.starts_with(prefer).cmp(&a.path.starts_with(prefer));
        if preferred != Ordering::Equal { return preferred; }
    }
    let by_path = || a.path.cmp(&b.path);
    match keep {
        DupeKeep::Balanced => keeper_rank(a, home).cmp(&keeper_rank(b, home)),
        DupeKeep::Oldest | DupeKeep::Newest => {
            let modified = match (a.modified, b.modified) {
                (Some(a), Some(b)) if keep == DupeKeep::Oldest => a.cmp(&b),
                (Some(a), Some(b)) => b.cmp(&a),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            };
            modified.then_with(by_path)
        }
        DupeKeep::Shortest => a.path.as_os_str().len().cmp(&b.path.as_os_str().len()).then_with(by_path),
    }
}

pub fn plan_dupes(
    fs: &dyn FileSystem,
    hasher: &dyn ContentHasher,
    home: &Path,
    roots: &[PathBuf],
    min_size: u64,
    ids: Option<&[String]>,
) -> Result<DupesPlan, FindError> {
    plan_dupes_with(fs, hasher, home, roots, min_size, ids, DupeOptions::default())
}

pub fn plan_dupes_with(
    fs: &dyn FileSystem,
    hasher: &dyn ContentHasher,
    home: &Path,
    roots: &[PathBuf],
    min_size: u64,
    ids: Option<&[String]>,
    options: DupeOptions<'_>,
) -> Result<DupesPlan, FindError> {
    validate_roots(roots, home)?;
    let min = min_size.max(1);
    let walk = find_files(fs, roots, home, &|e| e.len >= min);
    let issues = Mutex::new(walk.issues);

    // Hardlinks are one file with several names, not duplicates.
    let mut seen: HashSet<FileId> = HashSet::new();
    let mut by_len: HashMap<u64, Vec<FsEntry>> = HashMap::new();
    for f in walk.files {
        if f.nlink > 1 && f.id.is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        by_len.entry(f.len).or_default().push(f);
    }
    let candidates: Vec<Vec<FsEntry>> = by_len.into_values().filter(|g| g.len() > 1).collect();
    let candidates = regroup(candidates, |f| hasher.hash_ends(&f.path, ENDS_CHUNK), &issues);
    let same = regroup(candidates, |f| hasher.hash_full(&f.path), &issues);

    let mut groups: Vec<DupeGroup> = same
        .into_iter()
        .map(|mut g| {
            g.sort_by(|a, b| compare_keeper(a, b, home, options.keep, options.prefer));
            let keep = g.remove(0);
            DupeGroup { size: keep.disk_size, keep: keep.path, copies: g.into_iter().map(|f| f.path).collect() }
        })
        .collect();

    let mut items: Vec<PlanItem> = groups
        .iter()
        .flat_map(|g| {
            g.copies.iter().map(|p| PlanItem { id: item_id(p), category: DUPLICATE, path: p.clone(), size: g.size, kind: NodeKind::File })
        })
        .collect();
    if let Some(ids) = ids {
        let have: BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
        if !missing.is_empty() {
            return Err(FindError::UnknownIds(missing.join(", ")));
        }
        items.retain(|i| ids.contains(&i.id));
        let chosen: HashSet<&Path> = items.iter().map(|i| i.path.as_path()).collect();
        for g in &mut groups {
            g.copies.retain(|p| chosen.contains(p.as_path()));
        }
        groups.retain(|g| !g.copies.is_empty());
    }
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    groups.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then_with(|| a.keep.cmp(&b.keep)));

    let mut issues = issues.into_inner().unwrap();
    issues.sort_by(|a, b| a.path.cmp(&b.path));
    let skipped = issues.iter().map(|i| Skipped { what: i.path.display().to_string(), reason: i.message.clone() }).collect();
    Ok(DupesPlan { groups, plan: CleanPlan { items, skipped }, issues })
}

/// Removes the planned copies. Right before each removal the kept copy must still exist
/// with the same contents, so the last copy of a file can never be removed.
pub fn apply_dupes(
    fs: &dyn FileSystem,
    hasher: &dyn ContentHasher,
    trasher: &dyn Trasher,
    home: &Path,
    roots: &[PathBuf],
    dp: &DupesPlan,
    disposal: Disposal,
) -> CleanReport {
    apply_dupes_with(fs, hasher, home, roots, dp, disposal, |item, _, _| dispose(trasher, item, disposal))
}

pub fn apply_dupe_clones(
    fs: &dyn FileSystem,
    hasher: &dyn ContentHasher,
    cloner: &dyn FileCloner,
    home: &Path,
    roots: &[PathBuf],
    dp: &DupesPlan,
) -> CleanReport {
    apply_dupes_with(fs, hasher, home, roots, dp, Disposal::Permanent, |item, keep, hash| {
        match cloner.clone_over(keep, &item.path, hash) {
            Ok(()) => Outcome::Done(None),
            Err(e) => Outcome::Failed(e.to_string()),
        }
    })
}

fn apply_dupes_with(
    fs: &dyn FileSystem,
    hasher: &dyn ContentHasher,
    home: &Path,
    roots: &[PathBuf],
    dp: &DupesPlan,
    disposal: Disposal,
    apply: impl Fn(&PlanItem, &Path, [u8; 32]) -> Outcome,
) -> CleanReport {
    let keep_for: HashMap<&Path, &Path> =
        dp.groups.iter().flat_map(|g| g.copies.iter().map(move |c| (c.as_path(), g.keep.as_path()))).collect();
    let removing: HashSet<&Path> = dp.plan.items.iter().map(|i| i.path.as_path()).collect();

    let check = |item: &PlanItem| -> Result<(&Path, [u8; 32]), String> {
        let keep = *keep_for.get(item.path.as_path()).ok_or("not a planned duplicate")?;
        if keep == item.path || removing.contains(keep) {
            return Err("its kept copy is also being removed".into());
        }
        if is_protected(&item.path, home) || !reachable(&item.path, roots, home) {
            return Err("outside the searched folders".into());
        }
        check_live(fs, item)?;
        let (a, b) = match (fs.stat(&item.path), fs.stat(keep)) {
            (Ok(a), Ok(b)) if b.kind == NodeKind::File => (a, b),
            _ => return Err(format!("the kept copy {} is gone", keep.display())),
        };
        if a.id.is_some() && a.id == b.id {
            return Err("same file as the kept copy (hardlink)".into());
        }
        if a.len != b.len {
            return Err("no longer identical to the kept copy".into());
        }
        let (Ok(a_hash), Ok(b_hash)) = (hasher.hash_full(&item.path), hasher.hash_full(keep)) else {
            return Err("no longer identical to the kept copy".into());
        };
        if a_hash != b_hash {
            return Err("no longer identical to the kept copy".into());
        }
        Ok((keep, b_hash))
    };

    let outcomes = dp
        .plan
        .items
        .iter()
        .map(|item| {
            let outcome = match check(item) {
                Ok((keep, hash)) => apply(item, keep, hash),
                Err(why) => Outcome::Skipped(why),
            };
            ItemOutcome { item: item.clone(), outcome }
        })
        .collect();
    CleanReport { disposal, outcomes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeFileCloner, FakeFileSystem, FakeHasher, FakeTrasher};
    use std::time::{Duration, UNIX_EPOCH};

    const HOME: &str = "/Users/me";

    fn day(n: u64) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(n * 86_400)
    }

    fn roots() -> Vec<PathBuf> {
        vec![PathBuf::from(HOME)]
    }

    /// a.bin (Documents, old), b.bin (Downloads), c.bin (Documents, newer) share content;
    /// d.bin has the same size but different content.
    fn setup() -> (FakeFileSystem, FakeHasher) {
        let mut fs = FakeFileSystem::new();
        let mut h = FakeHasher::default();
        for d in [HOME, "/Users/me/Documents", "/Users/me/Downloads"] {
            fs.dir(d, 0);
        }
        fs.file_modified("/Users/me/Documents/a.bin", 5_000_000, day(10));
        fs.file_modified("/Users/me/Downloads/b.bin", 5_000_000, day(1));
        fs.file_modified("/Users/me/Documents/c.bin", 5_000_000, day(20));
        fs.file_modified("/Users/me/Documents/d.bin", 5_000_000, day(5));
        for f in ["/Users/me/Documents/a.bin", "/Users/me/Downloads/b.bin", "/Users/me/Documents/c.bin"] {
            h.content(f, b"same bytes");
        }
        h.content("/Users/me/Documents/d.bin", b"other byte");
        (fs, h)
    }

    fn plan(fs: &FakeFileSystem, h: &FakeHasher) -> DupesPlan {
        plan_dupes(fs, h, Path::new(HOME), &roots(), 1_000_000, None).unwrap()
    }

    #[test]
    fn finds_identical_files_and_keeps_the_best_copy() {
        let (fs, h) = setup();
        let p = plan(&fs, &h);
        assert_eq!(p.groups.len(), 1, "same size but different content is not a duplicate");
        let g = &p.groups[0];
        assert_eq!(g.keep, PathBuf::from("/Users/me/Documents/a.bin"), "oldest outside Downloads");
        assert_eq!(g.wasted(), 10_000_000);
        let mut items: Vec<_> = p.plan.items.iter().map(|i| i.path.display().to_string()).collect();
        items.sort();
        assert_eq!(items, vec!["/Users/me/Documents/c.bin", "/Users/me/Downloads/b.bin"]);
    }

    #[test]
    fn keeper_policy_and_preferred_folder_override_the_default_rank() {
        let (fs, h) = setup();
        let newest = plan_dupes_with(&fs, &h, Path::new(HOME), &roots(), 1, None,
            DupeOptions { keep: DupeKeep::Newest, ..Default::default() }).unwrap();
        assert_eq!(newest.groups[0].keep, PathBuf::from("/Users/me/Documents/c.bin"));
        let oldest = plan_dupes_with(&fs, &h, Path::new(HOME), &roots(), 1, None,
            DupeOptions { keep: DupeKeep::Oldest, ..Default::default() }).unwrap();
        assert_eq!(oldest.groups[0].keep, PathBuf::from("/Users/me/Downloads/b.bin"));
        let preferred = plan_dupes_with(&fs, &h, Path::new(HOME), &roots(), 1, None,
            DupeOptions { keep: DupeKeep::Balanced, prefer: Some(Path::new("/Users/me/Downloads")) }).unwrap();
        assert_eq!(preferred.groups[0].keep, PathBuf::from("/Users/me/Downloads/b.bin"));
    }

    #[test]
    fn shortest_keeper_uses_the_shortest_path() {
        let mut fs = FakeFileSystem::new();
        let mut h = FakeHasher::default();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/much-longer-folder", 0);
        fs.file("/Users/me/a", 5_000_000);
        fs.file("/Users/me/much-longer-folder/b", 5_000_000);
        h.content("/Users/me/a", b"same");
        h.content("/Users/me/much-longer-folder/b", b"same");
        let p = plan_dupes_with(&fs, &h, Path::new(HOME), &roots(), 1, None,
            DupeOptions { keep: DupeKeep::Shortest, ..Default::default() }).unwrap();
        assert_eq!(p.groups[0].keep, PathBuf::from("/Users/me/a"));
    }

    #[test]
    fn hardlinks_are_not_duplicates_and_small_files_are_ignored() {
        let mut fs = FakeFileSystem::new();
        let mut h = FakeHasher::default();
        fs.dir(HOME, 0);
        fs.hardlink("/Users/me/x", "/Users/me/y", 5_000_000, 1, 42);
        h.content("/Users/me/x", b"z");
        h.content("/Users/me/y", b"z");
        fs.file("/Users/me/s1", 10);
        fs.file("/Users/me/s2", 10);
        h.content("/Users/me/s1", b"q");
        h.content("/Users/me/s2", b"q");
        let p = plan_dupes(&fs, &h, Path::new(HOME), &roots(), 1_000_000, None).unwrap();
        assert!(p.groups.is_empty());
    }

    #[test]
    fn ids_filter_items_and_groups() {
        let (fs, h) = setup();
        let all = plan(&fs, &h);
        let id = all.plan.items[0].id.clone();
        let p = plan_dupes(&fs, &h, Path::new(HOME), &roots(), 1_000_000, Some(std::slice::from_ref(&id))).unwrap();
        assert_eq!(p.plan.items.len(), 1);
        assert_eq!(p.groups[0].copies.len(), 1);
        assert!(matches!(
            plan_dupes(&fs, &h, Path::new(HOME), &roots(), 1_000_000, Some(&["c-0000000000".to_string()][..])),
            Err(FindError::UnknownIds(_))
        ));
    }

    #[test]
    fn apply_keeps_one_copy() {
        let (fs, h) = setup();
        let p = plan(&fs, &h);
        let t = FakeTrasher::default();
        let r = apply_dupes(&fs, &h, &t, Path::new(HOME), &roots(), &p, Disposal::Trash);
        assert_eq!(r.count(|o| o.is_done()), 2);
        assert!(!t.trashed().contains(&PathBuf::from("/Users/me/Documents/a.bin")));
    }

    #[test]
    fn clone_mode_keeps_duplicate_paths() {
        let (fs, h) = setup();
        let p = plan(&fs, &h);
        let cloner = FakeFileCloner::default();
        let r = apply_dupe_clones(&fs, &h, &cloner, Path::new(HOME), &roots(), &p);
        assert_eq!(r.count(Outcome::is_done), 2);
        assert_eq!(cloner.cloned().len(), 2);
    }

    #[test]
    fn apply_refuses_when_the_kept_copy_changed_or_vanished() {
        let (fs, mut h) = setup();
        let p = plan(&fs, &h);
        h.content("/Users/me/Documents/a.bin", b"edited!!!!");
        let t = FakeTrasher::default();
        let r = apply_dupes(&fs, &h, &t, Path::new(HOME), &roots(), &p, Disposal::Trash);
        assert!(t.trashed().is_empty());
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 2);

        let (_, h) = setup();
        let mut gone = FakeFileSystem::new();
        gone.dir(HOME, 0);
        gone.dir("/Users/me/Documents", 0);
        gone.dir("/Users/me/Downloads", 0);
        gone.file("/Users/me/Downloads/b.bin", 5_000_000);
        gone.file("/Users/me/Documents/c.bin", 5_000_000);
        let t = FakeTrasher::default();
        apply_dupes(&gone, &h, &t, Path::new(HOME), &roots(), &p, Disposal::Trash);
        assert!(t.trashed().is_empty(), "the kept copy is gone: keep everything");
    }

    #[test]
    fn apply_refuses_tampered_plans() {
        let (fs, h) = setup();
        let mut p = plan(&fs, &h);
        // Removing the keeper too would delete every copy.
        let keep = p.groups[0].keep.clone();
        p.groups[0].copies.push(keep.clone());
        p.plan.items.push(PlanItem { id: "x".into(), category: DUPLICATE, path: keep, size: 1, kind: NodeKind::File });
        let t = FakeTrasher::default();
        apply_dupes(&fs, &h, &t, Path::new(HOME), &roots(), &p, Disposal::Trash);
        assert!(t.trashed().is_empty());

        // An item outside the searched folders.
        let (fs, h) = setup();
        let p = plan(&fs, &h);
        let t = FakeTrasher::default();
        apply_dupes(&fs, &h, &t, Path::new(HOME), &[PathBuf::from("/Users/me/Documents")], &p, Disposal::Trash);
        assert_eq!(t.trashed(), vec![PathBuf::from("/Users/me/Documents/c.bin")]);
    }
}
