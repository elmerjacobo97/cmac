//! `history`.

use cmac_core::domain::{Disposal, History};
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct HistoryOutput {
    pub schema_version: u32,
    pub command: &'static str,
    /// Newest first.
    pub runs: Vec<HistoryRunDto>,
    /// Records in the log that could not be read.
    pub unreadable: usize,
}

#[derive(Debug, Serialize)]
pub struct HistoryRunDto {
    pub at_unix: u64,
    pub command: String,
    pub mode: &'static str,
    pub done_bytes: u64,
    pub items: Vec<HistoryItemDto>,
}

#[derive(Debug, Serialize)]
pub struct HistoryItemDto {
    pub path: String,
    pub category: String,
    pub bytes: u64,
    pub status: &'static str,
    pub message: Option<String>,
}

impl From<&History> for HistoryOutput {
    fn from(h: &History) -> Self {
        let runs = h
            .runs
            .iter()
            .map(|r| HistoryRunDto {
                at_unix: unix(r.at).unwrap_or(0),
                command: r.command.clone(),
                mode: match r.disposal {
                    Disposal::Trash => "trash",
                    Disposal::Permanent => "permanent",
                },
                done_bytes: r.removed_bytes().0,
                items: r
                    .entries
                    .iter()
                    .map(|e| HistoryItemDto {
                        path: e.path.display().to_string(),
                        category: e.category.clone(),
                        bytes: e.size,
                        status: if e.error.is_none() { "done" } else { "failed" },
                        message: e.error.clone(),
                    })
                    .collect(),
            })
            .collect();
        HistoryOutput { schema_version: SCHEMA_VERSION, command: "history", runs, unreadable: h.unreadable }
    }
}
