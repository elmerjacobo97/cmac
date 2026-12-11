use cmac_core::domain::{FileId, Trashed};
use cmac_core::ports::Trasher;
use objc2::rc::Retained;
use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(crate) fn file_url(path: &Path) -> io::Result<Retained<NSURL>> {
    let text = path.to_str().ok_or_else(|| io::Error::other("the path is not valid UTF-8"))?;
    Ok(NSURL::fileURLWithPath(&NSString::from_str(text)))
}

/// `path` with the folders above it resolved, but never the item itself: trashing a
/// symlink moves the link, not its target.
fn resolve_parent(path: &Path) -> io::Result<PathBuf> {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => Ok(fs::canonicalize(parent)?.join(name)),
        _ => Err(io::Error::other("cannot move this path to the Trash")),
    }
}

/// The only code in cmac that removes anything from disk.
///
/// Uses `NSFileManager`: fast, needs no Automation permission and says where the item
/// landed. Trade-off: Finder's "Put Back" may be unavailable; `cmac undo` covers that.
#[derive(Default)]
pub struct MacTrasher;

impl MacTrasher {
    pub fn new() -> Self {
        MacTrasher
    }
}

impl Trasher for MacTrasher {
    fn trash(&self, path: &Path) -> io::Result<Option<Trashed>> {
        // Also fails early and clearly on a missing path. Read before the move: the
        // file keeps its inode, and the Trash may not be readable afterwards.
        let meta = fs::symlink_metadata(path)?;
        let url = file_url(&resolve_parent(path)?)?;
        let mut landed = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut landed))
            .map_err(|e| io::Error::other(e.localizedDescription().to_string()))?;
        let id = Some(FileId { dev: meta.dev(), ino: meta.ino() });
        Ok(landed.and_then(|u| u.path()).map(|p| Trashed { path: p.to_string().into(), id }))
    }

    fn remove_permanently(&self, path: &Path) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_dir() {
            // `remove_dir_all` does not follow symlinks found inside the tree.
            fs::remove_dir_all(path)
        } else {
            // Files and symlinks: removes the link itself, never its target.
            fs::remove_file(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn permanent_removal_does_not_follow_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let precious = dir.path().join("precious");
        fs::create_dir(&precious).unwrap();
        fs::write(precious.join("keep.txt"), "important").unwrap();

        let victim = dir.path().join("victim");
        fs::create_dir_all(victim.join("sub")).unwrap();
        fs::write(victim.join("sub/junk"), "junk").unwrap();
        symlink(&precious, victim.join("link-to-precious")).unwrap();

        MacTrasher::new().remove_permanently(&victim).unwrap();

        assert!(!victim.exists());
        assert!(precious.join("keep.txt").exists(), "symlink target must survive");
    }

    #[test]
    fn removing_a_symlink_removes_only_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("f"), "x").unwrap();
        let link = dir.path().join("link");
        symlink(&target, &link).unwrap();

        MacTrasher::new().remove_permanently(&link).unwrap();

        assert!(fs::symlink_metadata(&link).is_err());
        assert!(target.join("f").exists());
    }

    #[test]
    fn missing_path_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let t = MacTrasher::new();
        assert!(t.remove_permanently(&dir.path().join("nope")).is_err());
        assert!(t.trash(&dir.path().join("nope")).is_err());
    }
}
