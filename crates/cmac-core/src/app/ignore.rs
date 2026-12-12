//! The user's own "never remove this" list.
//!
//! One path per line, absolute or starting with `~/`; blank lines and `#` comments are
//! allowed. It fails closed: a line cmac does not understand is an error, never skipped.
//! A listed path protects itself, everything inside it, and any folder that contains it.

use crate::domain::{CleanPlan, Skipped, Trashed, UninstallPlan};
use crate::ports::{FileCloner, Trasher};
use std::io;
use std::path::{Component, Path, PathBuf};

pub const IGNORED_REASON: &str = "protected by your ignore list";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("line {line}: {why}: {text}")]
pub struct IgnoreError {
    pub line: usize,
    pub text: String,
    pub why: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreEntry {
    pub line: usize,
    pub raw: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoreMatchKind {
    Exact,
    InsideProtected,
    ContainsProtected,
}

impl IgnoreMatchKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            IgnoreMatchKind::Exact => "exact",
            IgnoreMatchKind::InsideProtected => "inside_protected",
            IgnoreMatchKind::ContainsProtected => "contains_protected",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct IgnoreList {
    /// Entries and lowercased components: macOS volumes are usually case-insensitive.
    entries: Vec<(IgnoreEntry, Vec<String>)>,
}

fn parts(path: &Path) -> Vec<String> {
    path.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
}

pub fn parse_ignore_path(raw: &str, home: &Path) -> Result<PathBuf, IgnoreError> {
    parse_line(1, raw, home)
}

fn parse_line(line_no: usize, raw: &str, home: &Path) -> Result<PathBuf, IgnoreError> {
    let line = raw.trim();
    let err = |why| IgnoreError { line: line_no, text: line.to_string(), why };
    if line.is_empty() {
        return Err(err("empty path"));
    }
    if line.contains(['\n', '\r']) {
        return Err(err("newline characters are not allowed"));
    }
    if line.contains(['*', '?']) {
        return Err(err("wildcards are not supported, list the folder instead"));
    }
    let path = match line.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) => match rest.strip_prefix('/') {
            Some(rel) => home.join(rel),
            None => return Err(err("only ~ and ~/ are understood")),
        },
        None => PathBuf::from(line),
    };
    if !path.is_absolute() {
        return Err(err("not an absolute path (start it with / or ~/)"));
    }
    if path.components().any(|c| c == Component::ParentDir) {
        return Err(err("`..` is not allowed"));
    }
    Ok(path)
}

pub fn format_ignore_line(path: &Path, home: &Path) -> String {
    if path == home {
        return "~".into();
    }
    if let Ok(rel) = path.strip_prefix(home) {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

pub fn add_ignore_entry(existing: &str, path: &Path, home: &Path) -> Result<(String, bool, String), IgnoreError> {
    let list = IgnoreList::parse(existing, home)?;
    let formatted = format_ignore_line(path, home);
    let resolved = parse_ignore_path(&formatted, home)?;
    let target = parts(&resolved);
    if list.entries.iter().any(|(_, e)| *e == target) {
        return Ok((existing.to_string(), false, formatted));
    }
    let mut out = existing.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&formatted);
    out.push('\n');
    Ok((out, true, formatted))
}

pub fn remove_ignore_entry(existing: &str, path: &Path, home: &Path) -> Result<(String, usize), IgnoreError> {
    IgnoreList::parse(existing, home)?;
    let formatted = format_ignore_line(path, home);
    let resolved = parse_ignore_path(&formatted, home)?;
    let target = parts(&resolved);

    let has_bom = existing.starts_with('\u{feff}');
    let body = existing.trim_start_matches('\u{feff}');
    let mut kept: Vec<&str> = Vec::new();
    let mut removed = 0usize;

    for (i, raw) in body.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            kept.push(raw);
            continue;
        }
        let parsed = parse_line(i + 1, trimmed, home)?;
        if parts(&parsed) == target {
            removed += 1;
        } else {
            kept.push(raw);
        }
    }

    let mut out = String::new();
    if has_bom && !kept.is_empty() {
        out.push('\u{feff}');
    }
    if !kept.is_empty() {
        out.push_str(&kept.join("\n"));
        out.push('\n');
    }
    Ok((out, removed))
}

