//! Adaptadores reales para macOS que implementan los puertos de `cmac-core`.

mod fs;

pub use fs::StdFileSystem;
