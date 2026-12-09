//! Use cases. They return data; they never print.

mod projects;
mod scan;
mod stats;

pub use scan::{ScanError, ScanOptions, scan};
pub use stats::{StatsOptions, stats};
