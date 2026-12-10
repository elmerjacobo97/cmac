//! Clean use cases: `plan_clean` decides what could go, `apply_clean` removes it.
//!
//! Nothing is removed by `plan_clean`. `apply_clean` re-checks every item against the
//! live file system right before acting, so a stale or hand-edited plan cannot reach
//! a protected path.

use super::guard::{check_live, dispose};
use super::live::Liveness;
use super::projects::{find_artifacts, idle_since};
use super::scan::{ScanOptions, scan};
use crate::domain::{
    Category, CleanPlan, CleanPolicy, CleanReport, Disposal, ItemOutcome, NodeKind, Outcome, PlanItem, Risk,
    Skipped,
};
use crate::ports::{AppInspector, FileSystem, FsEntry, ProgressSink, Trasher};
use crate::rules::{Rule, projects};
use crate::safety::{is_protected, is_within_allowed_roots};
use rayon::prelude::*;
use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone)]
pub struct Selection {
    /// Explicit categories. Empty means "every safe category".
    pub categories: Vec<String>,
    /// Restrict to these item ids (from a previous dry run).
    pub ids: Option<Vec<String>>,
    /// Folders to search for project artifacts.
    pub projects: Vec<PathBuf>,
    /// Overrides the age threshold of age-based categories (Downloads).
    pub older_than_days: Option<u64>,
    pub disposal: Disposal,
    pub now: SystemTime,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CleanError {
    #[error("unknown category {id:?}; valid categories: {valid}")]
    UnknownCategory { id: String, valid: String },
    #[error("unknown item id(s): {0}. Run a dry run (without --apply) to list current ids")]
    UnknownIds(String),
    #[error("category {0:?} is already the Trash; emptying it is permanent, use --permanent")]
    NeedsPermanent(String),
}

/// Where a category's items come from.
enum Source<'a> {
    Rule(&'a Rule),
    Project(Category),
}

impl Source<'_> {
    fn category(&self) -> Category {
        match self {
            Source::Rule(r) => r.category,
            Source::Project(c) => *c,
        }
    }
    fn policy(&self) -> CleanPolicy {
        match self {
            Source::Rule(r) => r.clean,
            Source::Project(_) => CleanPolicy::Whole,
        }
    }
}

fn all_sources(rules: &[Rule]) -> Vec<Source<'_>> {
    rules.iter().map(Source::Rule).chain(projects::ALL.iter().copied().map(Source::Project)).collect()
}

/// Stable id: `c-` + 10 hex digits of FNV-1a(path bytes).
pub fn item_id(path: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.as_os_str().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("c-{:010x}", h & 0xff_ffff_ffff)
}

