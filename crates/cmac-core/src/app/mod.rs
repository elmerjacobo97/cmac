//! Use cases. They return data; they never print.

mod apps;
mod clean;
mod guard;
mod projects;
mod scan;
mod stats;

pub use apps::{UninstallError, apply_orphans, apply_uninstall, list_apps, plan_orphans, plan_uninstall};
pub use scan::{ScanError, ScanOptions, scan};
pub use clean::{CleanError, Selection, apply_clean, plan_clean};
pub use stats::{StatsOptions, stats};
