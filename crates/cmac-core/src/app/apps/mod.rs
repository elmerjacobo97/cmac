//! Apps: listing them, uninstalling one, and finding what removed ones left behind.

mod discover;
mod matching;
mod list;
mod uninstall;
mod orphans;
#[cfg(test)]
mod tests;

pub use list::{list_apps, uninstall_blocks};
pub use orphans::{apply_orphans, plan_orphans};
pub use uninstall::{apply_uninstall, plan_uninstall};

pub(crate) use discover::{Installed, discover};
pub(crate) use matching::{claims, strip_decorations, valid_id, vendor};

use discover::{Entry, read_locations};
use matching::{Owner, is_apple, is_orphan, location_of, owner};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::SystemTime;

use crate::app::scan::{ScanOptions, scan};
use crate::domain::{App, PlanItem, ScanIssue, Skipped};
use crate::ports::{AppInspector, FileSystem, ProgressSink};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UninstallError {
    #[error("no installed app matches {query:?}{}", suggest(.suggestions))]
    NotFound { query: String, suggestions: Vec<String> },
    #[error("{query:?} matches several apps: {}. Use the bundle id or the full path", .candidates.join(", "))]
    Ambiguous { query: String, candidates: Vec<String> },
    #[error("{0} is an Apple app; cmac does not uninstall Apple apps (drag it to the Trash in Finder if macOS allows it)")]
    AppleApp(String),
    #[error("{name} has an unusual bundle id {id:?}; refusing to guess which files are its own")]
    InvalidBundleId { name: String, id: String },
    #[error("unknown item id(s): {0}. Run a dry run (without --apply) to list current ids")]
    UnknownIds(String),
}

fn suggest(s: &[String]) -> String {
    if s.is_empty() { ". Run `cmac apps` to list installed apps".into() } else { format!(". Did you mean: {}?", s.join(", ")) }
}

fn is_running(inspector: &dyn AppInspector, bundle: &Path) -> Result<bool, String> {
    inspector.running_executables().map(|exes| exes.iter().any(|e| e.starts_with(bundle))).map_err(|e| e.to_string())
}

fn size_of(fs: &dyn FileSystem, path: &Path, progress: &dyn ProgressSink) -> u64 {
    let leaf = ScanOptions { depth: 0, top_files: 0, ..Default::default() };
    scan(fs, path, &leaf, progress).map(|r| r.total_size).unwrap_or(0)
}

fn to_app(a: &Installed, size: u64, leftovers: &[&Entry], leftover_size: u64, last_used: Option<SystemTime>) -> App {
    let activity = leftovers.iter().filter_map(|e| e.entry.modified).max();
    App {
        path: a.path.clone(),
        name: a.name(),
        bundle_id: a.info.bundle_id.clone(),
        version: a.info.version.clone(),
        size,
        leftover_size,
        last_used,
        last_active: last_used.max(activity),
    }
}

fn issues_to_skipped(issues: Vec<ScanIssue>) -> Vec<Skipped> {
    issues.into_iter().map(|i| Skipped { what: i.path.display().to_string(), reason: i.message }).collect()
}

fn filter_ids(items: &mut Vec<PlanItem>, ids: Option<&[String]>) -> Result<(), UninstallError> {
    if let Some(ids) = ids {
        let have: BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
        if !missing.is_empty() {
            return Err(UninstallError::UnknownIds(missing.join(", ")));
        }
        items.retain(|i| ids.contains(&i.id));
    }
    Ok(())
}
