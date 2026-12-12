//! The JSON contract shared by `--json`, the agent skill and future frontends.

mod scan;
mod stats;
mod status;
mod clean;
mod doctor;
mod apps;
mod dupes;
mod agents;
mod history;
mod ignore;
mod tools;
mod undo;

pub use agents::*;
pub use apps::*;
pub use clean::*;
pub use doctor::*;
pub use dupes::*;
pub use history::*;
pub use ignore::*;
pub use scan::*;
pub use stats::*;
pub use status::*;
pub use tools::*;
pub use undo::*;

use cmac_core::domain::NodeKind;
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

/// Bump when the JSON shape changes in an incompatible way.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct IssueDto {
    pub path: String,
    pub message: String,
    pub permission_denied: bool,
}

fn issues_dto(issues: &[cmac_core::domain::ScanIssue]) -> Vec<IssueDto> {
    issues
        .iter()
        .map(|i| IssueDto {
            path: i.path.to_string_lossy().into_owned(),
            message: i.message.clone(),
            permission_denied: i.permission_denied,
        })
        .collect()
}

fn kind_str(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Dir => "dir",
        NodeKind::File => "file",
        NodeKind::Symlink => "symlink",
        NodeKind::Other => "other",
    }
}

fn unix(t: SystemTime) -> Option<u64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}
