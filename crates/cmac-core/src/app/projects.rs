//! Finds regenerable build artifacts (node_modules, target/, ...) inside project folders.

use crate::domain::{Category, NodeKind, ScanIssue};
use crate::ports::FileSystem;
use crate::rules::projects as cats;
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Directories never worth descending into while searching.
const SKIP_DIRS: &[&str] = &[".git", ".hg", ".svn", ".Trash"];

pub(crate) struct Found {
    pub category: Category,
    pub path: PathBuf,
}

#[derive(Default)]
pub(crate) struct Search {
    pub found: Vec<Found>,
    pub issues: Vec<ScanIssue>,
}

pub(crate) fn find_artifacts(fs: &dyn FileSystem, root: &Path) -> Search {
    let found = Mutex::new(Vec::new());
    let issues = Mutex::new(Vec::new());
    match fs.stat(root) {
        Ok(_) => walk(fs, root, &found, &issues),
        Err(e) => issues.lock().unwrap().push(ScanIssue::from_io(root.to_path_buf(), &e)),
    }
    let mut found = found.into_inner().unwrap();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Search { found, issues: issues.into_inner().unwrap() }
}

fn walk(fs: &dyn FileSystem, dir: &Path, found: &Mutex<Vec<Found>>, issues: &Mutex<Vec<ScanIssue>>) {
    let listing = match fs.read_dir(dir) {
        Ok(l) => l,
        Err(e) => {
            issues.lock().unwrap().push(ScanIssue::from_io(dir.to_path_buf(), &e));
            return;
        }
    };
    issues.lock().unwrap().extend(listing.issues);

    let names: HashSet<String> = listing
        .entries
        .iter()
        .filter_map(|e| e.path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();

    let mut descend = Vec::new();
    for e in listing.entries.iter().filter(|e| e.kind == NodeKind::Dir) {
        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match classify(fs, &name, &names, &e.path) {
            // A match is not descended into: its contents are part of its size.
            Some(category) => found.lock().unwrap().push(Found { category, path: e.path.clone() }),
            None if SKIP_DIRS.contains(&name.as_str()) => {}
            None => descend.push(e.path.clone()),
        }
    }
    descend.par_iter().for_each(|p| walk(fs, p, found, issues));
}

/// Decides whether directory `name` is a known artifact, using its siblings as evidence.
fn classify(fs: &dyn FileSystem, name: &str, siblings: &HashSet<String>, path: &Path) -> Option<Category> {
    let has = |n: &str| siblings.contains(n);
    match name {
        "node_modules" => Some(cats::NODE_MODULES),
        "target" if has("Cargo.toml") => Some(cats::RUST_TARGET),
        ".next" if has("package.json") => Some(cats::NEXT_BUILD),
        ".gradle" if has("build.gradle") || has("build.gradle.kts") || has("settings.gradle") || has("settings.gradle.kts") => {
            Some(cats::GRADLE_PROJECT)
        }
        ".venv" | "venv" if fs.stat(&path.join("pyvenv.cfg")).is_ok() => Some(cats::PYTHON_VENV),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeFileSystem;

    fn ids(s: &Search) -> Vec<(&'static str, String)> {
        s.found.iter().map(|f| (f.category.id, f.path.display().to_string())).collect()
    }

    #[test]
    fn finds_artifacts_using_sibling_evidence() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/p", 0);
        fs.dir("/p/web", 0);
        fs.file("/p/web/package.json", 1);
        fs.dir("/p/web/node_modules", 0);
        fs.dir("/p/web/.next", 0);
        fs.dir("/p/rs", 0);
        fs.file("/p/rs/Cargo.toml", 1);
        fs.dir("/p/rs/target", 0);
        // `target` without Cargo.toml must NOT match.
        fs.dir("/p/other", 0);
        fs.dir("/p/other/target", 0);
        // A virtualenv needs pyvenv.cfg inside.
        fs.dir("/p/py", 0);
        fs.dir("/p/py/.venv", 0);
        fs.file("/p/py/.venv/pyvenv.cfg", 1);
        fs.dir("/p/py/venv", 0); // plain folder named venv: no pyvenv.cfg

        let s = find_artifacts(&fs, Path::new("/p"));
        assert_eq!(
            ids(&s),
            vec![
                ("project-python-venv", "/p/py/.venv".into()),
                ("project-rust-target", "/p/rs/target".into()),
                ("project-next-build", "/p/web/.next".into()),
                ("project-node-modules", "/p/web/node_modules".into()),
            ]
        );
    }

    #[test]
    fn does_not_descend_into_matches() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/p", 0);
        fs.dir("/p/a", 0);
        fs.dir("/p/a/node_modules", 0);
        fs.dir("/p/a/node_modules/dep", 0);
        fs.dir("/p/a/node_modules/dep/node_modules", 0);
        let s = find_artifacts(&fs, Path::new("/p"));
        assert_eq!(s.found.len(), 1);
    }

    #[test]
    fn missing_root_is_reported() {
        let fs = FakeFileSystem::new();
        let s = find_artifacts(&fs, Path::new("/nope"));
        assert!(s.found.is_empty());
        assert_eq!(s.issues.len(), 1);
    }
}
