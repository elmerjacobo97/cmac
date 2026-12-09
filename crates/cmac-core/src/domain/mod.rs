//! Pure domain types. No I/O or serialization.

mod scan;
mod size;

pub use scan::{LargeFile, Node, NodeKind, ScanIssue, ScanReport};
pub use size::Size;
