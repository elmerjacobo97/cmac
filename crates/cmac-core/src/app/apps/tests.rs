use std::path::{Path, PathBuf};

use crate::domain::{CleanPlan, CleanReport, Disposal, NodeKind, Outcome, UninstallPlan};
use crate::ports::BundleInfo;
use crate::ports::NoProgress;
use crate::rules::apps::*;
use crate::testing::{FakeAppInspector, FakeFileSystem, FakeTrasher};

use super::discover::*;
use super::matching::*;
use super::*;

const HOME: &str = "/Users/me";

fn home() -> &'static Path {
    Path::new(HOME)
}

/// Notion + Raycast installed, with typical leftovers, plus some unrelated data.
fn setup() -> (FakeFileSystem, FakeAppInspector) {
    let mut fs = FakeFileSystem::new();
    let mut ins = FakeAppInspector::default();
    for d in ["/Applications", HOME, "/Users/me/Library", "/Users/me/Applications"] {
        fs.dir(d, 0);
    }
    for l in LEFTOVER_LOCATIONS {
        fs.dir(&format!("{HOME}/{}", l.path), 0);
    }
    fs.dir("/Applications/Notion.app", 0);
    fs.file("/Applications/Notion.app/bin", 300_000);
    ins.app("/Applications/Notion.app", "notion.id", Some("Notion"));
    fs.dir("/Applications/Raycast.app", 0);
    fs.file("/Applications/Raycast.app/bin", 200_000);
    ins.app("/Applications/Raycast.app", "com.raycast.macos", Some("Raycast"));
    fs.dir("/Applications/Safari.app", 0);
    ins.app("/Applications/Safari.app", "com.apple.Safari", Some("Safari"));

    let lib = "/Users/me/Library";
    fs.dir(&format!("{lib}/Application Support/Notion"), 0);
    fs.file(&format!("{lib}/Application Support/Notion/db"), 50_000);
    fs.dir(&format!("{lib}/Caches/notion.id"), 0);
    fs.file(&format!("{lib}/Caches/notion.id/c"), 20_000);
    fs.file(&format!("{lib}/Preferences/notion.id.plist"), 4_000);
    fs.dir(&format!("{lib}/Group Containers/SY64MV22J9.com.raycast.macos.shared"), 0);
    fs.file(&format!("{lib}/Group Containers/SY64MV22J9.com.raycast.macos.shared/x"), 8_000);
    fs.file(&format!("{lib}/HTTPStorages/com.raycast.macos.binarycookies"), 4_000);
    fs.dir(&format!("{lib}/Saved Application State/com.raycast.macos.savedState"), 0);
    fs.file(&format!("{lib}/Preferences/ByHost/com.raycast.macos.1234-ABCD.plist"), 4_000);
    // Unrelated / orphaned data.
    fs.dir(&format!("{lib}/Caches/com.gone.app"), 0);
    fs.file(&format!("{lib}/Caches/com.gone.app/blob"), 70_000);
    fs.file(&format!("{lib}/Preferences/com.apple.finder.plist"), 4_000);
    fs.file(&format!("{lib}/Preferences/StoreTests.0A1B.plist"), 4_000);
    fs.file(&format!("{lib}/LaunchAgents/homebrew.mxcl.redis.plist"), 4_000);
    fs.file(&format!("{lib}/LaunchAgents/com.raycast.updater.plist"), 4_000);
    fs.dir(&format!("{lib}/Application Support/Google"), 0);
    fs.file(&format!("{lib}/Application Support/default.store"), 4_000);
    fs.dir(&format!("{lib}/Group Containers/group.is.workflow.shortcuts"), 0);
    fs.file(&format!("{lib}/Group Containers/group.is.workflow.shortcuts/x"), 4_000);
    (fs, ins)
}

fn names(plan: &CleanPlan) -> Vec<String> {
    plan.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
}

// ---------------- blocks

#[test]
fn blocks_say_which_apps_cannot_be_uninstalled() {
    let (fs, ins) = setup();
    ins.run("/Applications/Raycast.app/Contents/MacOS/Raycast");
    let report = list_apps(&fs, &ins, home(), &NoProgress);
    let blocks = uninstall_blocks(&ins, &report.apps);
    let of = |name: &str| blocks[report.apps.iter().position(|a| a.name == name).unwrap()];
    assert_eq!(of("Notion"), None);
    assert_eq!(of("Raycast"), Some("running"));
    assert_eq!(of("Safari"), Some("Apple app"));
}

// ---------------- matching

