use crate::trash::file_url;
use cmac_core::ports::Restorer;
use objc2_foundation::NSFileManager;
use std::fs;
use std::io;
use std::path::Path;

/// Moves items out of the Trash.
#[derive(Default)]
pub struct MacRestorer;

impl Restorer for MacRestorer {
    fn restore(&self, from: &Path, to: &Path) -> io::Result<()> {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        // Unlike `rename`, this refuses to replace what is already at `to`.
        NSFileManager::defaultManager()
            .moveItemAtURL_toURL_error(&*file_url(from)?, &*file_url(to)?)
            .map_err(|e| io::Error::other(e.localizedDescription().to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MacTrasher;
    use cmac_core::ports::Trasher;
    use std::os::unix::fs::symlink;

    // These really use the Trash; each test takes its items back out.
    #[test]
    fn what_was_trashed_comes_back_and_nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cmac-test-restore.txt");
        fs::write(&file, "mine").unwrap();
        let link = dir.path().join("cmac-test-restore-link");
        symlink(&file, &link).unwrap();

        let trasher = MacTrasher::new();
        let moved_link = trasher.trash(&link).unwrap().unwrap();
        assert!(file.exists(), "trashing a link must leave its target");
        let moved = trasher.trash(&file).unwrap().unwrap();
        assert!(!file.exists());

        fs::write(&file, "newer").unwrap();
        assert!(MacRestorer.restore(&moved.path, &file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "newer");
        fs::remove_file(&file).unwrap();

        fs::remove_file(&link).ok();
        MacRestorer.restore(&moved.path, &file).unwrap();
        MacRestorer.restore(&moved_link.path, &link).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    }
}
