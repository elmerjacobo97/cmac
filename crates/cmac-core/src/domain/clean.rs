use super::scan::NodeKind;
use super::stats::Category;
use std::path::PathBuf;

/// What `cmac clean` is allowed to do with a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanPolicy {
    /// Remove the *children* of each location, never the location itself.
    Contents,
    /// Remove the matched folders themselves (project artifacts).
    Whole,
    /// Never removed by cmac; the hint explains the proper tool.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposal {
    /// Move to the Trash (recoverable). Does not free space until it is emptied.
    Trash,
    /// Delete for good.
    Permanent,
}

/// One removable thing. `id` is derived from the path, so it is stable between
/// runs and lets a later `--apply` refer to what a dry run showed.
#[derive(Debug, Clone)]
pub struct PlanItem {
    pub id: String,
    pub category: Category,
    pub path: PathBuf,
    pub size: u64,
    pub kind: NodeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub what: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct CleanPlan {
    /// Sorted by size, biggest first.
    pub items: Vec<PlanItem>,
    pub skipped: Vec<Skipped>,
}

impl CleanPlan {
    pub fn total(&self) -> u64 {
        self.items.iter().map(|i| i.size).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// With where it landed, when it went to the Trash.
    Done(Option<Trashed>),
    Skipped(String),
    Failed(String),
}

impl Outcome {
    pub fn is_done(&self) -> bool {
        matches!(self, Outcome::Done(_))
    }
}

/// Inode identity: the same file keeps it when it is moved within a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    pub dev: u64,
    pub ino: u64,
}

/// An item that was moved to the Trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trashed {
    pub path: PathBuf,
    /// `None` when it could not be read; such an item is never restored.
    pub id: Option<FileId>,
}

#[derive(Debug, Clone)]
pub struct ItemOutcome {
    pub item: PlanItem,
    pub outcome: Outcome,
}

#[derive(Debug, Clone)]
pub struct CleanReport {
    pub disposal: Disposal,
    pub outcomes: Vec<ItemOutcome>,
}

impl CleanReport {
    pub fn done_bytes(&self) -> u64 {
        self.outcomes.iter().filter(|o| o.outcome.is_done()).map(|o| o.item.size).sum()
    }

    pub fn count(&self, f: impl Fn(&Outcome) -> bool) -> usize {
        self.outcomes.iter().filter(|o| f(&o.outcome)).count()
    }
}