#[test]
fn strips_macos_decorations() {
    assert_eq!(strip_decorations("com.foo.app.plist"), "com.foo.app");
    assert_eq!(strip_decorations("com.foo.app.savedState"), "com.foo.app");
    assert_eq!(strip_decorations("com.foo.app.binarycookies"), "com.foo.app");
    assert_eq!(strip_decorations("SY64MV22J9.com.foo.app.shared"), "com.foo.app.shared");
    assert_eq!(strip_decorations("group.com.foo.app"), "com.foo.app");
    assert_eq!(strip_decorations("ABCDE12345.group.com.foo"), "com.foo");
    assert_eq!(strip_decorations("243LU875E5.groups.com.apple.podcasts"), "com.apple.podcasts");
    assert_eq!(strip_decorations("systemgroup.com.apple.x.plist"), "com.apple.x");
    assert_eq!(strip_decorations(".plist"), ".plist");
    assert_eq!(strip_decorations("Notion"), "Notion");
}

#[test]
fn claims_needs_a_component_boundary() {
    assert!(claims("com.foo.app", "com.foo.app"));
    assert!(claims("com.foo.app.helper", "com.foo.app"));
    assert!(!claims("com.foo.apple", "com.foo.app"));
    assert!(!claims("com.foo", "com.foo.app"));
}

#[test]
fn bundle_id_shape() {
    assert!(looks_like_bundle_id("com.gone.app"));
    assert!(looks_like_bundle_id("notion.id"));
    assert!(!looks_like_bundle_id("StoreTests.0A1B"));
    assert!(!looks_like_bundle_id("Avatar Cache Index"));
    assert!(!looks_like_bundle_id("com..x"));
}

fn installed(id: &str, name: &str) -> Installed {
    Installed {
        path: format!("/Applications/{name}.app").into(),
        stem: name.into(),
        info: BundleInfo { bundle_id: id.into(), display_name: None, version: None },
        id_lower: id.to_lowercase(),
    }
}

#[test]
fn most_specific_bundle_id_wins() {
    let apps = vec![installed("com.foo", "Foo"), installed("com.foo.bar", "Bar")];
    let caches = &LEFTOVER_LOCATIONS[1];
    assert_eq!(owner(caches, "com.foo.bar.helper", &apps), Some(Owner::Bundle(1)));
    assert_eq!(owner(caches, "com.foo.other", &apps), Some(Owner::Bundle(0)));
}

#[test]
fn name_matches_only_where_allowed_and_not_generic() {
    let apps = vec![installed("notion.id", "Notion"), installed("com.google.Chrome", "Google")];
    let support = LEFTOVER_LOCATIONS.iter().find(|l| l.category.id == "app-support").unwrap();
    let prefs = LEFTOVER_LOCATIONS.iter().find(|l| l.category.id == "app-preferences").unwrap();
    assert_eq!(owner(support, "Notion", &apps), Some(Owner::Name(0)));
    assert_eq!(owner(prefs, "Notion", &apps), None);
    assert_eq!(owner(support, "Google", &apps), None, "generic vendor folder");
}

// ---------------- list

#[test]
fn lists_apps_with_leftover_sizes() {
    let (fs, ins) = setup();
    let r = list_apps(&fs, &ins, home(), &NoProgress);
    let notion = r.apps.iter().find(|a| a.bundle_id == "notion.id").unwrap();
    assert_eq!(notion.size, 300_000);
    assert_eq!(notion.leftover_size, 50_000 + 20_000 + 4_000);
    let raycast = r.apps.iter().find(|a| a.bundle_id == "com.raycast.macos").unwrap();
    assert_eq!(raycast.leftover_size, 8_000 + 4_000 + 4_000);
    assert_eq!(r.apps[0].bundle_id, "notion.id", "sorted by total footprint");
}

#[test]
fn last_active_is_the_newest_of_spotlight_and_data_changes() {
    use std::time::{Duration, UNIX_EPOCH};
    let (mut fs, mut ins) = setup();
    let day = |n: u64| UNIX_EPOCH + Duration::from_secs(n * 86_400);
    fs.file_modified("/Users/me/Library/Preferences/notion.id.plist", 4_000, day(50));
    ins.used("/Applications/Notion.app", day(10));
    ins.used("/Applications/Raycast.app", day(70));
    let r = list_apps(&fs, &ins, home(), &NoProgress);
    let get = |id: &str| r.apps.iter().find(|a| a.bundle_id == id).unwrap().clone();
    assert_eq!(get("notion.id").last_used, Some(day(10)));
    assert_eq!(get("notion.id").last_active, Some(day(50)));
    assert_eq!(get("com.raycast.macos").last_active, Some(day(70)));
}

