//! `undo`.

use cmac_core::domain::{Outcome, UndoItem, UndoOutcome, UndoPlan};
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct UndoOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub dry_run: bool,
    pub total_bytes: u64,
    pub items: Vec<UndoItemDto>,
    pub skipped: Vec<SkippedDto>,
    /// Present after `--apply`.
    pub results: Option<Vec<UndoResultDto>>,
}

#[derive(Debug, Serialize)]
pub struct UndoItemDto {
    pub id: String,
    pub path: String,
    pub trash_path: String,
    pub category: String,
    pub bytes: u64,
    pub removed_by: String,
    pub removed_at_unix: u64,
}

#[derive(Debug, Serialize)]
pub struct UndoResultDto {
    pub id: String,
    pub path: String,
    pub status: &'static str,
    pub message: Option<String>,
}

impl From<&UndoItem> for UndoItemDto {
    fn from(i: &UndoItem) -> Self {
        UndoItemDto {
            id: i.id.clone(),
            path: i.path.display().to_string(),
            trash_path: i.trashed.path.display().to_string(),
            category: i.category.clone(),
            bytes: i.size,
            removed_by: i.command.clone(),
            removed_at_unix: unix(i.removed_at).unwrap_or(0),
        }
    }
}

impl UndoOutput {
    pub fn new(plan: &UndoPlan, results: Option<&[UndoOutcome]>) -> Self {
        let result = |o: &UndoOutcome| {
            let (status, message) = match &o.outcome {
                Outcome::Done(_) => ("done", None),
                Outcome::Skipped(why) => ("skipped", Some(why.clone())),
                Outcome::Failed(why) => ("failed", Some(why.clone())),
            };
            UndoResultDto { id: o.item.id.clone(), path: o.item.path.display().to_string(), status, message }
        };
        UndoOutput {
            schema_version: SCHEMA_VERSION,
            command: "undo",
            dry_run: results.is_none(),
            total_bytes: plan.total(),
            items: plan.items.iter().map(UndoItemDto::from).collect(),
            skipped: plan.skipped.iter().map(|s| SkippedDto { what: s.what.clone(), reason: s.reason.clone() }).collect(),
            results: results.map(|r| r.iter().map(result).collect()),
        }
    }
}
