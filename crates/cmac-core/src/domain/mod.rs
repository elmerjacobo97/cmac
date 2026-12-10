//! Pure domain types. No I/O or serialization.

mod apps;
mod clean;
mod scan;
mod size;
mod stats;

pub use apps::{App, AppsReport, UninstallPlan};
pub use clean::{CleanPlan, CleanPolicy, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem, Skipped};
pub use scan::{LargeFile, Node, NodeKind, ScanIssue, ScanReport};
pub use size::Size;
pub use stats::{Category, CategoryStat, PathStat, Risk, StatsReport};
