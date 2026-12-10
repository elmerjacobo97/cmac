//! In-memory file system for use-case tests (no real disk access).

use crate::domain::NodeKind;
use crate::ports::{AppInspector, BundleInfo, DirListing, FileId, FileSystem, FsEntry, Trasher};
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
            id: None,
            nlink: 1,
            modified: None,
        });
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
    fn trash(&self, path: &Path) -> io::Result<()> {
        self.check(path)?;
        self.trashed.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }

    fn remove_permanently(&self, path: &Path) -> io::Result<()> {
        self.check(path)?;
        self.removed.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
}

/// Bundles, running processes and last-used dates, all in memory.
#[derive(Default)]
pub struct FakeAppInspector {
    bundles: HashMap<PathBuf, BundleInfo>,
    running: Mutex<Vec<PathBuf>>,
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

    pub fn used(&mut self, path: &str, when: SystemTime) {
        self.last_used.insert(path.into(), when);
    }
}

impl AppInspector for FakeAppInspector {
    fn read_bundle(&self, app: &Path) -> io::Result<BundleInfo> {
        self.bundles.get(app).cloned().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn running_executables(&self) -> io::Result<Vec<PathBuf>> {
        Ok(self.running.lock().unwrap().clone())
    }

    fn last_used(&self, apps: &[PathBuf]) -> Vec<Option<SystemTime>> {
        apps.iter().map(|a| self.last_used.get(a).copied()).collect()
    }
}
