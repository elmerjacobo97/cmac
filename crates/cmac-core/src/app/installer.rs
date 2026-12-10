//! Installer files (disk images and packages) left behind after installing.

use super::clean::item_id;
use super::guard::{check_live, dispose};
use super::live::Liveness;
use super::walk::{FindError, find_files, reachable, validate_roots};
use crate::domain::{CleanPlan, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem, Skipped};
use crate::ports::{AppInspector, FileSystem, Trasher};
use crate::rules::files::{INSTALLER, INSTALLER_EXTENSIONS};
use crate::safety::is_protected;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn is_installer(path: &Path) -> bool {
    path.extension().is_some_and(|x| INSTALLER_EXTENSIONS.iter().any(|i| x.eq_ignore_ascii_case(i)))
}

/// Installer files under `roots`, biggest first. Mounted or open ones are skipped.
pub fn plan_installers(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    home: &Path,
    roots: &[PathBuf],
    ids: Option<&[String]>,
) -> Result<CleanPlan, FindError> {
    validate_roots(roots, home)?;
    let walk = find_files(fs, roots, home, &|e| is_installer(&e.path));
    let mut items: Vec<PlanItem> = walk
        .files
        .into_iter()
        .map(|f| PlanItem { id: item_id(&f.path), category: INSTALLER, path: f.path, size: f.disk_size, kind: f.kind })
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
    let mut skipped: Vec<Skipped> =
        walk.issues.into_iter().map(|i| Skipped { what: i.path.display().to_string(), reason: i.message }).collect();
    let live = Liveness::probe(fs, inspector, home, &items);
    items.retain(|i| match live.check(&i.path) {
        Ok(()) => true,
        Err(reason) => {
            skipped.push(Skipped { what: i.path.display().to_string(), reason });
            false
        }
    });
    Ok(CleanPlan { items, skipped })
}

pub fn apply_installers(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    trasher: &dyn Trasher,
    home: &Path,
    roots: &[PathBuf],
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    let live = Liveness::probe(fs, inspector, home, &plan.items);
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let check = || -> Result<(), String> {
                if item.category.id != INSTALLER.id || !is_installer(&item.path) {
                    return Err("not an installer file".into());
                }
                if is_protected(&item.path, home) || !reachable(&item.path, roots, home) {
                    return Err("outside the searched folders".into());
                }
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
    use crate::domain::NodeKind;
    use crate::testing::{FakeAppInspector, FakeFileSystem, FakeTrasher};

    const HOME: &str = "/Users/me";

    fn setup() -> (FakeFileSystem, Vec<PathBuf>) {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Downloads", 0);
        fs.file("/Users/me/Downloads/App.DMG", 9_000);
        fs.file("/Users/me/Downloads/tool.pkg", 5_000);
        fs.file("/Users/me/Downloads/photo.jpg", 50_000);
        (fs, vec!["/Users/me/Downloads".into()])
    }

    fn names(p: &CleanPlan) -> Vec<String> {
        p.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn finds_only_installers_and_skips_mounted_ones() {
        let (fs, roots) = setup();
        let ins = FakeAppInspector::default();
        let plan = plan_installers(&fs, &ins, Path::new(HOME), &roots, None).unwrap();
        assert_eq!(names(&plan), ["App.DMG", "tool.pkg"]);
        ins.open("diskimagesiod", "/Users/me/Downloads/App.DMG");
        let plan = plan_installers(&fs, &ins, Path::new(HOME), &roots, None).unwrap();
        assert_eq!(names(&plan), ["tool.pkg"]);
        assert_eq!(plan.skipped[0].reason, "in use by diskimagesiod");
    }

    #[test]
    fn apply_rechecks_use_and_refuses_other_files() {
        let (fs, roots) = setup();
        let ins = FakeAppInspector::default();
        let mut plan = plan_installers(&fs, &ins, Path::new(HOME), &roots, None).unwrap();
        plan.items.push(PlanItem { id: "x".into(), category: INSTALLER, path: "/Users/me/Downloads/photo.jpg".into(), size: 1, kind: NodeKind::File });
        ins.open("Installer", "/Users/me/Downloads/tool.pkg");
        let t = FakeTrasher::default();
        let r = apply_installers(&fs, &ins, &t, Path::new(HOME), &roots, &plan, Disposal::Trash);
        assert_eq!(t.trashed(), vec![PathBuf::from("/Users/me/Downloads/App.DMG")]);
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 2);
    }
}
