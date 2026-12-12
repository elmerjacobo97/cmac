use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Dir,
    File,
    Symlink,
    Other,
}

/// Disk usage tree node. `size` is the real size on disk (blocks),
/// accumulated for directories even when `children` is trimmed by depth.
#[derive(Debug, Clone)]
pub struct Node {
    pub path: PathBuf,
    pub kind: NodeKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargeFile {
    pub path: PathBuf,
    pub size: u64,
}

/// Non-fatal problem during a scan (permissions, races with deletions, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanIssue {
    pub path: PathBuf,
    pub message: String,
    /// True when the OS denied access (EACCES/EPERM), e.g. missing Full Disk Access.
    pub permission_denied: bool,
}

impl ScanIssue {
    pub fn from_io(path: PathBuf, err: &std::io::Error) -> Self {
        Self {
            path,
            message: err.to_string(),
            permission_denied: err.kind() == std::io::ErrorKind::PermissionDenied,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScanReport {
    pub root: Node,
    pub total_size: u64,
    pub files: u64,
    pub dirs: u64,
    pub largest_files: Vec<LargeFile>,
    pub issues: Vec<ScanIssue>,
}
