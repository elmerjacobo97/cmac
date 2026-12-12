use crate::domain::{LargeFile, Node, NodeKind, ScanIssue, ScanReport};
use crate::ports::{FileId, FileSystem, FsEntry, ProgressSink};
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Tree levels to return (sizes are always fully accumulated).
    pub depth: usize,
    /// Number of largest files to report.
    pub top_files: usize,
    /// Do not descend into directories on a different device than the root (like `du -x`).
    pub same_device: bool,
    /// Directories to leave out entirely (e.g. firmlink duplicates on macOS).
    pub skip_paths: Vec<PathBuf>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self { depth: 2, top_files: 10, same_device: false, skip_paths: Vec::new() }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("cannot read {path}: {source}")]
    Root {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

struct Ctx<'a> {
    fs: &'a dyn FileSystem,
    progress: &'a dyn ProgressSink,
    top_files: usize,
    same_device: bool,
    skip_paths: &'a [PathBuf],
    old_cutoff: Option<SystemTime>,
    root_dev: Option<u64>,
    seen_links: Mutex<HashSet<FileId>>,
    issues: Mutex<Vec<ScanIssue>>,
    largest: Mutex<Vec<LargeFile>>,
    files: AtomicU64,
    dirs: AtomicU64,
    old_bytes: AtomicU64,
}

impl Ctx<'_> {
    /// An extra hardlink to the same inode counts as 0 bytes.
    fn charge(&self, e: &FsEntry) -> u64 {
        if e.nlink > 1
            && let Some(id) = e.id
            && !self.seen_links.lock().unwrap().insert(id)
        {
            return 0;
        }
        e.disk_size
    }

    fn charge_old(&self, e: &FsEntry, charged_size: u64) {
        if let Some(cutoff) = self.old_cutoff
            && e.modified.is_some_and(|m| m < cutoff)
        {
            self.old_bytes.fetch_add(charged_size, Ordering::Relaxed);
        }
    }

    fn merge_largest(&self, mut local: Vec<LargeFile>) {
        let n = self.top_files;
        if n == 0 || local.is_empty() {
            return;
        }
        let mut global = self.largest.lock().unwrap();
        global.append(&mut local);
        global.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        global.truncate(n);
    }
}

pub fn scan(
    fs: &dyn FileSystem,
    root: &Path,
    opts: &ScanOptions,
    progress: &dyn ProgressSink,
) -> Result<ScanReport, ScanError> {
    scan_with_cutoff(fs, root, opts, None, progress).map(|(report, _)| report)
}

/// Like [`scan`], also summing regular-file bytes modified strictly before `old_cutoff`.
pub(crate) fn scan_with_cutoff(
    fs: &dyn FileSystem,
    root: &Path,
    opts: &ScanOptions,
    old_cutoff: Option<SystemTime>,
    progress: &dyn ProgressSink,
) -> Result<(ScanReport, u64), ScanError> {
    let root_entry = fs.stat(root).map_err(|source| ScanError::Root {
        path: root.display().to_string(),
        source,
    })?;

    let ctx = Ctx {
        fs,
        progress,
        top_files: opts.top_files,
        same_device: opts.same_device,
        skip_paths: &opts.skip_paths,
        old_cutoff,
        root_dev: root_entry.id.map(|i| i.dev),
        seen_links: Mutex::default(),
        issues: Mutex::default(),
        largest: Mutex::default(),
        files: AtomicU64::new(0),
        dirs: AtomicU64::new(0),
        old_bytes: AtomicU64::new(0),
    };

    let node = if root_entry.kind == NodeKind::Dir {
        scan_dir(&ctx, &root_entry, opts.depth)
    } else {
        ctx.files.fetch_add(1, Ordering::Relaxed);
        let size = ctx.charge(&root_entry);
        if root_entry.kind == NodeKind::File {
            ctx.charge_old(&root_entry, size);
            ctx.merge_largest(vec![LargeFile { path: root_entry.path.clone(), size }]);
        }
        Node {
            path: root_entry.path.clone(),
            kind: root_entry.kind,
            size,
            modified: root_entry.modified,
            children: vec![],
        }
    };

    let mut issues = ctx.issues.into_inner().unwrap();
    issues.sort_by(|a, b| a.path.cmp(&b.path));
    let report = ScanReport {
        total_size: node.size,
        root: node,
        files: ctx.files.into_inner(),
        dirs: ctx.dirs.into_inner(),
        largest_files: ctx.largest.into_inner().unwrap(),
        issues,
    };
    Ok((report, ctx.old_bytes.into_inner()))
}

