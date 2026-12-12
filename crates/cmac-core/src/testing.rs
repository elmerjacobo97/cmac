//! In-memory file system for use-case tests (no real disk access).

use crate::domain::{NodeKind, Via};
use crate::ports::{Package, PackageInspector, PackageRemover};
use crate::ports::{AppInspector, BundleInfo, ContentHasher, DirListing, FileCloner, FileId, FileSystem, FsEntry, LaunchInspector, LaunchJob, OpenFile, Trasher};
use crate::domain::HistoryEntry;
use crate::domain::{Battery, Disk, Load, Memory, Process};
use crate::ports::SystemInspector;
use crate::ports::{Maintenance, Preview};
use crate::ports::{HistoryLog, HistoryRead};
use std::sync::Mutex;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Default)]
pub struct FakeFileSystem {
    entries: HashMap<PathBuf, FsEntry>,
    children: HashMap<PathBuf, Vec<PathBuf>>,
    denied: HashSet<PathBuf>,
    targets: HashMap<PathBuf, PathBuf>,
}

impl FakeFileSystem {
    pub fn new() -> Self {
        Self::default()
    }

    fn insert(&mut self, e: FsEntry) {
        if let Some(parent) = e.path.parent() {
            self.children.entry(parent.to_path_buf()).or_default().push(e.path.clone());
        }
        self.entries.insert(e.path.clone(), e);
    }

    pub fn dir(&mut self, path: &str, disk_size: u64) {
        self.insert(FsEntry {
            path: path.into(),
            kind: NodeKind::Dir,
            disk_size,
            len: disk_size,
            id: None,
            nlink: 1,
            modified: None,
        });
    }

    pub fn file(&mut self, path: &str, disk_size: u64) {
        self.insert(FsEntry {
            path: path.into(),
            kind: NodeKind::File,
            disk_size,
            len: disk_size,
            id: None,
            nlink: 1,
            modified: None,
        });
    }

    pub fn symlink(&mut self, path: &str, disk_size: u64) {
        self.insert(FsEntry {
            path: path.into(),
            kind: NodeKind::Symlink,
            disk_size,
            len: disk_size,
            id: None,
            nlink: 1,
            modified: None,
        });
    }

    /// A symlink pointing at `target`.
    pub fn link(&mut self, path: &str, target: &str) {
        self.symlink(path, 0);
        self.targets.insert(path.into(), target.into());
    }

    /// A file with a known modification time.
    pub fn file_modified(&mut self, path: &str, disk_size: u64, modified: SystemTime) {
        self.file(path, disk_size);
        self.entries.get_mut(Path::new(path)).unwrap().modified = Some(modified);
    }

    /// A directory living on a specific device (to test mount-point handling).
    pub fn dir_on_device(&mut self, path: &str, dev: u64) {
        self.dir(path, 0);
        self.entries.get_mut(Path::new(path)).unwrap().id = Some(FileId { dev, ino: 0 });
    }

    /// Two paths pointing to the same inode.
    pub fn hardlink(&mut self, a: &str, b: &str, disk_size: u64, dev: u64, ino: u64) {
        for p in [a, b] {
            self.insert(FsEntry {
                path: p.into(),
                kind: NodeKind::File,
                disk_size,
                len: disk_size,
                id: Some(FileId { dev, ino }),
                nlink: 2,
                modified: None,
            });
        }
    }

    /// Simulates a directory without read permission.
    pub fn deny(&mut self, path: &str) {
        self.denied.insert(path.into());
    }
}

impl FileSystem for FakeFileSystem {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        let mut out = PathBuf::new();
        for part in path.components() {
            out.push(part);
            // Follow links, giving up on a loop.
            for _ in 0..8 {
                let Some(target) = self.targets.get(&out) else { break };
                let joined = out.parent().unwrap_or(Path::new("/")).join(target);
                out = PathBuf::new();
                for c in joined.components() {
                    match c {
                        std::path::Component::ParentDir => {
                            out.pop();
                        }
                        std::path::Component::CurDir => {}
                        other => out.push(other),
                    }
                }
            }
        }
        match self.entries.contains_key(&out) {
            true => Ok(out),
            false => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        self.targets.get(path).cloned().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
    }

