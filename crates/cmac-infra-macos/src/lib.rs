//! Adaptadores reales para macOS que implementan los puertos de `cmac-core`.

mod fs;
mod trash;

pub use fs::StdFileSystem;
pub use trash::MacTrasher;

/// Directories that only duplicate data already reachable through firmlinks
/// (`/Users`, `/Applications`, ... live on the Data volume and also appear under
/// `/System/Volumes/Data`). Scanning both would count everything twice.
pub const FIRMLINK_DUPLICATES: &[&str] = &["/System/Volumes"];