fn scan_dir(ctx: &Ctx<'_>, dir: &FsEntry, depth_left: usize) -> Node {
    let dirs_so_far = ctx.dirs.fetch_add(1, Ordering::Relaxed) + 1;
    ctx.progress.on_dir_scanned(dirs_so_far, &dir.path);

    let mut node = Node {
        path: dir.path.clone(),
        kind: NodeKind::Dir,
        size: ctx.charge(dir),
        modified: dir.modified,
        children: vec![],
    };

    let listing = match ctx.fs.read_dir(&dir.path) {
        Ok(l) => l,
        Err(e) => {
            ctx.issues.lock().unwrap().push(ScanIssue::from_io(dir.path.clone(), &e));
            return node;
        }
    };
    ctx.issues.lock().unwrap().extend(listing.issues);

    let keep_children = depth_left > 0;
    let mut subdirs = Vec::new();
    let mut local_largest = Vec::new();

    for e in listing.entries {
        if e.kind == NodeKind::Dir {
            if ctx.skip_paths.contains(&e.path) {
                continue;
            }
            if ctx.same_device && e.id.map(|i| i.dev) != ctx.root_dev {
                continue;
            }
            subdirs.push(e);
            continue;
        }
        ctx.files.fetch_add(1, Ordering::Relaxed);
        let size = ctx.charge(&e);
        node.size += size;
        if e.kind == NodeKind::File {
            ctx.charge_old(&e, size);
            local_largest.push(LargeFile { path: e.path.clone(), size });
        }
        if let Some(m) = e.modified {
            node.modified = Some(node.modified.map_or(m, |cur| cur.max(m)));
        }
        if keep_children {
            node.children.push(Node { path: e.path, kind: e.kind, size, modified: e.modified, children: vec![] });
        }
    }

    // Only this directory's N largest files can make the global top.
    local_largest.sort_by_key(|a| std::cmp::Reverse(a.size));
    local_largest.truncate(ctx.top_files);
    ctx.merge_largest(local_largest);

    let sub_nodes: Vec<Node> = subdirs
        .par_iter()
        .map(|d| scan_dir(ctx, d, depth_left.saturating_sub(1)))
        .collect();
    for s in sub_nodes {
        node.size += s.size;
        if let Some(m) = s.modified {
            node.modified = Some(node.modified.map_or(m, |cur| cur.max(m)));
        }
        if keep_children {
            node.children.push(s);
        }
    }

    node.children
        .sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::NoProgress;
    use crate::testing::FakeFileSystem;

    fn sample() -> FakeFileSystem {
        let mut fs = FakeFileSystem::new();
        fs.dir("/r", 0);
        fs.file("/r/a.bin", 4_000);
        fs.dir("/r/sub", 0);
        fs.file("/r/sub/b.bin", 9_000);
        fs.dir("/r/sub/deep", 0);
        fs.file("/r/sub/deep/c.bin", 1_000);
        fs
    }

    #[test]
    fn aggregates_sizes_beyond_depth() {
        let fs = sample();
        let opts = ScanOptions { depth: 1, top_files: 10, ..Default::default() };
        let r = scan(&fs, Path::new("/r"), &opts, &NoProgress).unwrap();
        assert_eq!(r.total_size, 14_000);
        assert_eq!(r.files, 3);
        assert_eq!(r.dirs, 3);
        // depth=1: direct children only, no grandchildren, but with accumulated size.
        let sub = &r.root.children[0];
        assert_eq!(sub.path, Path::new("/r/sub"));
        assert_eq!(sub.size, 10_000);
        assert!(sub.children.is_empty());
    }

    #[test]
    fn top_files_sorted_and_truncated() {
        let fs = sample();
        let opts = ScanOptions { depth: 0, top_files: 2, ..Default::default() };
        let r = scan(&fs, Path::new("/r"), &opts, &NoProgress).unwrap();
        let sizes: Vec<u64> = r.largest_files.iter().map(|f| f.size).collect();
        assert_eq!(sizes, vec![9_000, 4_000]);
    }

    #[test]
    fn hardlinks_counted_once() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/r", 0);
        fs.hardlink("/r/x", "/r/y", 5_000, 1, 42);
        let r = scan(&fs, Path::new("/r"), &ScanOptions::default(), &NoProgress).unwrap();
        assert_eq!(r.total_size, 5_000);
    }

    #[test]
    fn unreadable_dir_is_reported_not_fatal() {
        let mut fs = sample();
        fs.deny("/r/sub");
        let r = scan(&fs, Path::new("/r"), &ScanOptions::default(), &NoProgress).unwrap();
        assert_eq!(r.total_size, 4_000);
        assert_eq!(r.issues.len(), 1);
        assert_eq!(r.issues[0].path, Path::new("/r/sub"));
    }

    #[test]
    fn same_device_skips_other_mounts() {
        let mut fs = FakeFileSystem::new();
        fs.dir_on_device("/r", 1);
        fs.file("/r/a", 1_000);
        fs.dir_on_device("/r/mnt", 2);
        fs.file("/r/mnt/big", 50_000);
        let opts = ScanOptions { same_device: true, ..Default::default() };
        let r = scan(&fs, Path::new("/r"), &opts, &NoProgress).unwrap();
        assert_eq!(r.total_size, 1_000);
        let r = scan(&fs, Path::new("/r"), &ScanOptions::default(), &NoProgress).unwrap();
        assert_eq!(r.total_size, 51_000);
    }

    #[test]
    fn skip_paths_are_left_out() {
        let mut fs = sample();
        fs.dir("/r/dup", 0);
        fs.file("/r/dup/x", 70_000);
        let opts = ScanOptions { skip_paths: vec!["/r/dup".into()], ..Default::default() };
        let r = scan(&fs, Path::new("/r"), &opts, &NoProgress).unwrap();
        assert_eq!(r.total_size, 14_000);
    }

    #[test]
    fn missing_root_is_an_error() {
        let fs = FakeFileSystem::new();
        assert!(scan(&fs, Path::new("/nope"), &ScanOptions::default(), &NoProgress).is_err());
    }

    #[test]
    fn scan_with_cutoff_sums_old_files_respecting_skip_paths() {
        use std::time::{Duration, UNIX_EPOCH};
        let day = |n: u64| UNIX_EPOCH + Duration::from_secs(n * 86_400);
        let mut fs = FakeFileSystem::new();
        fs.dir("/r", 0);
        fs.file_modified("/r/old.bin", 3_000, day(10));
        fs.file_modified("/r/exact.bin", 4_000, day(50));
        fs.file_modified("/r/new.bin", 5_000, day(80));
        fs.dir("/r/sub", 0);
        fs.file_modified("/r/sub/older.bin", 7_000, day(20));
        fs.dir("/r/skip", 0);
        fs.file_modified("/r/skip/ignored.bin", 9_000, day(5));

        let opts = ScanOptions { depth: 0, top_files: 0, skip_paths: vec!["/r/skip".into()], ..Default::default() };
        let (r, old) = scan_with_cutoff(&fs, Path::new("/r"), &opts, Some(day(50)), &NoProgress).unwrap();
        assert_eq!(r.total_size, 19_000);
        assert_eq!(old, 10_000);
    }

    #[test]
    fn node_modified_propagates_newest_child_mtime_to_parent() {
        use std::time::{Duration, UNIX_EPOCH};
        let day = |n: u64| UNIX_EPOCH + Duration::from_secs(n * 86_400);
        let mut fs = FakeFileSystem::new();
        fs.dir("/r", 0);
        fs.dir("/r/sub", 0);
        fs.file_modified("/r/sub/old.bin", 100, day(10));
        fs.file_modified("/r/sub/new.bin", 100, day(40));

        let r = scan(&fs, Path::new("/r"), &ScanOptions::default(), &NoProgress).unwrap();
        assert_eq!(r.root.modified, Some(day(40)));
        assert_eq!(r.root.children[0].modified, Some(day(40)));
    }
}
