//! Pure domain types. No I/O or serialization.

mod apps;
mod clean;
mod doctor;
mod files;
mod history;
mod scan;
mod size;
mod stats;
mod status;
mod tools;
mod undo;

pub use apps::{App, AppsReport, UninstallPlan};
pub use files::{Agent, AgentScope, AgentStatus, AgentsReport, DupeGroup, DupesPlan};
pub use clean::{CleanPlan, CleanPolicy, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem, Skipped, FileId, Trashed};
pub use doctor::{AccessStatus, CheckStatus, DoctorCheck, DoctorInput, DoctorReport, ToolProbe};
pub use undo::{UndoItem, UndoOutcome, UndoPlan};
pub use scan::{LargeFile, Node, NodeKind, ScanIssue, ScanReport};
pub use size::Size;
pub use tools::{Tool, ToolsReport, Via};
pub use history::{History, HistoryEntry, HistoryRun};
pub use stats::{Category, CategoryStat, PathStat, Risk, StatsReport};
pub use status::{Battery, Disk, Load, Memory, Process, StatusReport, VolumeDisk};
