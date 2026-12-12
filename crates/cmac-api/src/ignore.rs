//! `ignore`.

use cmac_core::app::{IgnoreEntry, IgnoreMatchKind};
use serde::Serialize;
use std::path::Path;

use super::*;

#[derive(Debug, Serialize)]
pub struct IgnoreEntryDto {
    pub line: usize,
    pub raw: String,
    pub path: String,
}

impl From<&IgnoreEntry> for IgnoreEntryDto {
    fn from(e: &IgnoreEntry) -> Self {
        Self {
            line: e.line,
            raw: e.raw.clone(),
            path: e.path.to_string_lossy().into_owned(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct IgnoreListOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub action: &'static str,
    pub file: String,
    pub entries: Vec<IgnoreEntryDto>,
}

impl IgnoreListOutput {
    pub fn new(file: &Path, entries: &[&IgnoreEntry]) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "ignore",
            action: "list",
            file: file.to_string_lossy().into_owned(),
            entries: entries.iter().map(|e| IgnoreEntryDto::from(*e)).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct IgnoreMutationOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub action: &'static str,
    pub file: String,
    pub path: String,
    pub entry: String,
    pub changed: bool,
    pub removed: usize,
}

impl IgnoreMutationOutput {
    pub fn add(file: &Path, path: &Path, entry: String, changed: bool) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "ignore",
            action: "add",
            file: file.to_string_lossy().into_owned(),
            path: path.to_string_lossy().into_owned(),
            entry,
            changed,
            removed: 0,
        }
    }

    pub fn remove(file: &Path, path: &Path, entry: String, removed: usize) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "ignore",
            action: "remove",
            file: file.to_string_lossy().into_owned(),
            path: path.to_string_lossy().into_owned(),
            entry,
            changed: removed > 0,
            removed,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct IgnoreCheckOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub action: &'static str,
    pub file: String,
    pub path: String,
    pub protected: bool,
    pub matched_entry: Option<IgnoreEntryDto>,
    pub match_kind: Option<&'static str>,
}

impl IgnoreCheckOutput {
    pub fn new(file: &Path, path: &Path, matched: Option<(&IgnoreEntry, IgnoreMatchKind)>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "ignore",
            action: "check",
            file: file.to_string_lossy().into_owned(),
            path: path.to_string_lossy().into_owned(),
            protected: matched.is_some(),
            matched_entry: matched.map(|(e, _)| IgnoreEntryDto::from(e)),
            match_kind: matched.map(|(_, k)| k.as_str()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmac_core::app::IgnoreList;

    #[test]
    fn serializes_ignore_dtos() {
        let home = Path::new("/Users/me");
        let list = IgnoreList::parse("~/secret\n", home).unwrap();
        let entries = list.entries();
        let out = IgnoreListOutput::new(Path::new("/Users/me/.config/cmac/ignore"), &entries);
        assert_eq!(out.schema_version, SCHEMA_VERSION);
        assert_eq!(out.command, "ignore");
        assert_eq!(out.entries.len(), 1);
        assert_eq!(out.entries[0].raw, "~/secret");

        let matched = list.matching_entry(Path::new("/Users/me/secret/key"));
        let check = IgnoreCheckOutput::new(
            Path::new("/Users/me/.config/cmac/ignore"),
            Path::new("/Users/me/secret/key"),
            matched,
        );
        assert!(check.protected);
        assert_eq!(check.match_kind, Some("inside_protected"));
    }
}
