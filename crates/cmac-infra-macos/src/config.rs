use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `~/.config/cmac/ignore`.
pub fn ignore_path(home: &Path) -> PathBuf {
    home.join(".config/cmac/ignore")
}

/// `~/.config/cmac/config.toml`.
pub fn config_path(home: &Path) -> PathBuf {
    home.join(".config/cmac/config.toml")
}

/// The ignore file's text, or `None` when there is no file. Anything else that stops it
/// from being read (permissions, a dangling symlink) is an error.
pub fn read_ignore_file(home: &Path) -> io::Result<Option<String>> {
    read_optional_file(&ignore_path(home))
}

/// The `config.toml` file's text, or `None` when absent. Broken symlinks and read errors fail closed.
pub fn read_config_file(home: &Path) -> io::Result<Option<String>> {
    read_optional_file(&config_path(home))
}

/// Writes `~/.config/cmac/ignore` atomically, creating `~/.config/cmac` if needed.
/// Refuses to overwrite a broken symlink or directory.
pub fn write_ignore_file(home: &Path, text: &str) -> io::Result<()> {
    let path = ignore_path(home);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() && fs::metadata(&path).is_err() {
                return Err(io::Error::other("refusing to overwrite a broken symlink"));
            }
            if meta.is_dir() {
                return Err(io::Error::other("ignore path is a directory"));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let parent = path.parent().ok_or_else(|| io::Error::other("ignore path has no parent"))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".ignore.tmp.{}", std::process::id()));
    fs::write(&tmp, text)?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn read_optional_file(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(path).is_err() => Ok(None),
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
        assert_eq!(read_config_file(home.path()).unwrap(), None);

        let path = ignore_path(home.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(home.path().join("gone"), &path).unwrap();
        assert!(read_ignore_file(home.path()).is_err());
        fs::remove_file(&path).unwrap();
        fs::write(&path, "~/x\n").unwrap();
        assert_eq!(read_ignore_file(home.path()).unwrap().as_deref(), Some("~/x\n"));

        let cfg = config_path(home.path());
        std::os::unix::fs::symlink(home.path().join("gone-cfg"), &cfg).unwrap();
        assert!(read_config_file(home.path()).is_err());
        fs::remove_file(&cfg).unwrap();
        fs::write(&cfg, "older_than_days = 14\n").unwrap();
        assert_eq!(read_config_file(home.path()).unwrap().as_deref(), Some("older_than_days = 14\n"));

        let empty_home = tempfile::tempdir().unwrap();
        write_ignore_file(empty_home.path(), "~/keep\n").unwrap();
        assert_eq!(read_ignore_file(empty_home.path()).unwrap().as_deref(), Some("~/keep\n"));

        let bad_link = ignore_path(empty_home.path());
        fs::remove_file(&bad_link).unwrap();
        std::os::unix::fs::symlink(empty_home.path().join("missing"), &bad_link).unwrap();
        assert!(write_ignore_file(empty_home.path(), "~/x\n").is_err());
    }
}
