//! Large (optionally old) files in folders the user chose.

use super::clean::item_id;
use super::guard::{check_live, dispose};
use super::walk::{FindError, find_files, reachable, validate_roots};
use crate::domain::{CleanPlan, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem, Skipped};
use crate::ports::{FileSystem, Trasher};
use crate::rules::files::LARGE_FILE;
use crate::safety::is_protected;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone)]
pub struct LargeOptions {
    pub min_size: u64,
    /// Only files not modified for this many days.
    pub older_than_days: Option<u64>,
    pub now: SystemTime,
    /// Keep the biggest N (after filtering by ids).
    pub top: usize,
}

pub fn plan_large(
    fs: &dyn FileSystem,
    home: &Path,
    roots: &[PathBuf],
    opts: &LargeOptions,
    ids: Option<&[String]>,
) -> Result<CleanPlan, FindError> {
    validate_roots(roots, home)?;
    let cutoff = opts
        .older_than_days
        .map(|d| opts.now.checked_sub(Duration::from_secs(d * 86_400)).unwrap_or(SystemTime::UNIX_EPOCH));
    let min = opts.min_size;
    let walk = find_files(fs, roots, home, &|e| {
        e.disk_size >= min && cutoff.is_none_or(|c| e.modified.is_some_and(|m| m < c))
    });
    let mut items: Vec<PlanItem> = walk
        .files
        .into_iter()
        .map(|f| PlanItem { id: item_id(&f.path), category: LARGE_FILE, path: f.path, size: f.disk_size, kind: f.kind })
        .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    if let Some(ids) = ids {
        let have: BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
        if !missing.is_empty() {
            return Err(FindError::UnknownIds(missing.join(", ")));
        }
        items.retain(|i| ids.contains(&i.id));
    }
    items.truncate(opts.top);
    let skipped = walk.issues.into_iter().map(|i| Skipped { what: i.path.display().to_string(), reason: i.message }).collect();
    Ok(CleanPlan { items, skipped })
}

pub fn apply_large(
    fs: &dyn FileSystem,
    trasher: &dyn Trasher,
    home: &Path,
    roots: &[PathBuf],
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let check = || -> Result<(), String> {
                if item.category.id != LARGE_FILE.id {
                    return Err("not a large-file item".into());
                }
                if is_protected(&item.path, home) || !reachable(&item.path, roots, home) {
                    return Err("outside the searched folders".into());
                }
                check_live(fs, item)
            };
            let outcome = match check() {
                Ok(()) => dispose(trasher, item, disposal),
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
    use crate::domain::NodeKind;
    use crate::testing::{FakeFileSystem, FakeTrasher};
    use std::time::UNIX_EPOCH;

    const HOME: &str = "/Users/me";

    fn day(n: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(n * 86_400)
    }

    fn setup() -> FakeFileSystem {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Movies", 0);
        fs.file_modified("/Users/me/Movies/old.mov", 9_000, day(10));
        fs.file_modified("/Users/me/Movies/new.mov", 8_000, day(99));
        fs.file_modified("/Users/me/Movies/small.mov", 100, day(10));
        fs
    }

    fn opts() -> LargeOptions {
        LargeOptions { min_size: 1_000, older_than_days: None, now: day(100), top: 50 }
    }

    fn names(p: &CleanPlan) -> Vec<String> {
        p.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn filters_by_size_age_and_top() {
        let fs = setup();
        let roots = vec![PathBuf::from(HOME)];
        let home = Path::new(HOME);
        assert_eq!(names(&plan_large(&fs, home, &roots, &opts(), None).unwrap()), vec!["old.mov", "new.mov"]);
        let old = LargeOptions { older_than_days: Some(30), ..opts() };
        assert_eq!(names(&plan_large(&fs, home, &roots, &old, None).unwrap()), vec!["old.mov"]);
        let top = LargeOptions { top: 1, ..opts() };
        assert_eq!(names(&plan_large(&fs, home, &roots, &top, None).unwrap()), vec!["old.mov"]);
    }

    #[test]
    fn apply_refuses_tampered_items() {
        let mut fs = setup();
        fs.dir("/Users/me/Movies/Lib.photoslibrary", 0);
        fs.file("/Users/me/Movies/Lib.photoslibrary/db", 5_000);
        let roots = vec![PathBuf::from(HOME)];
        let mut p = plan_large(&fs, Path::new(HOME), &roots, &opts(), None).unwrap();
        for bad in ["/Users/me/Movies/Lib.photoslibrary/db", "/etc/hosts", "/Users/me"] {
            p.items.push(PlanItem { id: "x".into(), category: LARGE_FILE, path: bad.into(), size: 1, kind: NodeKind::File });
        }
        let t = FakeTrasher::default();
        let r = apply_large(&fs, &t, Path::new(HOME), &roots, &p, Disposal::Trash);
        assert_eq!(t.trashed().len(), 2);
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 3);
    }
}
