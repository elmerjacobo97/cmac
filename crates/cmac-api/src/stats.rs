//! `stats`.

use cmac_core::domain::{Risk, StatsReport};
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct StatsOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub categories: Vec<CategoryDto>,
    pub safe_bytes: u64,
    pub review_bytes: u64,
    pub issues: Vec<IssueDto>,
}

#[derive(Debug, Serialize)]
pub struct CategoryDto {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// "safe" | "review" | "dangerous"
    pub risk: &'static str,
    pub hint: &'static str,
    pub bytes: u64,
    pub files: u64,
    /// Bytes in files older than `old_after_days` (only for categories with an age rule).
    pub old_bytes: Option<u64>,
    pub old_after_days: Option<u64>,
    pub paths: Vec<FileDto>,
}

impl From<&StatsReport> for StatsOutput {
    fn from(r: &StatsReport) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "stats",
            categories: r
                .categories
                .iter()
                .map(|c| CategoryDto {
                    id: c.category.id,
                    name: c.category.name,
                    description: c.category.description,
                    risk: c.category.risk.as_str(),
                    hint: c.category.hint,
                    bytes: c.total,
                    files: c.files,
                    old_bytes: c.old_bytes,
                    old_after_days: c.old_after_days,
                    paths: c
                        .paths
                        .iter()
                        .map(|p| FileDto { path: p.path.to_string_lossy().into_owned(), bytes: p.size })
                        .collect(),
                })
                .collect(),
            safe_bytes: r.total_for(Risk::Safe),
            review_bytes: r.total_for(Risk::Review),
            issues: issues_dto(&r.issues),
        }
    }
}
