//! Ports: contracts that infrastructure must implement.

use crate::domain::{NodeKind, ScanIssue};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Inode identity (to avoid counting hardlinks twice).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    pub dev: u64,
    pub ino: u64,
}

#[derive(Debug, Clone)]
pub struct FsEntry {
    pub path: PathBuf,
    pub kind: NodeKind,
    /// Real size on disk (allocated blocks), not the apparent size.
    pub disk_size: u64,
    pub id: Option<FileId>,
    pub nlink: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Default)]
pub struct DirListing {
    pub entries: Vec<FsEntry>,
    /// Entries that could not be read individually.
    pub issues: Vec<ScanIssue>,
}

/// Read-only file system access. Never follows symlinks.
pub trait FileSystem: Send + Sync {
    fn stat(&self, path: &Path) -> io::Result<FsEntry>;
    fn read_dir(&self, path: &Path) -> io::Result<DirListing>;
}

/// The only way cmac removes anything. Implemented in infrastructure and reachable
/// from core exclusively through `app::apply_clean`.
pub trait Trasher {
    /// Move to the Trash (recoverable).
    fn trash(&self, path: &Path) -> io::Result<()>;
    /// Delete for good. Must never follow symlinks.
    fn remove_permanently(&self, path: &Path) -> io::Result<()>;
}

/// Progress receiver; each frontend renders it its own way.
pub trait ProgressSink: Send + Sync {
    fn on_dir_scanned(&self, dirs_so_far: u64, current: &Path);
}

pub struct NoProgress;

impl ProgressSink for NoProgress {
    fn on_dir_scanned(&self, _: u64, _: &Path) {}
}
