//! The user's own "never remove this" list.
//!
//! One path per line, absolute or starting with `~/`; blank lines and `#` comments are
//! allowed. It fails closed: a line cmac does not understand is an error, never skipped.
//! A listed path protects itself, everything inside it, and any folder that contains it.

use crate::domain::{CleanPlan, Skipped, Trashed, UninstallPlan};
use crate::ports::Trasher;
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

#[derive(Debug, Clone, Default)]
pub struct IgnoreList {
    /// Components, lowercased: macOS volumes are usually case-insensitive.
    entries: Vec<Vec<String>>,
}

fn parts(path: &Path) -> Vec<String> {
    path.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
}

impl IgnoreList {
    pub fn parse(text: &str, home: &Path) -> Result<Self, IgnoreError> {
        let mut entries = Vec::new();
        for (i, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |why| IgnoreError { line: i + 1, text: line.to_string(), why };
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
            entries.push(parts(&path));
        }
        Ok(IgnoreList { entries })
    }

    /// Whether removing `path` would remove something on the list.
    pub fn protects(&self, path: &Path) -> bool {
        let p = parts(path);
        self.entries.iter().any(|e| e.starts_with(&p) || p.starts_with(e))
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

impl<'a, T: Trasher> Guarded<'a, T> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{NodeKind, PlanItem};
    use crate::rules::CATALOG;
    use crate::testing::FakeTrasher;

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
    }
}
