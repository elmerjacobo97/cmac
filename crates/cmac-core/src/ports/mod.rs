//! Ports: contracts that infrastructure must implement.

use crate::domain::{NodeKind, ScanIssue, Via};
use crate::domain::{HistoryEntry, Trashed};
use crate::domain::{Battery, Disk, Load, Memory, Process, VolumeDisk};
use std::time::Duration;
use std::io;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use crate::domain::FileId;

#[derive(Debug, Clone)]
pub struct FsEntry {
    pub path: PathBuf,
    pub kind: NodeKind,
    /// Real size on disk (allocated blocks), not the apparent size.
    pub disk_size: u64,
    /// Apparent length in bytes (`st_size`). Used to compare file contents.
    pub len: u64,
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
    /// Where a symlink points, as written (it may be relative).
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;
    /// `path` with every symlink along it followed.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
}

/// Read-only facts about the machine. `None` when something cannot be read.
pub trait SystemInspector {
    /// The volume holding `path`.
    fn disk(&self, path: &Path) -> Option<Disk>;
    /// Additional user-visible mounted volumes (external drives, secondary disks).
    fn volumes(&self) -> Vec<VolumeDisk> {
        Vec::new()
    }
    fn memory(&self) -> Option<Memory>;
    fn load(&self) -> Option<Load>;
    /// The `limit` processes using the most CPU right now.
    fn processes(&self, limit: usize) -> Vec<Process>;
    fn uptime(&self) -> Option<Duration>;
    fn battery(&self) -> Option<Battery>;
}

/// What a cleanup task would find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// The program is not installed.
    Missing,
    Nothing,
    Pending {
        /// The program's own estimate; 0 when it cannot say.
        bytes: u64,
        /// Every cache or store it may change, when only the program knows.
        locations: Vec<PathBuf>,
    },
}

/// Cleanups done by other programs. `run` is one of the two ways cmac removes things
/// outside the `Trasher`; only `app::apply_prune` calls it.
pub trait Maintenance: Send + Sync {
    /// Reads only. `task` is an id of `rules::prune::TASKS`.
    fn preview(&self, task: &str) -> io::Result<Preview>;
    fn run(&self, command: &[&str]) -> io::Result<()>;
}

/// How cmac removes files. Implemented in infrastructure and reachable
/// from core exclusively through `app::apply_clean`.
pub trait Trasher {
    /// Move to the Trash (recoverable). Says where it landed, when the system tells.
    fn trash(&self, path: &Path) -> io::Result<Option<Trashed>>;
    /// Delete for good. Must never follow symlinks.
    fn remove_permanently(&self, path: &Path) -> io::Result<()>;
}

/// What cmac needs from an app bundle's `Contents/Info.plist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleInfo {
    pub bundle_id: String,
    /// `CFBundleDisplayName` or `CFBundleName`.
    pub display_name: Option<String>,
    /// `CFBundleShortVersionString`.
    pub version: Option<String>,
}

#[derive(Debug, Default)]
pub struct HistoryRead {
    /// Oldest first.
    pub entries: Vec<HistoryEntry>,
    /// Records that could not be parsed.
    pub unreadable: usize,
}

impl<T: Trasher + ?Sized> Trasher for &T {
    fn trash(&self, path: &Path) -> io::Result<Option<Trashed>> {
        (**self).trash(path)
    }

    fn remove_permanently(&self, path: &Path) -> io::Result<()> {
        (**self).remove_permanently(path)
    }
}

/// Puts things back from the Trash. Reachable only from `app::apply_undo`.
pub trait Restorer {
    /// Moves `from` to `to`, creating missing parent folders. Must fail if `to` exists.
    fn restore(&self, from: &Path, to: &Path) -> io::Result<()>;
}

/// Where the record of removed items is kept.
pub trait HistoryLog: Send + Sync {
    fn append(&self, entries: &[HistoryEntry]) -> io::Result<()>;
    fn read(&self) -> io::Result<HistoryRead>;
    /// Replaces the entire log with `entries` (oldest first), atomically where supported.
    fn replace(&self, entries: &[HistoryEntry]) -> io::Result<()>;
}

/// A file held open by a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFile {
    /// Process (command) name.
    pub process: String,
    pub path: PathBuf,
}

/// Read-only questions about installed apps.
pub trait AppInspector: Send + Sync {
    fn read_bundle(&self, app: &Path) -> io::Result<BundleInfo>;
    /// Absolute paths of the executables of running processes.
    fn running_executables(&self) -> io::Result<Vec<PathBuf>>;
    /// Files the current user's processes have open (`lsof`).
    fn open_files(&self) -> io::Result<Vec<OpenFile>>;
    /// When each app was last opened (Spotlight). Best effort: `None` when unknown.
    fn last_used(&self, apps: &[PathBuf]) -> Vec<Option<SystemTime>>;
}

/// Reads file contents to compare them (duplicate detection). Read-only.
pub trait ContentHasher: Send + Sync {
    /// Hash of the first and last `chunk` bytes (the whole file if it is smaller than 2 * chunk).
    fn hash_ends(&self, path: &Path, chunk: u64) -> io::Result<[u8; 32]>;
    fn hash_full(&self, path: &Path) -> io::Result<[u8; 32]>;
}

/// Replaces one verified duplicate with a copy-on-write clone of its keeper.
pub trait FileCloner: Send + Sync {
    fn clone_over(&self, source: &Path, destination: &Path, expected_hash: [u8; 32]) -> io::Result<()>;
}

/// The parts of a launchd job plist cmac cares about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchJob {
    pub label: Option<String>,
    /// `Program`, else the first element of `ProgramArguments`.
    pub program: Option<PathBuf>,
    pub run_at_load: bool,
    /// `KeepAlive` is true or a dictionary of conditions.
    pub keep_alive: bool,
}

pub trait LaunchInspector: Send + Sync {
    fn read_job(&self, plist: &Path) -> io::Result<LaunchJob>;
    /// Labels loaded in the current user's launchd domain.
    fn loaded_labels(&self) -> io::Result<HashSet<String>>;
}

/// A tool as its package manager reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: Option<String>,
    pub paths: Vec<PathBuf>,
    pub requested: bool,
    /// Names of the packages it depends on.
    pub needs: Vec<String>,
    /// npm only: the folder it was installed under, when not the default one.
    pub prefix: Option<PathBuf>,
}

/// Asks package managers what they installed. Read-only.
pub trait PackageInspector: Send + Sync {
    /// `None` when that manager is not on this Mac.
    fn installed(&self, via: Via) -> io::Result<Option<Vec<Package>>>;
}

/// The one other way cmac removes something: asking a package manager to. It does not
/// go through the Trash. Reachable only from `app::apply_tool`.
pub trait PackageRemover {
    fn uninstall(&self, via: Via, name: &str, prefix: Option<&Path>) -> io::Result<()>;
}

/// Progress receiver; each frontend renders it its own way.
pub trait ProgressSink: Send + Sync {
    fn on_dir_scanned(&self, dirs_so_far: u64, current: &Path);
}

pub struct NoProgress;

impl ProgressSink for NoProgress {
    fn on_dir_scanned(&self, _: u64, _: &Path) {}
}