    fn stat(&self, path: &Path) -> io::Result<FsEntry> {
        self.entries
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn read_dir(&self, path: &Path) -> io::Result<DirListing> {
        if self.denied.contains(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let entries = self
            .children
            .get(path)
            .map(|c| c.iter().map(|p| self.entries[p].clone()).collect())
            .unwrap_or_default();
        Ok(DirListing { entries, issues: vec![] })
    }
}

/// Records what would be removed, without touching anything.
#[derive(Default)]
pub struct FakeTrasher {
    trashed: Mutex<Vec<PathBuf>>,
    removed: Mutex<Vec<PathBuf>>,
    failing: Mutex<HashSet<PathBuf>>,
}

impl FakeTrasher {
    pub fn trashed(&self) -> Vec<PathBuf> {
        self.trashed.lock().unwrap().clone()
    }

    pub fn removed(&self) -> Vec<PathBuf> {
        self.removed.lock().unwrap().clone()
    }

    pub fn fail_on(&self, path: &str) {
        self.failing.lock().unwrap().insert(path.into());
    }

    fn check(&self, path: &Path) -> io::Result<()> {
        if self.failing.lock().unwrap().contains(path) {
            return Err(io::Error::other("simulated failure"));
        }
        Ok(())
    }
}

impl Trasher for FakeTrasher {
    fn trash(&self, path: &Path) -> io::Result<Option<crate::domain::Trashed>> {
        self.check(path)?;
        self.trashed.lock().unwrap().push(path.to_path_buf());
        Ok(None)
    }

    fn remove_permanently(&self, path: &Path) -> io::Result<()> {
        self.check(path)?;
        self.removed.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeFileCloner {
    cloned: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl FakeFileCloner {
    pub fn cloned(&self) -> Vec<(PathBuf, PathBuf)> {
        self.cloned.lock().unwrap().clone()
    }
}

impl FileCloner for FakeFileCloner {
    fn clone_over(&self, source: &Path, destination: &Path, _: [u8; 32]) -> io::Result<()> {
        self.cloned.lock().unwrap().push((source.into(), destination.into()));
        Ok(())
    }
}

/// Bundles, running processes and last-used dates, all in memory.
#[derive(Default)]
pub struct FakeAppInspector {
    bundles: HashMap<PathBuf, BundleInfo>,
    running: Mutex<Vec<PathBuf>>,
    open: Mutex<Vec<OpenFile>>,
    blind: Mutex<bool>,
    last_used: HashMap<PathBuf, SystemTime>,
}

impl FakeAppInspector {
    pub fn app(&mut self, path: &str, bundle_id: &str, display_name: Option<&str>) {
        self.bundles.insert(
            path.into(),
            BundleInfo { bundle_id: bundle_id.into(), display_name: display_name.map(Into::into), version: Some("1.0".into()) },
        );
    }

    /// Simulates a running process with this executable.
    pub fn run(&self, executable: &str) {
        self.running.lock().unwrap().push(executable.into());
    }

    /// Simulates `process` holding this file open.
    pub fn open(&self, process: &str, path: &str) {
        self.open.lock().unwrap().push(OpenFile { process: process.into(), path: path.into() });
    }

    /// Makes the process probes (`running_executables`, `open_files`) fail.
    pub fn blind(&self) {
        *self.blind.lock().unwrap() = true;
    }

    fn probe<T: Clone>(&self, v: &Mutex<Vec<T>>) -> io::Result<Vec<T>> {
        if *self.blind.lock().unwrap() {
            return Err(io::Error::other("probe failed"));
        }
        Ok(v.lock().unwrap().clone())
    }

    pub fn used(&mut self, path: &str, when: SystemTime) {
        self.last_used.insert(path.into(), when);
    }
}

impl AppInspector for FakeAppInspector {
    fn read_bundle(&self, app: &Path) -> io::Result<BundleInfo> {
        self.bundles.get(app).cloned().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn running_executables(&self) -> io::Result<Vec<PathBuf>> {
        self.probe(&self.running)
    }

    fn open_files(&self) -> io::Result<Vec<OpenFile>> {
        self.probe(&self.open)
    }

    fn last_used(&self, apps: &[PathBuf]) -> Vec<Option<SystemTime>> {
        apps.iter().map(|a| self.last_used.get(a).copied()).collect()
    }
}

/// Hashes in-memory contents registered per path.
#[derive(Default)]
pub struct FakeHasher {
    contents: HashMap<PathBuf, Vec<u8>>,
}

impl FakeHasher {
    pub fn content(&mut self, path: &str, bytes: &[u8]) {
        self.contents.insert(path.into(), bytes.to_vec());
    }

    fn digest(bytes: &[u8]) -> [u8; 32] {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        let mut out = [0u8; 32];
        out[..8].copy_from_slice(&h.finish().to_le_bytes());
        out
    }

    fn get(&self, path: &Path) -> io::Result<&Vec<u8>> {
        self.contents.get(path).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

impl ContentHasher for FakeHasher {
    fn hash_ends(&self, path: &Path, chunk: u64) -> io::Result<[u8; 32]> {
        let c = self.get(path)?;
        let n = (chunk as usize).min(c.len());
        Ok(Self::digest(&[&c[..n], &c[c.len() - n..]].concat()))
    }

    fn hash_full(&self, path: &Path) -> io::Result<[u8; 32]> {
        Ok(Self::digest(self.get(path)?))
    }
}

/// Launch job plists and loaded labels in memory. Unknown plists are unreadable.
#[derive(Default)]
pub struct FakeLaunchInspector {
    jobs: HashMap<PathBuf, LaunchJob>,
    loaded: HashSet<String>,
}

impl FakeLaunchInspector {
    pub fn job(&mut self, path: &str, job: LaunchJob) {
        self.jobs.insert(path.into(), job);
    }

    pub fn loaded(&mut self, label: &str) {
        self.loaded.insert(label.into());
    }
}

impl LaunchInspector for FakeLaunchInspector {
    fn read_job(&self, plist: &Path) -> io::Result<LaunchJob> {
        self.jobs.get(plist).cloned().ok_or_else(|| io::Error::other("not a valid plist"))
    }

    fn loaded_labels(&self) -> io::Result<HashSet<String>> {
        Ok(self.loaded.clone())
    }
}

/// History kept in memory.
#[derive(Default)]
pub struct FakeHistoryLog {
    entries: Mutex<Vec<HistoryEntry>>,
    unreadable: Mutex<usize>,
}

impl FakeHistoryLog {
    pub fn set_unreadable(&self, count: usize) {
        *self.unreadable.lock().unwrap() = count;
    }
}

impl HistoryLog for FakeHistoryLog {
    fn append(&self, entries: &[HistoryEntry]) -> io::Result<()> {
        self.entries.lock().unwrap().extend_from_slice(entries);
        Ok(())
    }

    fn read(&self) -> io::Result<HistoryRead> {
        Ok(HistoryRead {
            entries: self.entries.lock().unwrap().clone(),
            unreadable: *self.unreadable.lock().unwrap(),
        })
    }

    fn replace(&self, entries: &[HistoryEntry]) -> io::Result<()> {
        *self.entries.lock().unwrap() = entries.to_vec();
        *self.unreadable.lock().unwrap() = 0;
        Ok(())
    }
}

/// What each package manager would answer.
#[derive(Default)]
pub struct FakePackageInspector {
    installed: HashMap<&'static str, Vec<Package>>,
    failing: HashSet<&'static str>,
}

impl FakePackageInspector {
    pub fn has(&mut self, via: Via, packages: Vec<Package>) {
        self.installed.insert(via.as_str(), packages);
    }

    pub fn fails(&mut self, via: Via) {
        self.failing.insert(via.as_str());
    }
}

impl PackageInspector for FakePackageInspector {
    fn installed(&self, via: Via) -> io::Result<Option<Vec<Package>>> {
        if self.failing.contains(via.as_str()) {
            return Err(io::Error::other("simulated failure"));
        }
        Ok(self.installed.get(via.as_str()).cloned())
    }
}

/// Records what a package manager was asked to uninstall.
#[derive(Default)]
pub struct FakePackageRemover {
    removed: Mutex<Vec<String>>,
    failing: Mutex<HashSet<String>>,
}

impl FakePackageRemover {
    pub fn removed(&self) -> Vec<String> {
        self.removed.lock().unwrap().clone()
    }

    pub fn fail_on(&self, name: &str) {
        self.failing.lock().unwrap().insert(name.into());
    }
}

impl PackageRemover for FakePackageRemover {
    fn uninstall(&self, via: Via, name: &str, prefix: Option<&Path>) -> io::Result<()> {
        if self.failing.lock().unwrap().contains(name) {
            return Err(io::Error::other("simulated failure"));
        }
        let at = prefix.map(|p| format!(" in {}", p.display())).unwrap_or_default();
        self.removed.lock().unwrap().push(format!("{} {name}{at}", via.as_str()));
        Ok(())
    }
}

/// A machine about which nothing can be read.
pub struct FakeSystemInspector;

impl SystemInspector for FakeSystemInspector {
    fn disk(&self, _: &Path) -> Option<Disk> {
        None
    }
    fn memory(&self) -> Option<Memory> {
        None
    }
    fn load(&self) -> Option<Load> {
        None
    }
    fn processes(&self, _: usize) -> Vec<Process> {
        Vec::new()
    }
    fn uptime(&self) -> Option<std::time::Duration> {
        None
    }
    fn battery(&self) -> Option<Battery> {
        None
    }
}

#[derive(Default)]
pub struct FakeMaintenance {
    pending: HashMap<String, (u64, Vec<PathBuf>)>,
    broken: HashSet<String>,
    ran: Mutex<Vec<String>>,
}

impl FakeMaintenance {
    pub fn pending(&mut self, task: &str, bytes: u64) {
        self.pending.insert(task.into(), (bytes, Vec::new()));
    }
    pub fn pending_at(&mut self, task: &str, bytes: u64, locations: Vec<PathBuf>) {
        self.pending.insert(task.into(), (bytes, locations));
    }
    pub fn fails(&mut self, task: &str) {
        self.broken.insert(task.into());
    }
    /// The commands run, in order.
    pub fn ran(&self) -> Vec<String> {
        self.ran.lock().unwrap().clone()
    }
}

impl Maintenance for FakeMaintenance {
    fn preview(&self, task: &str) -> io::Result<Preview> {
        if self.broken.contains(task) {
            return Err(io::Error::other("it did not answer"));
        }
        Ok(match self.pending.get(task) {
            Some((bytes, locations)) => Preview::Pending { bytes: *bytes, locations: locations.clone() },
            None => Preview::Nothing,
        })
    }

    fn run(&self, command: &[&str]) -> io::Result<()> {
        self.ran.lock().unwrap().push(command.join(" "));
        Ok(())
    }
}

/// Records what would be put back.
#[derive(Default)]
pub struct FakeRestorer {
    restored: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl FakeRestorer {
    pub fn restored(&self) -> Vec<(PathBuf, PathBuf)> {
        self.restored.lock().unwrap().clone()
    }
}

impl crate::ports::Restorer for FakeRestorer {
    fn restore(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.restored.lock().unwrap().push((from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }
}
