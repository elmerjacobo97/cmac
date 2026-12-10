use cmac_core::domain::{Disposal, HistoryEntry};
use cmac_core::ports::{HistoryLog, HistoryRead};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// One JSON object per line, appended; never rewritten.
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
        }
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
}