// ---------------- plan uninstall

#[test]
fn plan_has_bundle_first_then_leftovers() {
    let (fs, ins) = setup();
    let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    assert_eq!(names(&up.plan), vec!["Notion.app", "Notion", "notion.id", "notion.id.plist"]);
    assert_eq!(up.plan.items[0].category.id, "app-bundle");
    assert_eq!(up.plan.items[1].category.id, "app-name-match");
    assert_eq!(up.plan.total(), 374_000);
    assert!(!up.running);
}

#[test]
fn plan_finds_team_prefixed_and_decorated_names() {
    let (fs, ins) = setup();
    let up = plan_uninstall(&fs, &ins, home(), "com.raycast.macos", None, &NoProgress).unwrap();
    let n = names(&up.plan);
    for want in [
        "SY64MV22J9.com.raycast.macos.shared",
        "com.raycast.macos.binarycookies",
        "com.raycast.macos.savedState",
        "com.raycast.macos.1234-ABCD.plist",
    ] {
        assert!(n.contains(&want.to_string()), "{want} in {n:?}");
    }
    assert!(!n.contains(&"com.raycast.updater.plist".to_string()), "vendor helper is not the app's own file");
}

#[test]
fn query_by_name_path_and_errors() {
    let (mut fs, mut ins) = setup();
    assert!(plan_uninstall(&fs, &ins, home(), "/Applications/Notion.app", None, &NoProgress).is_ok());
    assert!(plan_uninstall(&fs, &ins, home(), "Notion.app", None, &NoProgress).is_ok());
    let e = plan_uninstall(&fs, &ins, home(), "notio", None, &NoProgress).unwrap_err();
    assert!(matches!(e, UninstallError::NotFound { ref suggestions, .. } if suggestions == &vec!["Notion".to_string()]));
    assert_eq!(
        plan_uninstall(&fs, &ins, home(), "safari", None, &NoProgress).unwrap_err(),
        UninstallError::AppleApp("Safari".into())
    );
    fs.dir("/Users/me/Applications/Notion.app", 0);
    ins.app("/Users/me/Applications/Notion.app", "notion.id", Some("Notion"));
    assert!(matches!(
        plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap_err(),
        UninstallError::Ambiguous { .. }
    ));
}

#[test]
fn second_copy_keeps_the_shared_data() {
    let (mut fs, mut ins) = setup();
    fs.dir("/Users/me/Applications/Notion.app", 0);
    ins.app("/Users/me/Applications/Notion.app", "notion.id", Some("Notion"));
    let up = plan_uninstall(&fs, &ins, home(), "/Users/me/Applications/Notion.app", None, &NoProgress).unwrap();
    assert_eq!(names(&up.plan), vec!["Notion.app"]);
    assert!(up.plan.skipped.iter().any(|s| s.reason.contains("another copy")));
}

#[test]
fn system_files_are_reported_not_planned() {
    let (mut fs, ins) = setup();
    fs.dir("/Library", 0);
    fs.dir("/Library/LaunchDaemons", 0);
    fs.file("/Library/LaunchDaemons/notion.id.helper.plist", 4_000);
    let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    assert!(up.plan.items.iter().all(|i| !i.path.starts_with("/Library")));
    assert!(up.plan.skipped.iter().any(|s| s.what.contains("LaunchDaemons") && s.reason.contains("admin")));
}

#[test]
fn ids_are_stable_and_filter() {
    let (fs, ins) = setup();
    let a = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    let id = a.plan.items[2].id.clone();
    let b = plan_uninstall(&fs, &ins, home(), "notion", Some(std::slice::from_ref(&id)), &NoProgress).unwrap();
    assert_eq!(b.plan.items.len(), 1);
    assert_eq!(b.plan.items[0].id, id);
    let e = plan_uninstall(&fs, &ins, home(), "notion", Some(&["c-0000000000".to_string()][..]), &NoProgress).unwrap_err();
    assert!(matches!(e, UninstallError::UnknownIds(_)));
}

// ---------------- apply uninstall

fn uninstall(fs: &FakeFileSystem, ins: &FakeAppInspector, t: &FakeTrasher, up: &UninstallPlan) -> CleanReport {
    apply_uninstall(fs, ins, t, home(), up, Disposal::Trash)
}

