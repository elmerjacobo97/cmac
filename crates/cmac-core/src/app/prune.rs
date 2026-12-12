//! `cmac prune`: cleanups done by other programs, not recoverable from the Trash.

use rayon::prelude::*;
use std::path::{Path, PathBuf};

use crate::app::ignore::{IGNORED_REASON, IgnoreList};
use crate::domain::{CleanPlan, CleanReport, Disposal, ItemOutcome, NodeKind, Outcome, PlanItem, Risk, Skipped};
use crate::ports::{Maintenance, Preview};
use crate::rules::prune::{TASKS, Task, task_for};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PruneError {
    #[error("nothing to prune for: {0}. Run `cmac prune` to see the ids")]
    UnknownIds(String),
}

/// One item per task that has something to do. `path` says where it removes from.
pub fn plan_prune(maintenance: &dyn Maintenance, home: &Path, ignore: &IgnoreList) -> CleanPlan {
    let previews: Vec<_> = TASKS.par_iter().map(|t| (t, maintenance.preview(t.category.id))).collect();
    let mut plan = CleanPlan::default();
    for (task, preview) in previews {
        let what = || task.category.id.to_string();
        match preview {
            Ok(Preview::Missing | Preview::Nothing) => {}
            Err(e) => plan.skipped.push(Skipped { what: what(), reason: e.to_string() }),
            Ok(Preview::Pending { bytes, locations }) => {
                let path = locations.first().cloned().or_else(|| task.touches.first().map(|t| home.join(t)))
                    .unwrap_or_else(|| PathBuf::from("/"));
                if protected(ignore, home, task, &locations) {
                    plan.skipped.push(Skipped { what: what(), reason: IGNORED_REASON.into() });
                    continue;
                }
                plan.items.push(PlanItem {
                    id: what(),
                    category: task.category,
                    path,
                    size: bytes,
                    kind: NodeKind::Dir,
                });
            }
        }
    }
    plan
}

fn protected(ignore: &IgnoreList, home: &Path, task: &Task, locations: &[PathBuf]) -> bool {
    task.touches.iter().map(|t| home.join(t)).chain(locations.iter().cloned()).any(|p| ignore.protects(&p))
}

/// Without ids only the `safe` tasks stay.
pub fn select_tasks(plan: &mut CleanPlan, ids: &[String]) -> Result<(), PruneError> {
    if ids.is_empty() {
        plan.items.retain(|i| i.category.risk == Risk::Safe);
        return Ok(());
    }
    let unknown: Vec<&str> =
        ids.iter().map(String::as_str).filter(|id| !plan.items.iter().any(|i| i.id == *id)).collect();
    if !unknown.is_empty() {
        return Err(PruneError::UnknownIds(unknown.join(", ")));
    }
    plan.items.retain(|i| ids.contains(&i.id));
    Ok(())
}

