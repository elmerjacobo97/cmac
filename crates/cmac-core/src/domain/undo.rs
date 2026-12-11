use super::{Outcome, Skipped, Trashed};
use std::path::PathBuf;
use std::time::SystemTime;

/// Something in the Trash that can be put back where it was.
#[derive(Debug, Clone)]
pub struct UndoItem {
    pub id: String,
    /// Where it was, and goes back to.
    pub path: PathBuf,
    pub trashed: Trashed,
    pub category: String,
    pub size: u64,
    /// The command that removed it, and when.
    pub command: String,
    pub removed_at: SystemTime,
}

#[derive(Debug, Clone, Default)]
pub struct UndoPlan {
    /// Newest run first; within a run, parent folders before what is inside them.
    pub items: Vec<UndoItem>,
    pub skipped: Vec<Skipped>,
}

impl UndoPlan {
    pub fn total(&self) -> u64 {
        self.items.iter().map(|i| i.size).sum()
    }
}

#[derive(Debug, Clone)]
pub struct UndoOutcome {
    pub item: UndoItem,
    pub outcome: Outcome,
}
