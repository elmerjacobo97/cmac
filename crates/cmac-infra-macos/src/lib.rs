//! Real macOS adapters implementing the `cmac-core` ports.

mod apps;
mod config;
mod clone;
mod fs;
mod hash;
mod history;
mod launch;
mod maintenance;
mod packages;
mod restore;
mod system;
mod trash;
mod volumes;

pub use apps::MacAppInspector;
pub use config::{config_path, ignore_path, read_config_file, read_ignore_file, write_ignore_file};
pub use clone::MacFileCloner;
pub use fs::StdFileSystem;
pub use hash::Blake3Hasher;
pub use history::FileHistory;
pub use launch::MacLaunchInspector;
pub use maintenance::MacMaintenance;
pub use packages::MacPackages;
pub use restore::MacRestorer;
pub use system::MacSystem;
pub use trash::MacTrasher;
pub use volumes::{Volume, available_capacity, volumes_of};

/// Directories that only duplicate data already reachable through firmlinks
/// (`/Users`, `/Applications`, ... live on the Data volume and also appear under
/// `/System/Volumes/Data`). Scanning both would count everything twice.
pub const FIRMLINK_DUPLICATES: &[&str] = &["/System/Volumes"];
