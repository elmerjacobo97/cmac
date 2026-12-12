//! APFS copy-on-write replacement for duplicate files.

use crate::Blake3Hasher;
use cmac_core::domain::FileId;
use cmac_core::ports::{ContentHasher, FileCloner};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::volumes::volumes_of;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct MacFileCloner {
    apfs: Mutex<HashMap<u64, bool>>,
}

impl FileCloner for MacFileCloner {
    fn clone_over(
        &self,
        source: &Path,
        destination: &Path,
        expected_hash: [u8; 32],
    ) -> io::Result<()> {
        let source_id = regular_file_id(source)?;
        let destination_id = regular_file_id(destination)?;
        if source_id == destination_id {
            return Err(io::Error::other(
                "source and destination are already the same file",
            ));
        }
        if source_id.dev != destination_id.dev {
            return Err(io::Error::other(
                "APFS clones require both files on the same volume",
            ));
        }
        let cached = self.apfs.lock().unwrap().get(&source_id.dev).copied();
        let is_apfs = match cached {
            Some(is_apfs) => is_apfs,
            None => {
                let is_apfs = require_apfs(source)?;
                self.apfs.lock().unwrap().insert(source_id.dev, is_apfs);
                is_apfs
            }
        };
        if !is_apfs {
            return Err(io::Error::other(
                "APFS clone mode only runs on APFS volumes",
            ));
        }

        let parent = destination
            .parent()
            .ok_or_else(|| io::Error::other("destination has no parent folder"))?;
        let staging = TempDir::create(parent)?;
        let clone = staging.0.join("clone");
        let out = Command::new("/bin/cp")
            .args(["-c", "-p", "--"])
            .arg(source)
            .arg(&clone)
            .output()?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            let why = why
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("no message");
            return Err(io::Error::other(format!("`cp -c` failed: {why}")));
        }
        if Blake3Hasher.hash_full(&clone)? != expected_hash {
            return Err(io::Error::other(
                "the APFS clone did not match the kept file",
            ));
        }
        if Blake3Hasher.hash_full(source)? != expected_hash
            || Blake3Hasher.hash_full(destination)? != expected_hash
        {
            return Err(io::Error::other(
                "a file's contents changed while the APFS clone was being made",
            ));
        }
        if regular_file_id(source)? != source_id || regular_file_id(destination)? != destination_id
        {
            return Err(io::Error::other(
                "a file changed while the APFS clone was being made",
            ));
        }
        fs::rename(clone, destination)
    }
}

fn regular_file_id(path: &Path) -> io::Result<FileId> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::other("APFS clones only replace regular files"));
    }
    Ok(FileId {
        dev: meta.dev(),
        ino: meta.ino(),
    })
}

fn require_apfs(path: &Path) -> io::Result<bool> {
    let volume = volumes_of(&[path])
        .into_iter()
        .next()
        .ok_or_else(|| io::Error::other("could not identify the volume for an APFS clone"))?;
    let out = Command::new("/usr/sbin/diskutil")
        .args(["info", "-plist"])
        .arg(volume.mount)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            "could not identify the file system for an APFS clone",
        ));
    }
    let info = plist::Value::from_reader(std::io::Cursor::new(out.stdout))
        .map_err(|e| io::Error::other(format!("could not read diskutil output: {e}")))?;
    Ok(info
        .as_dictionary()
        .and_then(|d| d.get("FilesystemType"))
        .and_then(plist::Value::as_string)
        == Some("apfs"))
}

struct TempDir(PathBuf);

impl TempDir {
    fn create(parent: &Path) -> io::Result<Self> {
        for _ in 0..100 {
            let name = format!(
                ".cmac-clone-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            );
            let path = parent.join(name);
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other(
            "could not create a staging folder for the APFS clone",
        ))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmac_core::ports::ContentHasher;

    #[test]
    fn replaces_a_duplicate_with_an_independent_copy_on_write_clone() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("keeper");
        let duplicate = dir.path().join("duplicate");
        fs::write(&source, b"same contents").unwrap();
        fs::write(&duplicate, b"same contents").unwrap();
        let expected = Blake3Hasher.hash_full(&source).unwrap();

        MacFileCloner::default()
            .clone_over(&source, &duplicate, expected)
            .unwrap();
        assert_eq!(fs::read(&source).unwrap(), fs::read(&duplicate).unwrap());
        assert_ne!(regular_file_id(&source).unwrap(), regular_file_id(&duplicate).unwrap());

        fs::write(&duplicate, b"changed duplicate").unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"same contents");
    }

    #[test]
    fn refuses_symlinks_same_file_and_hash_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("keeper");
        let target = dir.path().join("target");
        let link = dir.path().join("link");
        let hardlink = dir.path().join("hardlink");
        let duplicate = dir.path().join("duplicate");

        fs::write(&source, b"same contents").unwrap();
        fs::write(&target, b"keep target").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        fs::hard_link(&source, &hardlink).unwrap();
        fs::write(&duplicate, b"different contents").unwrap();

        let expected = Blake3Hasher.hash_full(&source).unwrap();
        let cloner = MacFileCloner::default();

        assert!(cloner.clone_over(&source, &link, expected).is_err());
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"keep target");

        assert!(cloner.clone_over(&source, &source, expected).is_err());
        assert!(cloner.clone_over(&source, &hardlink, expected).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"same contents");

        assert!(cloner.clone_over(&source, &duplicate, [0u8; 32]).is_err());
        assert!(cloner.clone_over(&source, &duplicate, expected).is_err());
        assert_eq!(fs::read(&duplicate).unwrap(), b"different contents");
    }
}
