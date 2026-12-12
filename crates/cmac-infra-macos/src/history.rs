use cmac_core::domain::{Disposal, FileId, HistoryEntry, Trashed};
use cmac_core::ports::{HistoryLog, HistoryRead};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// One JSON object per line. Appended on normal runs; atomically rewritten on prune/rotation.
pub struct FileHistory {
    path: PathBuf,
}

impl FileHistory {
    /// `~/Library/Application Support/cmac/history.jsonl`. Not under `~/Library/Logs`:
    /// `cmac clean` empties that folder.
    pub fn in_home(home: &Path) -> Self {
        FileHistory { path: home.join("Library/Application Support/cmac/history.jsonl") }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl HistoryLog for FileHistory {
    fn append(&self, entries: &[HistoryEntry]) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text: String = entries.iter().map(|e| format!("{}\n", encode(e))).collect();
        OpenOptions::new().create(true).append(true).open(&self.path)?.write_all(text.as_bytes())
    }

    fn read(&self) -> io::Result<HistoryRead> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(HistoryRead::default()),
            Err(e) => return Err(e),
        };
        let mut read = HistoryRead::default();
        for line in String::from_utf8_lossy(&bytes).lines().filter(|l| !l.trim().is_empty()) {
            match decode(line) {
                Some(e) => read.entries.push(e),
                None => read.unreadable += 1,
            }
        }
        Ok(read)
    }

    fn replace(&self, entries: &[HistoryEntry]) -> io::Result<()> {
        match fs::symlink_metadata(&self.path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() && fs::metadata(&self.path).is_err() {
                    return Err(io::Error::other("refusing to overwrite a broken symlink"));
                }
                if meta.is_dir() {
                    return Err(io::Error::other("history path is a directory"));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if entries.is_empty() {
                    return Ok(());
                }
            }
            Err(e) => return Err(e),
        }
        let parent = self.path.parent().ok_or_else(|| io::Error::other("history path has no parent"))?;
        fs::create_dir_all(parent)?;
        let text: String = entries.iter().map(|e| format!("{}\n", encode(e))).collect();
        let tmp = parent.join(format!(".history.jsonl.tmp.{}", std::process::id()));
        fs::write(&tmp, text.as_bytes())?;
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }
}

fn encode(e: &HistoryEntry) -> Value {
    json!({
        "at": e.at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        "command": e.command,
        "mode": match e.disposal { Disposal::Trash => "trash", Disposal::Permanent => "permanent" },
        "category": e.category,
        "path": e.path.to_string_lossy(),
        "bytes": e.size,
        "error": e.error,
        "trash_path": e.trashed.as_ref().map(|t| t.path.to_string_lossy()),
        "dev": e.trashed.as_ref().and_then(|t| t.id).map(|i| i.dev),
        "ino": e.trashed.as_ref().and_then(|t| t.id).map(|i| i.ino),
    })
}

fn decode(line: &str) -> Option<HistoryEntry> {
    let v: Value = serde_json::from_str(line).ok()?;
    let text = |k: &str| v.get(k)?.as_str().map(String::from);
    Some(HistoryEntry {
        at: UNIX_EPOCH + Duration::from_secs(v.get("at")?.as_u64()?),
        command: text("command")?,
        disposal: match v.get("mode")?.as_str()? {
            "trash" => Disposal::Trash,
            "permanent" => Disposal::Permanent,
            _ => return None,
        },
        category: text("category")?,
        path: PathBuf::from(text("path")?),
        size: v.get("bytes")?.as_u64()?,
        error: text("error"),
        trashed: text("trash_path").map(|path| {
            let number = |k: &str| v.get(k).and_then(Value::as_u64);
            let id = number("dev").zip(number("ino")).map(|(dev, ino)| FileId { dev, ino });
            Trashed { path: path.into(), id }
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, error: Option<&str>) -> HistoryEntry {
        HistoryEntry {
            at: UNIX_EPOCH + Duration::from_secs(1_000),
            command: "clean".into(),
            disposal: Disposal::Trash,
            category: "user-caches".into(),
            path: path.into(),
            size: 42,
            error: error.map(String::from),
            trashed: None,
        }
    }

    #[test]
    fn keeps_where_an_item_went_and_reads_old_records() {
        let home = tempfile::tempdir().unwrap();
        let log = FileHistory::in_home(home.path());
        let mut moved = entry("/a", None);
        moved.trashed = Some(Trashed { path: "/t/.Trash/a".into(), id: Some(FileId { dev: 1, ino: 2 }) });
        log.append(std::slice::from_ref(&moved)).unwrap();
        let old = r#"{"at":1000,"command":"clean","mode":"trash","category":"user-caches","path":"/b","bytes":42,"error":null}"#;
        writeln!(OpenOptions::new().append(true).open(log.path()).unwrap(), "{old}").unwrap();
        assert_eq!(log.read().unwrap().entries, vec![moved, entry("/b", None)]);
    }

    #[test]
    fn appends_and_reads_back_and_counts_bad_lines() {
        let home = tempfile::tempdir().unwrap();
        let log = FileHistory::in_home(home.path());
        assert!(log.read().unwrap().entries.is_empty());
        log.append(&[entry("/a \"quoted\"\nname", None)]).unwrap();
        OpenOptions::new().append(true).open(log.path()).unwrap().write_all(b"not json\n").unwrap();
        log.append(&[entry("/b", Some("denied"))]).unwrap();
        let read = log.read().unwrap();
        assert_eq!(read.entries, vec![entry("/a \"quoted\"\nname", None), entry("/b", Some("denied"))]);
        assert_eq!(read.unreadable, 1);
    }

    #[test]
    fn replace_rewrites_atomically_and_rejects_broken_symlink() {
        let home = tempfile::tempdir().unwrap();
        let log = FileHistory::in_home(home.path());

        // Empty replace on non-existent file does not create it.
        log.replace(&[]).unwrap();
        assert!(!log.path().exists());

        log.append(&[entry("/a", None), entry("/b", None)]).unwrap();
        OpenOptions::new().append(true).open(log.path()).unwrap().write_all(b"corrupt\n").unwrap();
        assert_eq!(log.read().unwrap().unreadable, 1);

        log.replace(&[entry("/b", None)]).unwrap();
        let read = log.read().unwrap();
        assert_eq!(read.entries, vec![entry("/b", None)]);
        assert_eq!(read.unreadable, 0);

        // Broken symlink is rejected.
        fs::remove_file(log.path()).unwrap();
        std::os::unix::fs::symlink(home.path().join("missing"), log.path()).unwrap();
        assert!(log.replace(&[entry("/c", None)]).is_err());
    }
}
