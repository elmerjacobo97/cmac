//! Pure domain types. No I/O or serialization.

mod scan;
mod size;
mod stats;

pub use scan::{LargeFile, Node, NodeKind, ScanIssue, ScanReport};
pub use size::Size;
pub use stats::{Category, CategoryStat, PathStat, Risk, StatsReport};
