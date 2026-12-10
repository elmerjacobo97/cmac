//! Data left behind by apps that are no longer installed.

use rayon::prelude::*;
use std::path::Path;

use crate::app::clean::item_id;
use crate::app::guard::{check_live, dispose};
use crate::domain::{CleanPlan, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem};
use crate::ports::{AppInspector, FileSystem, ProgressSink, Trasher};
use crate::rules::apps::ORPHAN;
use crate::safety::{is_protected, is_within_allowed_roots};

use super::*;

pub fn plan_orphans(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    home: &Path,
    ids: Option<&[String]>,
    progress: &dyn ProgressSink,
) -> Result<CleanPlan, UninstallError> {
    let mut issues = Vec::new();
    let apps = discover(fs, inspector, home, &mut issues);
    let index = read_locations(fs, home, &mut issues);
    let mut items: Vec<PlanItem> = index
        .par_iter()
        .filter(|e| is_orphan(e.loc, &e.name, e.entry.kind, &apps))
        .map(|e| PlanItem {
            id: item_id(&e.entry.path),
            category: ORPHAN,
            path: e.entry.path.clone(),
            size: size_of(fs, &e.entry.path, progress),
            kind: e.entry.kind,
        })
        .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    filter_ids(&mut items, ids)?;
    Ok(CleanPlan { items, skipped: issues_to_skipped(issues) })
}

pub fn apply_orphans(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    trasher: &dyn Trasher,
    home: &Path,
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    // Installed apps are re-read now: something installed since the plan claims its data back.
    let apps = discover(fs, inspector, home, &mut Vec::new());
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let check = || -> Result<(), String> {
                if is_protected(&item.path, home) || !is_within_allowed_roots(&item.path, &[home.to_path_buf()]) {
                    return Err("outside the folders cmac may touch".into());
                }
                let loc = location_of(home, &item.path).ok_or("not directly inside a known app data folder")?;
                let name = item.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                if !is_orphan(loc, &name, item.kind, &apps) {
                    return Err("no longer orphaned (an installed app may use it)".into());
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
