use super::scan::ScanIssue;
use std::path::PathBuf;

/// How safe it is to remove a category without asking the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Risk {
    /// Regenerable data (caches, build output). Safe to remove.
    Safe,
    /// May contain things the user cares about; a human must decide.
    Review,
    /// Never select automatically.
    Dangerous,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Risk::Safe => "safe",
            Risk::Review => "review",
            Risk::Dangerous => "dangerous",
        }
    }
}

/// A known kind of cleanable data. `id` is a stable slug used in JSON output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub risk: Risk,
    /// Practical advice: what happens after removal, what to check first.
    pub hint: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathStat {
    pub path: PathBuf,
    pub size: u64,
    pub files: u64,
}

#[derive(Debug, Clone)]
pub struct CategoryStat {
    pub category: Category,
    pub paths: Vec<PathStat>,
    pub total: u64,
    pub files: u64,
    /// Bytes in files older than the rule's age threshold (e.g. old Downloads).
    pub old_bytes: Option<u64>,
    pub old_after_days: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct StatsReport {
    pub categories: Vec<CategoryStat>,
    pub issues: Vec<ScanIssue>,
}

impl StatsReport {
    pub fn total_for(&self, risk: Risk) -> u64 {
        self.categories.iter().filter(|c| c.category.risk == risk).map(|c| c.total).sum()
    }
}