pub fn plan_clean(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    home: &Path,
    rules: &[Rule],
    sel: &Selection,
    progress: &dyn ProgressSink,
) -> Result<CleanPlan, CleanError> {
    let sources = all_sources(rules);
    let mut plan = CleanPlan::default();

    // ---- 1. which categories are in play
    let explicit = !sel.categories.is_empty();
    let mut chosen: Vec<&Source<'_>> = Vec::new();
    if explicit {
        for id in &sel.categories {
            let Some(src) = sources.iter().find(|s| s.category().id == id) else {
                let valid = sources.iter().map(|s| s.category().id).collect::<Vec<_>>().join(", ");
                return Err(CleanError::UnknownCategory { id: id.clone(), valid });
            };
            if src.policy() == CleanPolicy::Never {
                plan.skipped.push(Skipped {
                    what: src.category().id.to_string(),
                    reason: format!("not cleaned by cmac. {}", src.category().hint),
                });
                continue;
            }
            if src.category().id == "trash" && sel.disposal != Disposal::Permanent {
                return Err(CleanError::NeedsPermanent(id.clone()));
            }
            chosen.push(src);
        }
    } else {
        for src in &sources {
            let c = src.category();
            let wanted = if sel.ids.is_some() {
                // Resolving explicit ids: any removable category may hold them.
                src.policy() != CleanPolicy::Never && (c.id != "trash" || sel.disposal == Disposal::Permanent)
            } else {
                c.risk == Risk::Safe && src.policy() != CleanPolicy::Never
            };
            if wanted {
                chosen.push(src);
            }
        }
    }

    // ---- 2. candidates
    let mut candidates: Vec<(Category, PathBuf, NodeKind)> = Vec::new();
    let all_locations: Vec<(&'static str, PathBuf)> = rules
        .iter()
        .flat_map(|r| r.locations.iter().map(move |l| (r.category.id, home.join(l))))
        .collect();

    for src in &chosen {
        match src {
            Source::Rule(rule) => collect_children(fs, home, rule, &all_locations, sel, &mut candidates, &mut plan),
            Source::Project(cat) => {
                if sel.projects.is_empty() {
                    if explicit {
                        plan.skipped.push(Skipped {
                            what: cat.id.to_string(),
                            reason: "project category: pass --projects <DIR> to search".into(),
                        });
                    }
                    continue;
                }
                for root in &sel.projects {
                    let search = find_artifacts(fs, root);
                    for f in search.found.into_iter().filter(|f| f.category.id == cat.id) {
                        // With --older-than-days, artifacts of projects still being worked on stay.
                        if let Some(days) = sel.older_than_days
                            && let Some(project) = f.path.parent()
                            && !idle_since(fs, project, days_before(sel.now, days))
                        {
                            let reason = format!("its project changed in the last {days} days");
                            plan.skipped.push(Skipped { what: f.path.display().to_string(), reason });
                            continue;
                        }
                        candidates.push((f.category, f.path, NodeKind::Dir));
                    }
                }
            }
        }
    }

    // ---- 3. drop anything nested inside another candidate (its parent already covers it)
    candidates.sort_by(|a, b| a.1.cmp(&b.1));
    candidates.dedup_by(|b, a| a.1 == b.1);
    let mut kept: Vec<(Category, PathBuf, NodeKind)> = Vec::new();
    for c in candidates {
        if kept.last().is_some_and(|last| c.1.starts_with(&last.1)) {
            continue;
        }
        kept.push(c);
    }

    // ---- 4. measure
    let leaf = ScanOptions { depth: 0, top_files: 0, ..Default::default() };
    let mut items: Vec<PlanItem> = kept
        .into_par_iter()
        .filter_map(|(category, path, kind)| {
            let size = scan(fs, &path, &leaf, progress).ok()?.total_size;
            (size > 0).then(|| PlanItem { id: item_id(&path), category, path, size, kind })
        })
        .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));

    // ---- 5. restrict to requested ids
    if let Some(ids) = &sel.ids {
        let have: BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
        if !missing.is_empty() {
            return Err(CleanError::UnknownIds(missing.join(", ")));
        }
        items.retain(|i| ids.contains(&i.id));
    }

    // ---- 6. leave out what is in use (open files, or the owning app is running)
    let live = Liveness::probe(fs, inspector, home, &items);
    items.retain(|i| match live.check(&i.path) {
        Ok(()) => true,
        Err(reason) => {
            plan.skipped.push(Skipped { what: i.path.display().to_string(), reason });
            false
        }
    });

    plan.items = items;
    Ok(plan)
}

