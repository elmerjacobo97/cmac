use cmac_core::ports::Trasher;
use std::fs;
use std::io;
use std::path::Path;
use trash::macos::{DeleteMethod, TrashContextExtMacos};

/// The only code in cmac that removes anything from disk.
pub struct MacTrasher {
    ctx: trash::TrashContext,
}

impl MacTrasher {
    pub fn new() -> Self {
        let mut ctx = trash::TrashContext::default();
        // NSFileManager: fast and needs no Automation permission (the default, Finder via
        // AppleScript, prompts for permission, plays a sound and is slow per call).
        // Trade-off: Finder's "Put Back" may be unavailable; items can still be dragged out.
        ctx.set_delete_method(DeleteMethod::NsFileManager);
        Self { ctx }
    }
}

impl Default for MacTrasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Trasher for MacTrasher {
    fn trash(&self, path: &Path) -> io::Result<()> {
        // Fail early and clearly on a missing path instead of surfacing an opaque OS error.
        fs::symlink_metadata(path)?;
        self.ctx.delete(path).map_err(io::Error::other)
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
