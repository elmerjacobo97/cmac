use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use std::time::{Duration, SystemTime};

use crate::domain::*;
use crate::ports::NoProgress;
use crate::rules::CATALOG;
use crate::testing::{FakeAppInspector, FakeFileSystem, FakeTrasher};

use super::plan::*;
use super::*;

const HOME: &str = "/Users/me";

fn sel() -> Selection {
    Selection {
        categories: vec![],
        exclude_categories: vec![],
        every_risk: false,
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
fn exclude_categories_skips_defaults_but_explicit_category_overrides() {
    let mut fs = base();
    fs.dir("/Users/me/Library/Logs", 0);
    fs.file("/Users/me/Library/Logs/app.log", 1_000);
    let excluded = Selection { exclude_categories: vec!["user-logs".into()], ..sel() };
    let p = plan(&fs, &excluded).unwrap();
    assert!(!p.items.iter().any(|i| i.category.id == "user-logs"));

    let explicit = Selection {
        categories: vec!["user-logs".into()],
        exclude_categories: vec!["user-logs".into()],
        ..sel()
    };
    let p2 = plan(&fs, &explicit).unwrap();
    assert_eq!(p2.items.len(), 1);
    assert_eq!(p2.items[0].category.id, "user-logs");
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
fn older_than_days_applies_to_any_category() {
    let mut fs = FakeFileSystem::new();
    fs.dir(HOME, 0);
    fs.dir("/Users/me/Library", 0);
    fs.dir("/Users/me/Library/Caches", 0);
    fs.dir("/Users/me/Library/Caches/com.old.app", 0);
    fs.file_modified("/Users/me/Library/Caches/com.old.app/blob", 5_000, day(10));
    fs.dir("/Users/me/Library/Caches/com.recent.app", 0);
    fs.file_modified("/Users/me/Library/Caches/com.recent.app/blob", 2_000, day(95));
    fs.dir("/Users/me/Library/Caches/com.undated.app", 0);
    fs.file("/Users/me/Library/Caches/com.undated.app/blob", 3_000);

    let s = Selection {
        categories: vec!["user-caches".into()],
        older_than_days: Some(30),
        ..sel()
    };
    let p = plan(&fs, &s).unwrap();
    let paths: Vec<_> = p.items.iter().map(|i| i.path.display().to_string()).collect();
    assert_eq!(paths, vec!["/Users/me/Library/Caches/com.old.app"]);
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
    assert_eq!(r.count(|o| o.is_done()), 1);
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

#[test]
fn every_risk_offers_review_items_but_still_not_the_trash() {
    let mut fs = base();
    fs.dir("/Users/me/.Trash", 0);
    fs.file("/Users/me/.Trash/old", 1_000);
    let safe_only = plan(&fs, &sel()).unwrap();
    let all = plan(&fs, &Selection { every_risk: true, ..sel() }).unwrap();
    assert!(safe_only.items.iter().all(|i| i.category.risk == Risk::Safe));
    assert!(all.items.iter().any(|i| i.category.risk == Risk::Review));
    assert!(all.items.len() > safe_only.items.len());
    assert!(all.items.iter().all(|i| i.category.id != "trash"));
}

const HUB: &str = "/Users/me/.cache/huggingface/hub";

/// A shared store, a repo that links into it and a repo with its own files.
fn hugging_face() -> FakeFileSystem {
    let mut fs = base();
    fs.dir("/Users/me/.cache/huggingface", 0);
    fs.dir(HUB, 0);
    fs.dir(&format!("{HUB}/blobs"), 0);
    fs.file(&format!("{HUB}/blobs/abc"), 50_000);
    fs.dir(&format!("{HUB}/models--org--linked"), 0);
    fs.dir(&format!("{HUB}/models--org--linked/blobs"), 0);
    fs.symlink(&format!("{HUB}/models--org--linked/blobs/abc"), 0);
    fs.dir(&format!("{HUB}/models--org--own"), 0);
    fs.dir(&format!("{HUB}/models--org--own/blobs"), 0);
    fs.file(&format!("{HUB}/models--org--own/blobs/def"), 7_000);
    fs
}

fn hub_selection() -> Selection {
    Selection { categories: vec!["huggingface-models".into()], ..sel() }
}

#[test]
fn shared_store_is_planned_with_its_users_even_empty_ones() {
    let p = plan(&hugging_face(), &hub_selection()).unwrap();
    assert_eq!(names(&p).len(), 3);
}

#[test]
fn shared_store_alone_is_left_out_of_the_plan() {
    let id = item_id(Path::new(&format!("{HUB}/blobs")));
    let p = plan(&hugging_face(), &Selection { ids: Some(vec![id]), ..hub_selection() }).unwrap();
    assert!(p.items.is_empty());
    assert!(p.skipped[0].reason.contains("org/linked"), "{}", p.skipped[0].reason);
}

#[test]
fn apply_removes_the_store_after_its_users() {
    let fs = hugging_face();
    let p = plan(&fs, &hub_selection()).unwrap();
    let t = FakeTrasher::default();
    apply(&fs, &t, &p, Disposal::Trash);
    assert_eq!(t.trashed().len(), 3);
    assert_eq!(t.trashed().last().unwrap(), Path::new(&format!("{HUB}/blobs")));
}

#[test]
fn apply_keeps_the_store_if_a_user_stays() {
    let fs = hugging_face();
    let full = plan(&fs, &hub_selection()).unwrap();
    // Picked on screen without the repo that links into the store.
    let mut narrowed = full.clone();
    narrowed.items.retain(|i| !i.path.ends_with("models--org--linked"));
    let t = FakeTrasher::default();
    apply(&fs, &t, &narrowed, Disposal::Trash);
    assert_eq!(t.trashed(), vec![PathBuf::from(format!("{HUB}/models--org--own"))]);

    // Picked, but its removal failed.
    let t = FakeTrasher::default();
    t.fail_on(&format!("{HUB}/models--org--linked"));
    apply(&fs, &t, &full, Disposal::Trash);
    assert!(!t.trashed().contains(&PathBuf::from(format!("{HUB}/blobs"))));
}
