//! Clean use cases: `plan_clean` decides what could go, `apply_clean` removes it.
//!
//! Nothing is removed by `plan_clean`. `apply_clean` re-checks every item against the
//! live file system right before acting, so a stale or hand-edited plan cannot reach
//! a protected path.

mod sources;
mod plan;
mod apply;
mod shared;
#[cfg(test)]
mod tests;

pub use apply::apply_clean;
pub use plan::plan_clean;

use sources::{Source, all_sources};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::domain::Disposal;

#[derive(Debug, Clone)]
pub struct Selection {
    /// Explicit categories. Empty means "every safe category".
    pub categories: Vec<String>,
    /// Categories skipped during implicit selection (ignored when `categories` names them).
    pub exclude_categories: Vec<String>,
    /// With no explicit categories, plan the `review` ones too. For frontends where the
    /// user then picks items one by one.
    pub every_risk: bool,
    /// Restrict to these item ids (from a previous dry run).
    pub ids: Option<Vec<String>>,
    /// Folders to search for project artifacts.
    pub projects: Vec<PathBuf>,
    /// Only items unmodified for this many days (applies to every category; overrides Downloads' default).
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

/// Stable id: `c-` + 10 hex digits of FNV-1a(path bytes).
pub fn item_id(path: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.as_os_str().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("c-{:010x}", h & 0xff_ffff_ffff)
}