#[test]
fn apply_moves_bundle_and_leftovers() {
    let (fs, ins) = setup();
    let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    let t = FakeTrasher::default();
    let r = uninstall(&fs, &ins, &t, &up);
    assert_eq!(r.count(|o| *o == Outcome::Done), 4);
    assert_eq!(t.trashed()[0], PathBuf::from("/Applications/Notion.app"));
}

#[test]
fn running_app_is_not_touched() {
    let (fs, ins) = setup();
    let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    ins.run("/Applications/Notion.app/Contents/MacOS/Notion");
    let t = FakeTrasher::default();
    let r = uninstall(&fs, &ins, &t, &up);
    assert!(t.trashed().is_empty());
    assert!(r.outcomes.iter().all(|o| matches!(&o.outcome, Outcome::Skipped(m) if m.contains("running"))));
}

#[test]
fn failed_bundle_keeps_the_data() {
    let (fs, ins) = setup();
    let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    let t = FakeTrasher::default();
    t.fail_on("/Applications/Notion.app");
    let r = uninstall(&fs, &ins, &t, &up);
    assert!(t.trashed().is_empty());
    assert_eq!(r.count(|o| matches!(o, Outcome::Failed(_))), 1);
    assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 3);
}

#[test]
fn bundle_is_removed_first_even_if_listed_last() {
    let (fs, ins) = setup();
    let mut up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    up.plan.items.rotate_left(1);
    let t = FakeTrasher::default();
    uninstall(&fs, &ins, &t, &up);
    assert_eq!(t.trashed()[0], PathBuf::from("/Applications/Notion.app"));
}

#[test]
fn apply_refuses_tampered_items() {
    let (mut fs, ins) = setup();
    let mut up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    fs.dir("/Users/me/Documents", 0);
    fs.dir("/Users/me/Documents/notion.id", 0);
    let bad = [
        ("/Users/me/Documents/notion.id", "app-caches"),           // not a leftover location
        ("/Users/me/Library/Caches", "app-caches"),                // a location itself
        ("/Users/me/Library/Caches/com.gone.app", "app-caches"),   // someone else's
        ("/Users/me/Library/Application Support/Google", "app-name-match"),
        ("/Applications/Raycast.app", "app-bundle"),               // another app's bundle
    ];
    for (p, cat) in bad {
        let category = if cat == "app-bundle" { APP_BUNDLE } else if cat == "app-name-match" { NAME_MATCH } else { LEFTOVER_LOCATIONS[1].category };
        up.plan.items.push(PlanItem { id: "x".into(), category, path: p.into(), size: 1, kind: NodeKind::Dir });
    }
    let t = FakeTrasher::default();
    let r = uninstall(&fs, &ins, &t, &up);
    assert_eq!(t.trashed().len(), 4, "only the real plan items: {:?}", t.trashed());
    assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 5);
}

#[test]
fn apply_refuses_a_forged_app_record() {
    let (fs, ins) = setup();
    let mut up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
    up.app.bundle_id = "com.gone".into(); // would claim com.gone.app
    let t = FakeTrasher::default();
    uninstall(&fs, &ins, &t, &up);
    assert!(t.trashed().is_empty());
}

// ---------------- orphans

#[test]
fn orphans_exclude_installed_apple_vendor_and_non_ids() {
    let (fs, ins) = setup();
    let p = plan_orphans(&fs, &ins, home(), None, &NoProgress).unwrap();
    assert_eq!(names(&p), vec!["com.gone.app"]);
    assert_eq!(p.items[0].category.id, "orphan");
}

#[test]
fn orphan_reclaimed_by_a_new_install_is_skipped() {
    let (mut fs, mut ins) = setup();
    let p = plan_orphans(&fs, &ins, home(), None, &NoProgress).unwrap();
    fs.dir("/Applications/Gone.app", 0);
    ins.app("/Applications/Gone.app", "com.gone.app", None);
    let t = FakeTrasher::default();
    let r = apply_orphans(&fs, &ins, &t, home(), &p, Disposal::Trash);
    assert!(t.trashed().is_empty());
    assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 1);
}

#[test]
fn orphans_apply() {
    let (fs, ins) = setup();
    let p = plan_orphans(&fs, &ins, home(), None, &NoProgress).unwrap();
    let t = FakeTrasher::default();
    apply_orphans(&fs, &ins, &t, home(), &p, Disposal::Permanent);
    assert_eq!(t.removed(), vec![PathBuf::from("/Users/me/Library/Caches/com.gone.app")]);
}
