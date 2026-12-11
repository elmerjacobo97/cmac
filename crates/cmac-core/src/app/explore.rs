//! Removing what the user marked while exploring a folder (`scan -i`).

use super::clean::item_id;
use super::guard::{check_live, dispose};
use super::live::Liveness;
use super::walk::is_package;
use crate::domain::{CleanPlan, CleanReport, Disposal, ItemOutcome, NodeKind, Outcome, PlanItem, Skipped};
use crate::ports::{AppInspector, FileSystem, Trasher};
use crate::rules::files::{EXPLORED, SKIP_DIR_NAMES, SKIP_FILE_NAMES};
use crate::safety::is_protected;
use std::path::{Component, Path, PathBuf};

/// Something the user marked, as the scan saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marked {
    pub path: PathBuf,
    pub size: u64,
    pub kind: NodeKind,
}

/// Whether the user may remove `path` found while exploring `root`. `Err` says why not.
/// Every folder above it counts, not only those below `root`.
pub fn removable(path: &Path, root: &Path, home: &Path) -> Result<(), &'static str> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err("not a plain path");
    }
    if path == root || !path.starts_with(root) {
        return Err("the folder being explored");
    }
    if is_protected(path, home) {
        return Err("system or main folder");
    }
    // Only the user's own space: their home, or the inside of another disk.
    let on_disk = path.starts_with("/Volumes") && path.components().count() > 3;
    if !path.starts_with(home) && !on_disk {
        return Err("outside your home and external disks");
    }
    if path.starts_with(home.join("Library")) {
        return Err("app data: use clean or uninstall");
    }
    if path.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("hidden");
    }
    for folder in path.ancestors().skip(1).filter_map(|a| a.file_name()) {
        let folder = folder.to_string_lossy();
        if is_package(&folder) {
            return Err("inside an app or library");
        }
        if SKIP_DIR_NAMES.contains(&folder.as_ref()) {
            return Err("inside node_modules");
        }
    }
    if path.file_name().is_some_and(|n| SKIP_FILE_NAMES.iter().any(|s| n == *s)) {
        return Err("Docker's disk");
    }
    Ok(())
}

pub fn plan_explore(home: &Path, root: &Path, marked: &[Marked]) -> CleanPlan {
    let mut plan = CleanPlan::default();
    for m in marked {
        // A marked folder already takes what is inside it.
        if marked.iter().any(|o| o.path != m.path && m.path.starts_with(&o.path)) {
            continue;
        }
        match removable(&m.path, root, home) {
            Ok(()) => plan.items.push(PlanItem {
                id: item_id(&m.path),
                category: EXPLORED,
                path: m.path.clone(),
                size: m.size,
                kind: m.kind,
            }),
            Err(why) => plan.skipped.push(Skipped { what: m.path.display().to_string(), reason: why.into() }),
        }
    }
    plan.items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    plan
}

/// Checks every item again, and leaves alone what is in use.
pub fn apply_explore(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    trasher: &dyn Trasher,
    home: &Path,
    root: &Path,
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    let live = Liveness::probe(fs, inspector, home, &plan.items);
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let check = || -> Result<(), String> {
                if item.category.id != EXPLORED.id {
                    return Err("not an explored item".into());
                }
                removable(&item.path, root, home)?;
                check_live(fs, item)?;
                live.check(&item.path)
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
    use crate::testing::{FakeAppInspector, FakeFileSystem, FakeTrasher};

    const HOME: &str = "/Users/me";

    fn why(path: &str, root: &str) -> Option<&'static str> {
        removable(Path::new(path), Path::new(root), Path::new(HOME)).err()
    }

    #[test]
    fn the_users_own_files_and_whole_build_folders_may_go() {
        for p in [
            "/Users/me/Downloads/a.zip",
            "/Users/me/code/app",
            "/Users/me/code/app/node_modules",
            "/Users/me/code/app/target",
            "/Users/me/Downloads/Old.app",
        ] {
            assert_eq!(why(p, HOME), None, "{p}");
        }
        assert_eq!(why("/Volumes/T7/Media/clip.mov", "/Volumes/T7"), None);
    }

    #[test]
    fn everything_else_is_refused_with_a_reason() {
        for (path, root) in [
            ("/Users/me", HOME),
            ("/Users/me/Documents", HOME),
            ("/Users/me/Library", HOME),
            ("/Users/me/Library/Caches/x", "/Users/me/Library/Caches"),
            ("/Users/me/.ssh/key", HOME),
            ("/Users/me/code/.git", HOME),
            ("/Users/me/.cache/models/a", "/Users/me/.cache/models"),
            ("/Users/me/code/node_modules/react", "/Users/me/code/node_modules"),
            ("/Users/me/Pictures/Photos.photoslibrary/db", HOME),
            ("/Users/me/Foo.app/Contents", "/Users/me/Foo.app"),
            ("/Users/me/Docker.raw", HOME),
            ("/opt/homebrew/bin", "/"),
            ("/System/Library", "/"),
            ("/Volumes/T7", "/Volumes"),
            ("/Users/me/code/../Library", HOME),
            ("/Users/me/other", "/Users/me/code"),
        ] {
            assert!(why(path, root).is_some(), "{path} from {root}");
        }
    }

    fn marked(path: &str, size: u64, kind: NodeKind) -> Marked {
        Marked { path: path.into(), size, kind }
    }

    #[test]
    fn plans_once_per_folder_and_applies_only_what_still_passes() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/code", 0);
        fs.file("/Users/me/code/big", 10);
        fs.file("/Users/me/gone-type", 5);
        let chosen = [
            marked("/Users/me/code", 10, NodeKind::Dir),
            marked("/Users/me/code/big", 10, NodeKind::File),
            marked("/Users/me/gone-type", 5, NodeKind::Dir),
            marked("/Users/me/Library", 1, NodeKind::Dir),
        ];
        let plan = plan_explore(Path::new(HOME), Path::new(HOME), &chosen);
        assert_eq!(plan.items.len(), 2);
        assert_eq!(plan.skipped.len(), 1);
        let t = FakeTrasher::default();
        let home = Path::new(HOME);
        let r = apply_explore(&fs, &FakeAppInspector::default(), &t, home, home, &plan, Disposal::Trash);
        assert_eq!(t.trashed(), [PathBuf::from("/Users/me/code")]);
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 1);
    }
}
