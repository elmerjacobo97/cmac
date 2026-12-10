//! Removing planned items, re-checking each one first.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::app::guard::{check_live, dispose};
use crate::app::live::Liveness;
use crate::domain::{CleanPlan, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem};
use crate::ports::{AppInspector, FileSystem, Trasher};
use crate::rules::Rule;
use crate::safety::{is_protected, is_within_allowed_roots};

use super::shared::{check_store, is_store};

/// Checks that make `apply_clean` safe even if the plan is stale or tampered with.
pub(super) fn check_item(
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

    // Shared stores go last, once it is known which of their users really left.
    let mut order: Vec<&PlanItem> = plan.items.iter().collect();
    order.sort_by_key(|i| is_store(home, &i.path));

    let mut gone = BTreeSet::new();
    let mut outcomes = Vec::with_capacity(order.len());
    for item in order {
        let checked = check_item(fs, &live, home, &roots, rules, item)
            .and_then(|()| check_store(fs, home, &item.path, &gone));
        let outcome = match checked {
            Err(why) => Outcome::Skipped(why),
            Ok(()) => dispose(trasher, item, disposal),
        };
        if outcome == Outcome::Done {
            gone.insert(item.path.clone());
        }
        outcomes.push(ItemOutcome { item: item.clone(), outcome });
    }
    CleanReport { disposal, outcomes }
}
