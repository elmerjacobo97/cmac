use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `~/.config/cmac/ignore`.
pub fn ignore_path(home: &Path) -> PathBuf {
    home.join(".config/cmac/ignore")
}

/// The ignore file's text, or `None` when there is no file. Anything else that stops it
/// from being read (permissions, a dangling symlink) is an error.
pub fn read_ignore_file(home: &Path) -> io::Result<Option<String>> {
    let path = ignore_path(home);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(&path).is_err() => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_is_none_but_a_broken_link_is_an_error() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(read_ignore_file(home.path()).unwrap(), None);
        let path = ignore_path(home.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(home.path().join("gone"), &path).unwrap();
        assert!(read_ignore_file(home.path()).is_err());
        fs::remove_file(&path).unwrap();
        fs::write(&path, "~/x\n").unwrap();
        assert_eq!(read_ignore_file(home.path()).unwrap().as_deref(), Some("~/x\n"));
    }
}