impl IgnoreList {
    pub fn parse(text: &str, home: &Path) -> Result<Self, IgnoreError> {
        let mut entries = Vec::new();
        for (i, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let path = parse_line(i + 1, line, home)?;
            let comps = parts(&path);
            entries.push((
                IgnoreEntry {
                    line: i + 1,
                    raw: line.to_string(),
                    path,
                },
                comps,
            ));
        }
        Ok(IgnoreList { entries })
    }

    pub fn entries(&self) -> Vec<&IgnoreEntry> {
        self.entries.iter().map(|(e, _)| e).collect()
    }

    /// Whether removing `path` would remove something on the list, returning the matching rule.
    pub fn matching_entry(&self, path: &Path) -> Option<(&IgnoreEntry, IgnoreMatchKind)> {
        let p = parts(path);
        if let Some((entry, _)) = self.entries.iter().find(|(_, e)| *e == p) {
            return Some((entry, IgnoreMatchKind::Exact));
        }
        if let Some((entry, _)) = self.entries.iter().find(|(_, e)| p.starts_with(e)) {
            return Some((entry, IgnoreMatchKind::InsideProtected));
        }
        self.entries
            .iter()
            .find(|(_, e)| e.starts_with(&p))
            .map(|(entry, _)| (entry, IgnoreMatchKind::ContainsProtected))
    }

    /// Whether removing `path` would remove something on the list.
    pub fn protects(&self, path: &Path) -> bool {
        let p = parts(path);
        self.entries.iter().any(|(_, e)| e.starts_with(&p) || p.starts_with(e))
    }

    /// Moves protected items from the plan to its skipped list.
    pub fn filter(&self, plan: &mut CleanPlan) {
        plan.items.retain(|i| {
            let keep = !self.protects(&i.path);
            if !keep {
                plan.skipped.push(Skipped { what: i.path.display().to_string(), reason: IGNORED_REASON.into() });
            }
            keep
        });
    }

    /// Like `filter`, but a protected app keeps all its data: removing it would break the app.
    pub fn filter_uninstall(&self, up: &mut UninstallPlan) {
        if self.protects(&up.app.path) {
            up.plan.items.clear();
            up.plan.skipped.push(Skipped { what: up.app.path.display().to_string(), reason: IGNORED_REASON.into() });
        } else {
            self.filter(&mut up.plan);
        }
    }
}

/// Last line of defence: a `Trasher` that refuses protected paths, whatever the plan says.
pub struct Guarded<'a, T> {
    inner: T,
    ignore: &'a IgnoreList,
}

impl<'a, T> Guarded<'a, T> {
    pub fn new(inner: T, ignore: &'a IgnoreList) -> Self {
        Guarded { inner, ignore }
    }

    fn check(&self, path: &Path) -> io::Result<()> {
        if self.ignore.protects(path) { Err(io::Error::other(IGNORED_REASON)) } else { Ok(()) }
    }
}

impl<T: Trasher> Trasher for Guarded<'_, T> {
    fn trash(&self, path: &Path) -> io::Result<Option<Trashed>> {
        self.check(path)?;
        self.inner.trash(path)
    }

    fn remove_permanently(&self, path: &Path) -> io::Result<()> {
        self.check(path)?;
        self.inner.remove_permanently(path)
    }
}

