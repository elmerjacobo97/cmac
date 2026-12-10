//! `apps`.

use cmac_core::domain::{App, AppsReport};
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct AppDto {
    pub name: String,
    pub bundle_id: String,
    pub version: Option<String>,
    pub path: String,
    /// Size of the .app bundle.
    pub bytes: u64,
    /// Size of its files in ~/Library.
    pub leftover_bytes: u64,
    /// Last opened (Spotlight), seconds since the Unix epoch; null when unknown.
    pub last_used_unix: Option<u64>,
    /// Best estimate of last use: the later of `last_used_unix` and the newest change to its data.
    pub last_active_unix: Option<u64>,
}

impl From<&App> for AppDto {
    fn from(a: &App) -> Self {
        Self {
            name: a.name.clone(),
            bundle_id: a.bundle_id.clone(),
            version: a.version.clone(),
            path: a.path.to_string_lossy().into_owned(),
            bytes: a.size,
            leftover_bytes: a.leftover_size,
            last_used_unix: a.last_used.and_then(unix),
            last_active_unix: a.last_active.and_then(unix),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AppsOutput {
    pub schema_version: u32,
    pub command: &'static str,
    /// Biggest total footprint first.
    pub apps: Vec<AppDto>,
    /// Apps + leftovers of the listed apps.
    pub total_bytes: u64,
    pub issues: Vec<IssueDto>,
}

impl AppsOutput {
    pub fn new(r: &AppsReport, apps: &[&App]) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "apps",
            apps: apps.iter().map(|a| AppDto::from(*a)).collect(),
            total_bytes: apps.iter().map(|a| a.size + a.leftover_size).sum(),
            issues: issues_dto(&r.issues),
        }
    }
}