fn collect_children(
    fs: &dyn FileSystem,
    home: &Path,
    rule: &Rule,
    all_locations: &[(&'static str, PathBuf)],
    sel: &Selection,
    out: &mut Vec<(Category, PathBuf, NodeKind)>,
    plan: &mut CleanPlan,
) {
    let id = rule.category.id;
    let cutoff = rule
        .old_after_days
        .map(|d| days_before(sel.now, sel.older_than_days.unwrap_or(d)));

    for rel in rule.locations {
        let root = home.join(rel);
        match fs.stat(&root) {
            Ok(e) if e.kind == NodeKind::Symlink => {
                plan.skipped.push(Skipped {
                    what: root.display().to_string(),
                    reason: "location is a symlink; refusing to follow it".into(),
                });
                continue;
            }
            Ok(e) if e.kind != NodeKind::Dir => continue,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                plan.skipped.push(Skipped { what: root.display().to_string(), reason: e.to_string() });
                continue;
            }
        }
        let Ok(listing) = fs.read_dir(&root) else {
            plan.skipped.push(Skipped { what: root.display().to_string(), reason: "cannot read directory".into() });
            continue;
        };
        for child in listing.entries {
            // A child that is, or contains, another category's location belongs to that category.
            if all_locations.iter().any(|(owner, l)| *owner != id && l.starts_with(&child.path)) {
                continue;
            }
            if let Some(cutoff) = cutoff
                && !newest_mtime(fs, &child).is_some_and(|m| m < cutoff)
            {
                continue;
            }
            out.push((rule.category, child.path, child.kind));
        }
    }
}

fn days_before(now: SystemTime, days: u64) -> SystemTime {
    now.checked_sub(Duration::from_secs(days.saturating_mul(86_400))).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Most recent modification time in a subtree (files only; `None` if unknown).
fn newest_mtime(fs: &dyn FileSystem, e: &FsEntry) -> Option<SystemTime> {
    if e.kind != NodeKind::Dir {
        return e.modified;
    }
    let listing = fs.read_dir(&e.path).ok()?;
    let mut newest = e.modified;
    for c in &listing.entries {
        // An unreadable/unknown child means we cannot prove the folder is old.
        let m = newest_mtime(fs, c)?;
        newest = Some(newest.map_or(m, |n| n.max(m)));
    }
    newest
}

/// Checks that make `apply_clean` safe even if the plan is stale or tampered with.
fn check_item(
    fs: &dyn FileSystem,
    live: &Liveness,
    home: &Path,
    roots: &[PathBuf],
    rules: &[Rule],
    item: &PlanItem,
) -> Result<(), String> {
    if is_protected(&item.path, home) {
        return Err("protected path".into());
    }
    if !is_within_allowed_roots(&item.path, roots) {
        return Err("outside the allowed folders (home or --projects)".into());
    }
    if rules.iter().flat_map(|r| r.locations).any(|l| home.join(l) == item.path) {
        return Err("is a category location itself; only its contents may be removed".into());
    }
    check_live(fs, item)?;
    live.check(&item.path)
}

#[allow(clippy::too_many_arguments)] // the ports plus the plan inputs; a struct would only rename them
pub fn apply_clean(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    trasher: &dyn Trasher,
    home: &Path,
    project_roots: &[PathBuf],
    rules: &[Rule],
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    let mut roots = vec![home.to_path_buf()];
    roots.extend(project_roots.iter().cloned());
    // Probed right before acting: an app launched since the dry run still blocks its cache.
    let live = Liveness::probe(fs, inspector, home, &plan.items);

    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let outcome = match check_item(fs, &live, home, &roots, rules, item) {
                Err(why) => Outcome::Skipped(why),
                Ok(()) => dispose(trasher, item, disposal),
            };
            ItemOutcome { item: item.clone(), outcome }
        })
        .collect();
    CleanReport { disposal, outcomes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::NoProgress;
    use crate::rules::CATALOG;
    use crate::testing::{FakeAppInspector, FakeFileSystem, FakeTrasher};
    use std::time::UNIX_EPOCH;

    const HOME: &str = "/Users/me";

    fn sel() -> Selection {
        Selection {
            categories: vec![],
            ids: None,
            projects: vec![],
            older_than_days: None,
            disposal: Disposal::Trash,
            now: UNIX_EPOCH + Duration::from_secs(100 * 86_400),
        }
    }

    fn day(n: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(n * 86_400)
    }

    fn plan(fs: &FakeFileSystem, s: &Selection) -> Result<CleanPlan, CleanError> {
        plan_clean(fs, &FakeAppInspector::default(), Path::new(HOME), CATALOG, s, &NoProgress)
    }

    fn base() -> FakeFileSystem {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Library", 0);
        fs.dir("/Users/me/Library/Caches", 0);
        fs.dir("/Users/me/Library/Caches/com.app.a", 0);
        fs.file("/Users/me/Library/Caches/com.app.a/blob", 5_000);
        fs.dir("/Users/me/Library/Caches/com.app.b", 0);
        fs.file("/Users/me/Library/Caches/com.app.b/blob", 2_000);
        fs.dir("/Users/me/.cache", 0); // review category
        fs.file("/Users/me/.cache/model.bin", 90_000);
        fs
    }

    #[test]
    fn default_plan_is_children_of_safe_categories_only() {
        let p = plan(&base(), &sel()).unwrap();
        let paths: Vec<_> = p.items.iter().map(|i| i.path.display().to_string()).collect();
        assert_eq!(paths, vec!["/Users/me/Library/Caches/com.app.a", "/Users/me/Library/Caches/com.app.b"]);
        assert!(p.items.iter().all(|i| i.category.risk == Risk::Safe));
        assert_eq!(p.total(), 7_000);
    }

    #[test]
    fn review_category_needs_explicit_request() {
        let s = Selection { categories: vec!["dot-cache".into()], ..sel() };
        let p = plan(&base(), &s).unwrap();
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].category.id, "dot-cache");
    }

    #[test]
    fn never_categories_are_refused_with_the_hint() {
        let mut fs = base();
        fs.dir("/Users/me/Library/Containers", 0);
        fs.dir("/Users/me/Library/Containers/com.docker.docker", 0);
        fs.dir("/Users/me/Library/Containers/com.docker.docker/Data", 0);
        fs.file("/Users/me/Library/Containers/com.docker.docker/Data/vm.img", 9_000);
        let s = Selection { categories: vec!["docker-data".into()], ..sel() };
        let p = plan(&fs, &s).unwrap();
        assert!(p.items.is_empty());
        assert!(p.skipped[0].reason.contains("docker system prune"));
    }

    #[test]
    fn unknown_category_lists_valid_ones() {
        let s = Selection { categories: vec!["nope".into()], ..sel() };
        let e = plan(&base(), &s).unwrap_err();
        assert!(matches!(e, CleanError::UnknownCategory { ref valid, .. } if valid.contains("user-caches")));
    }

    #[test]
    fn trash_category_requires_permanent() {
        let s = Selection { categories: vec!["trash".into()], ..sel() };
        assert_eq!(plan(&base(), &s).unwrap_err(), CleanError::NeedsPermanent("trash".into()));
        let s = Selection { disposal: Disposal::Permanent, ..s };
        assert!(plan(&base(), &s).is_ok());
    }

    #[test]
    fn location_roots_are_never_items() {
        let p = plan(&base(), &sel()).unwrap();
        assert!(p.items.iter().all(|i| i.path != Path::new("/Users/me/Library/Caches")));
    }

    #[test]
    fn child_that_holds_another_categorys_location_is_left_to_that_category() {
        let mut fs = base();
        fs.dir("/Users/me/Library/Caches/Homebrew", 0);
        fs.file("/Users/me/Library/Caches/Homebrew/bottle", 8_000);
        let p = plan(&fs, &sel()).unwrap();
        // Homebrew dir is not a user-caches item; its contents are homebrew-cache items.
        assert!(!p.items.iter().any(|i| i.path == Path::new("/Users/me/Library/Caches/Homebrew")));
        assert!(p.items.iter().any(|i| i.path == Path::new("/Users/me/Library/Caches/Homebrew/bottle")));
    }

    #[test]
    fn downloads_only_old_entries() {
        let mut fs = base();
        fs.dir("/Users/me/Downloads", 0);
        fs.file_modified("/Users/me/Downloads/old.dmg", 4_000, day(10)); // 90 days
        fs.file_modified("/Users/me/Downloads/new.dmg", 4_000, day(95)); // 5 days
        fs.dir("/Users/me/Downloads/mixed", 0);
        fs.file_modified("/Users/me/Downloads/mixed/a", 1_000, day(1));
        fs.file_modified("/Users/me/Downloads/mixed/b", 1_000, day(99)); // keeps the folder "new"
        let s = Selection { categories: vec!["downloads".into()], ..sel() };
        let p = plan(&fs, &s).unwrap();
        let names: Vec<_> = p.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["old.dmg"]);
        let s = Selection { older_than_days: Some(1), ..s };
        assert_eq!(plan(&fs, &s).unwrap().items.len(), 2, "old.dmg and new.dmg; mixed still has a 1-day-old file");
    }

    #[test]
    fn ids_are_stable_and_filter_the_plan() {
        let a = plan(&base(), &sel()).unwrap();
        let b = plan(&base(), &sel()).unwrap();
        assert_eq!(a.items[0].id, b.items[0].id);
        let want = a.items[1].id.clone();
        let s = Selection { ids: Some(vec![want.clone()]), ..sel() };
        let p = plan(&base(), &s).unwrap();
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].id, want);
    }

    #[test]
    fn ids_can_pick_items_from_review_categories() {
        let all = plan(&base(), &Selection { categories: vec!["dot-cache".into()], ..sel() }).unwrap();
        let id = all.items[0].id.clone();
        let p = plan(&base(), &Selection { ids: Some(vec![id.clone()]), ..sel() }).unwrap();
        assert_eq!(p.items[0].id, id);
    }

    #[test]
    fn unknown_ids_are_an_error() {
        let s = Selection { ids: Some(vec!["c-0000000000".into()]), ..sel() };
        assert!(matches!(plan(&base(), &s).unwrap_err(), CleanError::UnknownIds(_)));
    }

    #[test]
    fn symlinked_location_is_not_followed() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.symlink("/Users/me/.npm", 10);
        let p = plan(&fs, &Selection { categories: vec!["npm-cache".into()], ..sel() }).unwrap();
        assert!(p.items.is_empty());
        assert!(p.skipped[0].reason.contains("symlink"));
    }

    #[test]
    fn project_artifacts_need_projects_and_are_removed_whole() {
        let mut fs = base();
        fs.dir("/work", 0);
        fs.dir("/work/app", 0);
        fs.dir("/work/app/node_modules", 0);
        fs.file("/work/app/node_modules/x", 50_000);
        assert!(plan(&fs, &sel()).unwrap().items.iter().all(|i| !i.path.starts_with("/work")));
        let s = Selection { projects: vec!["/work".into()], ..sel() };
        let p = plan(&fs, &s).unwrap();
        assert_eq!(p.items[0].path, Path::new("/work/app/node_modules"));
        assert_eq!(p.items[0].category.id, "project-node-modules");
    }

    // ---------------- apply ----------------

    fn apply(fs: &FakeFileSystem, t: &FakeTrasher, plan: &CleanPlan, d: Disposal) -> CleanReport {
        apply_clean(fs, &FakeAppInspector::default(), t, Path::new(HOME), &[], CATALOG, plan, d)
    }

    #[test]
    fn apply_trashes_by_default_and_reports_bytes() {
        let fs = base();
        let p = plan(&fs, &sel()).unwrap();
        let t = FakeTrasher::default();
        let r = apply(&fs, &t, &p, Disposal::Trash);
        assert_eq!(r.done_bytes(), 7_000);
        assert_eq!(t.trashed().len(), 2);
        assert!(t.removed().is_empty());
    }

    #[test]
    fn apply_permanent_routes_to_remove() {
        let fs = base();
        let p = plan(&fs, &sel()).unwrap();
        let t = FakeTrasher::default();
        apply(&fs, &t, &p, Disposal::Permanent);
        assert_eq!(t.removed().len(), 2);
        assert!(t.trashed().is_empty());
    }

    #[test]
    fn apply_skips_items_that_vanished_or_changed_type() {
        let fs = base();
        let p = plan(&fs, &sel()).unwrap();
        let mut later = FakeFileSystem::new();
        later.dir(HOME, 0);
        later.dir("/Users/me/Library/Caches", 0);
        later.file("/Users/me/Library/Caches/com.app.a", 5_000); // was a dir
        let t = FakeTrasher::default();
        let r = apply(&later, &t, &p, Disposal::Trash);
        assert!(t.trashed().is_empty());
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 2);
    }

    #[test]
    fn apply_refuses_tampered_plan_items() {
        let fs = base();
        let mut p = plan(&fs, &sel()).unwrap();
        let cat = p.items[0].category;
        for bad in ["/Users/me/Documents", "/Users/me", "/System/Library", "/Users/me2/x", "/Users/me/../etc", "/Users/me/Library/Caches"] {
            p.items.push(PlanItem { id: "x".into(), category: cat, path: bad.into(), size: 1, kind: NodeKind::Dir });
        }
        let mut fs2 = base();
        for d in ["/Users/me/Documents", "/System", "/System/Library", "/Users/me2", "/Users/me2/x"] {
            fs2.dir(d, 0);
        }
        let t = FakeTrasher::default();
        let r = apply(&fs2, &t, &p, Disposal::Trash);
        let trashed = t.trashed();
        assert_eq!(
            trashed,
            vec![
                PathBuf::from("/Users/me/Library/Caches/com.app.a"),
                PathBuf::from("/Users/me/Library/Caches/com.app.b")
            ]
        );
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 6);
    }

    #[test]
    fn one_failure_does_not_stop_the_rest() {
        let fs = base();
        let p = plan(&fs, &sel()).unwrap();
        let t = FakeTrasher::default();
        t.fail_on("/Users/me/Library/Caches/com.app.a");
        let r = apply(&fs, &t, &p, Disposal::Trash);
        assert_eq!(r.count(|o| matches!(o, Outcome::Failed(_))), 1);
        assert_eq!(r.count(|o| *o == Outcome::Done), 1);
        assert_eq!(r.done_bytes(), 2_000);
    }

    #[test]
    fn project_items_require_their_root_to_be_allowed() {
        let mut fs = base();
        fs.dir("/work", 0);
        fs.dir("/work/app", 0);
        fs.dir("/work/app/node_modules", 0);
        fs.file("/work/app/node_modules/x", 50_000);
        let s = Selection { projects: vec!["/work".into()], ..sel() };
        let p = plan(&fs, &s).unwrap();
        let t = FakeTrasher::default();
        // Without passing /work as an allowed root, the item is refused.
        let r = apply_clean(&fs, &FakeAppInspector::default(), &t, Path::new(HOME), &[], CATALOG, &p, Disposal::Trash);
        assert!(r.outcomes.iter().any(|o| o.item.path.starts_with("/work") && matches!(o.outcome, Outcome::Skipped(_))));
        let t = FakeTrasher::default();
        apply_clean(&fs, &FakeAppInspector::default(), &t, Path::new(HOME), &["/work".into()], CATALOG, &p, Disposal::Trash);
        assert!(t.trashed().iter().any(|p| p.starts_with("/work/app/node_modules")));
    }

    // ---------------- in use ----------------

    /// `base()` plus an installed app `A.app` (com.app.a) whose cache is `Caches/com.app.a`.
    fn with_app() -> (FakeFileSystem, FakeAppInspector) {
        let mut fs = base();
        fs.dir("/Applications", 0);
        fs.dir("/Applications/A.app", 0);
        let mut ins = FakeAppInspector::default();
        ins.app("/Applications/A.app", "com.app.a", Some("App A"));
        (fs, ins)
    }

    fn names(p: &CleanPlan) -> Vec<String> {
        p.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    fn plan_with(fs: &FakeFileSystem, ins: &FakeAppInspector, s: &Selection) -> CleanPlan {
        plan_clean(fs, ins, Path::new(HOME), CATALOG, s, &NoProgress).unwrap()
    }

    #[test]
    fn cache_of_a_running_app_is_skipped() {
        let (fs, ins) = with_app();
        assert_eq!(names(&plan_with(&fs, &ins, &sel())), ["com.app.a", "com.app.b"]);
        ins.run("/Applications/A.app/Contents/MacOS/A");
        let p = plan_with(&fs, &ins, &sel());
        assert_eq!(names(&p), ["com.app.b"]);
        assert!(p.skipped.iter().any(|s| s.what.ends_with("com.app.a") && s.reason == "App A is running; quit it first"));
    }

    #[test]
    fn helper_caches_follow_their_app_and_by_name_matches() {
        let (mut fs, mut ins) = with_app();
        fs.dir("/Users/me/Library/Caches/com.app.a.helper", 0);
        fs.file("/Users/me/Library/Caches/com.app.a.helper/x", 1_000);
        fs.dir("/Users/me/Library/Caches/Firefox", 0);
        fs.file("/Users/me/Library/Caches/Firefox/x", 1_000);
        fs.dir("/Applications/Firefox.app", 0);
        ins.app("/Applications/Firefox.app", "org.mozilla.firefox", Some("Firefox"));
        ins.run("/Applications/A.app/Contents/MacOS/A");
        ins.run("/Applications/Firefox.app/Contents/MacOS/firefox");
        assert_eq!(names(&plan_with(&fs, &ins, &sel())), ["com.app.b"]);
    }

    #[test]
    fn editor_caches_are_skipped_while_the_editor_runs() {
        let (mut fs, mut ins) = with_app();
        let support = "/Users/me/Library/Application Support";
        for d in [support.into(), format!("{support}/Cursor"), format!("{support}/Cursor/CachedData"), format!("{support}/Cursor/CachedData/abc")] {
            fs.dir(&d, 0);
        }
        fs.file(&format!("{support}/Cursor/CachedData/abc/x"), 1_000);
        fs.dir("/Applications/Cursor.app", 0);
        ins.app("/Applications/Cursor.app", "com.todesktop.230313mzl4w4u92", Some("Cursor"));
        assert!(names(&plan_with(&fs, &ins, &sel())).contains(&"abc".to_string()));
        ins.run("/Applications/Cursor.app/Contents/MacOS/Cursor");
        let p = plan_with(&fs, &ins, &sel());
        assert!(!names(&p).contains(&"abc".to_string()));
        assert!(p.skipped.iter().any(|s| s.what.ends_with("abc") && s.reason == "Cursor is running; quit it first"));
    }

    #[test]
    fn open_files_block_any_item() {
        let (fs, ins) = with_app();
        ins.open("helperd", "/Users/me/Library/Caches/com.app.b/data.sqlite-wal");
        let p = plan_with(&fs, &ins, &sel());
        assert_eq!(names(&p), ["com.app.a"]);
        let reason = &p.skipped.iter().find(|s| s.what.ends_with("com.app.b")).unwrap().reason;
        assert_eq!(reason, "in use: helperd has data.sqlite-wal open");
    }

    #[test]
    fn unknown_counts_as_in_use() {
        let (fs, ins) = with_app();
        ins.blind();
        let p = plan_with(&fs, &ins, &sel());
        assert!(p.items.is_empty());
        assert!(p.skipped.iter().all(|s| s.reason.starts_with("cannot tell")));
    }

    #[test]
    fn explicit_id_of_an_item_in_use_is_skipped_not_an_error() {
        let (fs, ins) = with_app();
        let id = item_id(Path::new("/Users/me/Library/Caches/com.app.a"));
        ins.run("/Applications/A.app/Contents/MacOS/A");
        let p = plan_with(&fs, &ins, &Selection { ids: Some(vec![id]), ..sel() });
        assert!(p.items.is_empty());
        assert_eq!(p.skipped.len(), 1);
    }

    #[test]
    fn app_launched_after_the_dry_run_blocks_apply() {
        let (fs, ins) = with_app();
        let p = plan_with(&fs, &ins, &sel());
        ins.run("/Applications/A.app/Contents/MacOS/A");
        let t = FakeTrasher::default();
        let r = apply_clean(&fs, &ins, &t, Path::new(HOME), &[], CATALOG, &p, Disposal::Trash);
        assert_eq!(t.trashed(), vec![PathBuf::from("/Users/me/Library/Caches/com.app.b")]);
        assert!(r.outcomes.iter().any(|o| matches!(&o.outcome, Outcome::Skipped(m) if m.contains("running"))));
    }
}