impl<T: FileCloner> FileCloner for Guarded<'_, T> {
    fn clone_over(&self, source: &Path, destination: &Path, expected_hash: [u8; 32]) -> io::Result<()> {
        if self.ignore.protects(destination) {
            return Err(io::Error::other(IGNORED_REASON));
        }
        self.inner.clone_over(source, destination, expected_hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{NodeKind, PlanItem};
    use crate::rules::CATALOG;
    use crate::testing::{FakeFileCloner, FakeTrasher};

    fn list(text: &str) -> IgnoreList {
        IgnoreList::parse(text, Path::new("/Users/me")).unwrap()
    }

    #[test]
    fn protects_itself_children_and_parents_but_not_siblings() {
        let l = list("# keep\n\n~/Library/Caches/keep/\n/work/App\n");
        for yes in [
            "/Users/me/Library/Caches/keep",
            "/Users/me/Library/Caches/keep/a/b",
            "/Users/me/Library/Caches",
            "/users/me/library/caches/KEEP",
            "/work/app",
        ] {
            assert!(l.protects(Path::new(yes)), "{yes}");
        }
        for no in ["/Users/me/Library/Caches/keeper", "/Users/me/Library/Logs", "/work/App2"] {
            assert!(!l.protects(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn lines_it_does_not_understand_are_errors() {
        for bad in ["Library/Caches", "~other/x", "~/Library/*", "/a/../b"] {
            assert_eq!(IgnoreList::parse(&format!("# ok\n{bad}"), Path::new("/Users/me")).unwrap_err().line, 2, "{bad}");
        }
        assert!(!list("").protects(Path::new("/anything")));
    }

    #[test]
    fn filter_moves_items_to_skipped_and_guard_refuses() {
        let l = list("~/a");
        let item = |p: &str| PlanItem { id: "c-1".into(), category: CATALOG[0].category, path: p.into(), size: 1, kind: NodeKind::Dir };
        let mut plan = CleanPlan { items: vec![item("/Users/me/a"), item("/Users/me/b")], ..Default::default() };
        l.filter(&mut plan);
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.skipped[0].reason, IGNORED_REASON);

        let fake = FakeTrasher::default();
        let t = Guarded::new(&fake, &l);
        assert!(t.trash(Path::new("/Users/me/a")).is_err());
        assert!(t.remove_permanently(Path::new("/Users/me/a/x")).is_err());
        t.trash(Path::new("/Users/me/b")).unwrap();
        assert_eq!(fake.trashed(), vec![PathBuf::from("/Users/me/b")]);
        assert!(fake.removed().is_empty());

        let cloner = Guarded::new(FakeFileCloner::default(), &l);
        assert!(cloner.clone_over(Path::new("/Users/me/src"), Path::new("/Users/me/a/x"), [0; 32]).is_err());
        cloner.clone_over(Path::new("/Users/me/src"), Path::new("/Users/me/b"), [0; 32]).unwrap();
        assert_eq!(cloner.inner.cloned(), vec![(PathBuf::from("/Users/me/src"), PathBuf::from("/Users/me/b"))]);
    }

    #[test]
    fn entries_matching_and_roundtrip_mutations() {
        let home = Path::new("/Users/me");
        let l = list("# top comment\n\n~/Library/Caches/keep\n/work/App\n");
        assert_eq!(l.entries().len(), 2);
        assert_eq!(l.entries()[0].line, 3);
        assert_eq!(l.entries()[0].raw, "~/Library/Caches/keep");

        assert_eq!(
            l.matching_entry(Path::new("/Users/me/Library/Caches/KEEP")).map(|(e, k)| (e.line, k)),
            Some((3, IgnoreMatchKind::Exact))
        );
        assert_eq!(
            l.matching_entry(Path::new("/Users/me/Library/Caches/keep/sub")).map(|(e, k)| (e.line, k)),
            Some((3, IgnoreMatchKind::InsideProtected))
        );
        assert_eq!(
            l.matching_entry(Path::new("/Users/me/Library/Caches")).map(|(e, k)| (e.line, k)),
            Some((3, IgnoreMatchKind::ContainsProtected))
        );
        assert_eq!(l.matching_entry(Path::new("/Users/me/Downloads")), None);

        let initial = "# header\n\n~/Library/Caches/keep\n";
        let (dup, changed, line) = add_ignore_entry(initial, Path::new("/Users/me/library/caches/KEEP"), home).unwrap();
        assert!(!changed);
        assert_eq!(dup, initial);
        assert_eq!(line, "~/library/caches/KEEP");

        let (added, changed, line) = add_ignore_entry(initial, Path::new("/Users/me/Downloads/important"), home).unwrap();
        assert!(changed);
        assert_eq!(line, "~/Downloads/important");
        assert_eq!(added, "# header\n\n~/Library/Caches/keep\n~/Downloads/important\n");

        let (after_rm, count) = remove_ignore_entry(&added, Path::new("/Users/me/library/caches/keep"), home).unwrap();
        assert_eq!(count, 1);
        assert_eq!(after_rm, "# header\n\n~/Downloads/important\n");

        // Refuses to mutate a broken ignore file.
        assert!(add_ignore_entry("relative/bad\n", Path::new("/Users/me/x"), home).is_err());
        assert!(remove_ignore_entry("relative/bad\n", Path::new("/Users/me/x"), home).is_err());
    }
}
