use cmac_core::domain::{NodeKind, ScanIssue};
use cmac_core::ports::{DirListing, FileId, FileSystem, FsEntry};
use std::fs::{self, FileType, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Read-only access via `std::fs`. Uses `symlink_metadata`: never follows symlinks.
#[derive(Debug, Default, Clone, Copy)]
pub struct StdFileSystem;

fn kind_of(t: FileType) -> NodeKind {
    if t.is_symlink() {
        NodeKind::Symlink
    } else if t.is_dir() {
        NodeKind::Dir
    } else if t.is_file() {
        NodeKind::File
    } else {
        NodeKind::Other
    }
}

fn entry(path: &Path, m: &Metadata) -> FsEntry {
    FsEntry {
        path: path.to_path_buf(),
        kind: kind_of(m.file_type()),
        // st_blocks is always in 512-byte units, regardless of the FS block size.
        disk_size: m.blocks() * 512,
        len: m.len(),
        id: Some(FileId { dev: m.dev(), ino: m.ino() }),
        nlink: m.nlink(),
        modified: m.modified().ok(),
    }
}

impl FileSystem for StdFileSystem {
    fn read_link(&self, path: &Path) -> io::Result<std::path::PathBuf> {
        fs::read_link(path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<std::path::PathBuf> {
        fs::canonicalize(path)
    }

    fn stat(&self, path: &Path) -> io::Result<FsEntry> {
        Ok(entry(path, &fs::symlink_metadata(path)?))
    }

    fn read_dir(&self, path: &Path) -> io::Result<DirListing> {
        let mut listing = DirListing::default();
        for item in fs::read_dir(path)? {
            let item = match item {
                Ok(i) => i,
                Err(e) => {
                    listing.issues.push(ScanIssue::from_io(path.to_path_buf(), &e));
                    continue;
                }
            };
            let p = item.path();
            match fs::symlink_metadata(&p) {
                Ok(m) => listing.entries.push(entry(&p, &m)),
                Err(e) => listing.issues.push(ScanIssue::from_io(p, &e)),
            }
        }
        Ok(listing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmac_core::app::{ScanOptions, scan};
    use cmac_core::ports::NoProgress;
    use std::io::Write;

    #[test]
    fn scans_real_tree_with_symlink_and_hardlink() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("sub")).unwrap();
        let mut f = fs::File::create(root.join("sub/data.bin")).unwrap();
        f.write_all(&vec![7u8; 1 << 20]).unwrap(); // 1 MiB
        f.sync_all().unwrap();
        fs::hard_link(root.join("sub/data.bin"), root.join("link.bin")).unwrap();
        std::os::unix::fs::symlink(root.join("sub"), root.join("sym")).unwrap();

        let r = scan(&StdFileSystem, root, &ScanOptions::default(), &NoProgress).unwrap();

        // The 1 MiB counts once (hardlink) and the symlink is not followed.
        assert!(r.total_size >= 1 << 20, "total {}", r.total_size);
        assert!(r.total_size < 2 << 20, "hardlink/symlink counted twice: {}", r.total_size);
        assert!(r.issues.is_empty());
    }

    #[test]
    fn reports_unreadable_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        let r = scan(&StdFileSystem, dir.path(), &ScanOptions::default(), &NoProgress).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(r.issues.len(), 1);
    }
}
