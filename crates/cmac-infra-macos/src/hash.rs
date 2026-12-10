use cmac_core::ports::ContentHasher;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// BLAKE3 over file contents. Opens files read-only and refuses anything that is not
/// a regular file (a FIFO would block forever).
pub struct Blake3Hasher;

fn open_regular(path: &Path) -> io::Result<(File, u64)> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok((File::open(path)?, meta.len()))
}

impl ContentHasher for Blake3Hasher {
    fn hash_ends(&self, path: &Path, chunk: u64) -> io::Result<[u8; 32]> {
        let (mut f, len) = open_regular(path)?;
        let mut h = blake3::Hasher::new();
        if len <= chunk * 2 {
            h.update_reader(&mut f)?;
        } else {
            h.update_reader((&mut f).take(chunk))?;
            f.seek(SeekFrom::End(-(chunk as i64)))?;
            h.update_reader((&mut f).take(chunk))?;
        }
        Ok(*h.finalize().as_bytes())
    }

    fn hash_full(&self, path: &Path) -> io::Result<[u8; 32]> {
        let (f, _) = open_regular(path)?;
        let mut h = blake3::Hasher::new();
        h.update_reader(io::BufReader::with_capacity(1 << 20, f))?;
        Ok(*h.finalize().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn equal_content_equal_hash() {
        let dir = tempfile::tempdir().unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let (a, b, c) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"));
        fs::write(&a, &big).unwrap();
        fs::write(&b, &big).unwrap();
        let mut changed = big.clone();
        changed[150_000] ^= 1; // differs only in the middle
        fs::write(&c, &changed).unwrap();
        let h = Blake3Hasher;
        assert_eq!(h.hash_full(&a).unwrap(), h.hash_full(&b).unwrap());
        assert_ne!(h.hash_full(&a).unwrap(), h.hash_full(&c).unwrap());
        // The ends pass cannot see a change in the middle; the full pass does.
        assert_eq!(h.hash_ends(&a, 64 * 1024).unwrap(), h.hash_ends(&c, 64 * 1024).unwrap());
        // Small files are hashed whole.
        fs::write(&a, b"tiny").unwrap();
        fs::write(&b, b"tinY").unwrap();
        assert_ne!(h.hash_ends(&a, 64 * 1024).unwrap(), h.hash_ends(&b, 64 * 1024).unwrap());
    }

    #[test]
    fn refuses_non_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Blake3Hasher.hash_full(dir.path()).is_err());
        let link = dir.path().join("l");
        std::os::unix::fs::symlink("/etc/hosts", &link).unwrap();
        assert!(Blake3Hasher.hash_full(&link).is_err());
    }
}
