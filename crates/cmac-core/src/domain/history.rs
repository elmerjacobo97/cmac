use super::{Disposal, Size, Trashed};
use std::path::PathBuf;
use std::time::SystemTime;

/// One thing an `--apply` removed, or tried to and could not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// When the run happened (all entries of a run share it).
    pub at: SystemTime,
    pub command: String,
    pub disposal: Disposal,
    pub category: String,
    pub path: PathBuf,
    pub size: u64,
    /// `None` when it was removed; the error otherwise.
    pub error: Option<String>,
    /// Where it went, if it went to the Trash. Absent in records made before `undo`.
    pub trashed: Option<Trashed>,
}

/// The entries of one `--apply`.
#[derive(Debug, Clone)]
pub struct HistoryRun {
    pub at: SystemTime,
    pub command: String,
    pub disposal: Disposal,
    pub entries: Vec<HistoryEntry>,
}

impl HistoryRun {
    pub fn removed(&self) -> usize {
        self.entries.iter().filter(|e| e.error.is_none()).count()
    }

    pub fn removed_bytes(&self) -> Size {
        Size(self.entries.iter().filter(|e| e.error.is_none()).map(|e| e.size).sum())
    }
}

#[derive(Debug, Clone, Default)]
pub struct History {
    /// Newest first.
    pub runs: Vec<HistoryRun>,
    /// Records that could not be parsed.
    pub unreadable: usize,
}
