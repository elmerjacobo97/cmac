//! Use cases. They return data; they never print.

mod clean;
mod projects;
mod scan;
mod stats;

pub use scan::{ScanError, ScanOptions, scan};
pub use clean::{CleanError, Selection, apply_clean, plan_clean};
pub use stats::{StatsOptions, stats};
