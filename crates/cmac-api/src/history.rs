//! `history`.

use cmac_core::app::HistoryPrunePlan;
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

#[derive(Debug, Serialize)]
pub struct HistoryPruneOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub mode: &'static str,
    pub total_runs: usize,
    pub total_entries: usize,
    pub keep_runs: usize,
    pub keep_entries: usize,
    pub remove_runs: usize,
    pub remove_entries: usize,
    pub unreadable_dropped: usize,
    pub changed: bool,
}

impl HistoryPruneOutput {
    pub fn dry_run(plan: &HistoryPrunePlan) -> Self {
        Self::from_plan(plan, "dry_run", false)
    }

    pub fn applied(plan: &HistoryPrunePlan) -> Self {
        Self::from_plan(plan, "applied", plan.has_changes())
    }

    fn from_plan(plan: &HistoryPrunePlan, mode: &'static str, changed: bool) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "history-prune",
            mode,
            total_runs: plan.total_runs,
            total_entries: plan.total_entries,
            keep_runs: plan.keep_runs,
            keep_entries: plan.keep_entries,
            remove_runs: plan.remove_runs,
            remove_entries: plan.remove_entries,
            unreadable_dropped: plan.unreadable,
            changed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_history_prune_output() {
        let plan = HistoryPrunePlan {
            total_runs: 5,
            total_entries: 12,
            keep_runs: 2,
            keep_entries: 4,
            remove_runs: 3,
            remove_entries: 8,
            unreadable: 1,
            kept: Vec::new(),
        };
        let dry = HistoryPruneOutput::dry_run(&plan);
        assert_eq!(dry.command, "history-prune");
        assert_eq!(dry.mode, "dry_run");
        assert!(!dry.changed);
        assert_eq!(dry.remove_runs, 3);
        assert_eq!(dry.unreadable_dropped, 1);

        let applied = HistoryPruneOutput::applied(&plan);
        assert_eq!(applied.mode, "applied");
        assert!(applied.changed);
    }
}
