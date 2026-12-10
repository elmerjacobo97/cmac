//! Use cases. They return data; they never print.

mod agents;
mod apps;
mod clean;
mod dupes;
mod guard;
mod history;
mod ignore;
mod installer;
mod large;
mod live;
mod projects;
mod scan;
mod stats;
mod walk;

pub use apps::{UninstallError, apply_orphans, apply_uninstall, list_apps, plan_orphans, plan_uninstall, uninstall_blocks};
pub use agents::{apply_agents, list_agents};
pub use dupes::{apply_dupes, plan_dupes};
pub use large::{LargeOptions, apply_large, plan_large};
pub use walk::FindError;
pub use scan::{ScanError, ScanOptions, scan};
pub use clean::{CleanError, Selection, apply_clean, plan_clean};
pub use stats::{StatsOptions, stats};
pub use history::{history, record_history};
pub use installer::{apply_installers, plan_installers};
pub use ignore::{Guarded, IGNORED_REASON, IgnoreError, IgnoreList};
