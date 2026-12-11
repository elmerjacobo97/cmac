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
            Ok(Preview::Pending { bytes, location }) => {
                let path = location.unwrap_or_else(|| home.join(task.touches[0]));
                if protected(ignore, home, task, &path) {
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

fn protected(ignore: &IgnoreList, home: &Path, task: &Task, path: &Path) -> bool {
    let fixed = task.touches.iter().map(|t| home.join(t));
    fixed.chain([PathBuf::from(path)]).any(|p| ignore.protects(&p))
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
                Some(task) if protected(ignore, home, task, &item.path) => Outcome::Skipped(IGNORED_REASON.into()),
                Some(task) => match maintenance.preview(&item.id) {
                    Err(e) => Outcome::Skipped(e.to_string()),
                    // It pruned something else than what was shown.
                    Ok(Preview::Pending { location: Some(now), .. }) if now != item.path => {
                        Outcome::Skipped("its folder changed since the plan".into())
                    }
                    Ok(Preview::Pending { .. }) => match maintenance.run(task.command) {
                        Ok(()) => Outcome::Done,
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
        assert_eq!(report.count(|o| *o == Outcome::Done), 1);
        assert_eq!(m.ran(), ["brew cleanup"]);
    }
}