/// Runs each planned task, looking again right before it.
pub fn apply_prune(maintenance: &dyn Maintenance, home: &Path, ignore: &IgnoreList, plan: &CleanPlan) -> CleanReport {
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let outcome = match task_for(&item.id) {
                None => Outcome::Skipped("unknown task".into()),
                Some(task) => match maintenance.preview(&item.id) {
                    Err(e) => Outcome::Skipped(e.to_string()),
                    Ok(Preview::Pending { locations, .. }) if protected(ignore, home, task, &locations) => {
                        Outcome::Skipped(IGNORED_REASON.into())
                    }
                    Ok(Preview::Pending { locations, .. }) if locations.first().is_some_and(|now| now != &item.path) => {
                        Outcome::Skipped("its folder changed since the plan".into())
                    }
                    Ok(Preview::Pending { .. }) => match maintenance.run(task.command) {
                        Ok(()) => Outcome::Done(None),
                        Err(e) => Outcome::Failed(e.to_string()),
                    },
                    Ok(Preview::Missing | Preview::Nothing) => Outcome::Skipped("nothing left to prune".into()),
                },
            };
            ItemOutcome { item: item.clone(), outcome }
        })
        .collect();
    CleanReport { disposal: Disposal::Permanent, outcomes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeMaintenance;

    const HOME: &str = "/Users/me";

    fn machine() -> FakeMaintenance {
        let mut m = FakeMaintenance::default();
        m.pending("docker-build-cache", 100);
        m.pending("docker-unused-images", 300);
        m.pending("homebrew", 0);
        m.fails("pnpm-store");
        m
    }

    fn ids(plan: &CleanPlan) -> Vec<&str> {
        plan.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn plans_what_there_is_and_says_what_it_cannot_ask() {
        let plan = plan_prune(&machine(), Path::new(HOME), &IgnoreList::default());
        assert_eq!(ids(&plan), ["docker-build-cache", "docker-unused-images", "homebrew"]);
        assert_eq!(plan.skipped[0].what, "pnpm-store");
    }

    #[test]
    fn review_tasks_run_only_by_id() {
        let m = machine();
        let home = Path::new(HOME);
        let mut plan = plan_prune(&m, home, &IgnoreList::default());
        let mut asked = plan.clone();
        select_tasks(&mut plan, &[]).unwrap();
        assert_eq!(ids(&plan), ["docker-build-cache", "homebrew"]);
        select_tasks(&mut asked, &["docker-unused-images".into()]).unwrap();
        let report = apply_prune(&m, home, &IgnoreList::default(), &asked);
        assert_eq!(report.disposal, Disposal::Permanent);
        assert_eq!(m.ran(), ["docker image prune -a -f"]);
        assert!(select_tasks(&mut asked, &["nope".into()]).is_err());
    }

    #[test]
    fn the_ignore_list_stops_a_task() {
        let m = machine();
        let home = Path::new(HOME);
        let ignore = IgnoreList::parse("~/.docker/config.json", home).unwrap();
        let plan = plan_prune(&m, home, &ignore);
        assert_eq!(ids(&plan), ["homebrew"]);
        // Added after the plan was made.
        let unfiltered = plan_prune(&m, home, &IgnoreList::default());
        let report = apply_prune(&m, home, &ignore, &unfiltered);
        assert_eq!(report.count(|o| o.is_done()), 1);
        assert_eq!(m.ran(), ["brew cleanup"]);
    }

    #[test]
    fn multi_location_ignore_protects_plan_and_apply() {
        let mut m = FakeMaintenance::default();
        m.pending_at(
            "conda-packages",
            500,
            vec![PathBuf::from("/Users/me/conda-main"), PathBuf::from("/opt/shared/conda-pkgs")],
        );
        let home = Path::new(HOME);
        let ignore = IgnoreList::parse("/opt/shared/conda-pkgs", home).unwrap();

        let filtered = plan_prune(&m, home, &ignore);
        assert!(filtered.items.is_empty());
        assert_eq!(filtered.skipped.len(), 1);
        assert_eq!(filtered.skipped[0].what, "conda-packages");
        assert_eq!(filtered.skipped[0].reason, IGNORED_REASON);

        let unfiltered = plan_prune(&m, home, &IgnoreList::default());
        assert_eq!(ids(&unfiltered), ["conda-packages"]);
        let report = apply_prune(&m, home, &ignore, &unfiltered);
        assert_eq!(report.outcomes[0].outcome, Outcome::Skipped(IGNORED_REASON.into()));
        assert!(m.ran().is_empty());
    }

    #[test]
    fn apply_skips_when_preview_folder_changes() {
        let mut planned = FakeMaintenance::default();
        planned.pending_at("conda-packages", 500, vec![PathBuf::from("/Users/me/conda-a")]);
        let home = Path::new(HOME);
        let plan = plan_prune(&planned, home, &IgnoreList::default());

        let mut moved = FakeMaintenance::default();
        moved.pending_at("conda-packages", 500, vec![PathBuf::from("/Users/me/conda-b")]);
        let report = apply_prune(&moved, home, &IgnoreList::default(), &plan);
        assert_eq!(report.outcomes[0].outcome, Outcome::Skipped("its folder changed since the plan".into()));
        assert!(moved.ran().is_empty());
    }

    #[test]
    fn new_tasks_respect_safe_vs_review_risk() {
        let mut m = FakeMaintenance::default();
        for id in [
            "uv-cache",
            "npm-cache",
            "brew-autoremove",
            "go-modules",
            "conda-packages",
            "time-machine-snapshots",
        ] {
            m.pending(id, 0);
        }
        let home = Path::new(HOME);
        let full = plan_prune(&m, home, &IgnoreList::default());

        let mut default_plan = full.clone();
        select_tasks(&mut default_plan, &[]).unwrap();
        assert_eq!(ids(&default_plan), ["uv-cache", "npm-cache", "brew-autoremove"]);

        let mut review_plan = full;
        select_tasks(
            &mut review_plan,
            &[
                "go-modules".into(),
                "conda-packages".into(),
                "time-machine-snapshots".into(),
            ],
        )
        .unwrap();
        let report = apply_prune(&m, home, &IgnoreList::default(), &review_plan);
        assert_eq!(report.count(|o| o.is_done()), 3);
        assert_eq!(
            m.ran(),
            [
                "go clean -modcache",
                "conda clean --all --yes",
                "tmutil thinlocalsnapshots / 100000000000 1",
            ]
        );
    }
}
