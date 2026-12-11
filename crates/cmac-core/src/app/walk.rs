//! Walks user-chosen folders for regular files, skipping places where removing a file
//! would break something (packages, hidden tool folders, node_modules, ~/Library).

use crate::domain::{NodeKind, ScanIssue};
use crate::ports::{FileSystem, FsEntry};
use crate::rules::files::{PACKAGE_EXTENSIONS, SKIP_DIR_NAMES, SKIP_FILE_NAMES, SKIP_HOME_DIRS};
use crate::safety::is_protected;
use rayon::prelude::*;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FindError {
    #[error("pass at least one folder to search")]
    NoRoots,
    #[error("refusing to search {path}: {reason}")]
    InvalidRoot { path: String, reason: String },
    #[error("unknown item id(s): {0}. Run a dry run (without --apply) to list current ids")]
    UnknownIds(String),
}

pub(crate) fn is_package(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|x| PACKAGE_EXTENSIONS.iter().any(|p| x.eq_ignore_ascii_case(p)))
}

/// A directory the walker never enters.
fn skipped_dir(path: &Path, home: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    name.starts_with('.')
        || SKIP_DIR_NAMES.contains(&name.as_ref())
        || is_package(&name)
        || SKIP_HOME_DIRS.iter().any(|d| path == home.join(d))
}

fn skipped_file(path: &Path) -> bool {
    path.file_name().is_some_and(|n| SKIP_FILE_NAMES.iter().any(|s| n == *s))
}

/// Roots must be absolute, not protected, not inside ~/Library or a package.
pub(crate) fn validate_roots(roots: &[PathBuf], home: &Path) -> Result<(), FindError> {
    if roots.is_empty() {
        return Err(FindError::NoRoots);
    }
    for r in roots {
        let bad = |reason: &str| Err(FindError::InvalidRoot { path: r.display().to_string(), reason: reason.into() });
        if !r.is_absolute() || r.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
            return bad("not an absolute, normalized path");
        }
        // Searching inside home folders (~/Documents, ...) is fine; system folders are not.
        if !r.starts_with(home) && is_protected(r, home) {
            return bad("system or protected folder");
        }
        if SKIP_HOME_DIRS.iter().any(|d| r.starts_with(home.join(d))) {
            return bad("app data lives there; use `cmac clean` or `cmac uninstall`");
        }
        if r.components().any(|c| is_package(&c.as_os_str().to_string_lossy())) {
            return bad("inside a macOS package (.app, .photoslibrary, ...)");
        }
    }
    Ok(())
}

/// True if `path` lies inside one of `roots` and no folder between that root and the
/// file is one the walker skips. Used again at apply time.
pub(crate) fn reachable(path: &Path, roots: &[PathBuf], home: &Path) -> bool {
    roots.iter().any(|root| {
        path != root
            && path.starts_with(root)
            && !skipped_file(path)
            && !path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
            && path.ancestors().skip(1).take_while(|a| *a != root.as_path()).all(|a| !skipped_dir(a, home))
    })
}

pub(crate) struct Walk {
    pub files: Vec<FsEntry>,
    pub issues: Vec<ScanIssue>,
}

/// Regular files under `roots` for which `keep` is true. Symlinks are never followed.
pub(crate) fn find_files(
    fs: &dyn FileSystem,
    roots: &[PathBuf],
    home: &Path,
    keep: &(dyn Fn(&FsEntry) -> bool + Sync),
) -> Walk {
    let files = Mutex::new(Vec::new());
    let issues = Mutex::new(Vec::new());
    roots.par_iter().for_each(|r| walk(fs, r, home, keep, &files, &issues));
    let mut files = files.into_inner().unwrap();
    files.sort_by(|a: &FsEntry, b| a.path.cmp(&b.path));
    files.dedup_by(|a, b| a.path == b.path); // overlapping roots
    Walk { files, issues: issues.into_inner().unwrap() }
}

fn walk(
    fs: &dyn FileSystem,
    dir: &Path,
    home: &Path,
    keep: &(dyn Fn(&FsEntry) -> bool + Sync),
    files: &Mutex<Vec<FsEntry>>,
    issues: &Mutex<Vec<ScanIssue>>,
) {
    let listing = match fs.read_dir(dir) {
        Ok(l) => l,
        Err(e) => {
            issues.lock().unwrap().push(ScanIssue::from_io(dir.to_path_buf(), &e));
            return;
        }
    };
    issues.lock().unwrap().extend(listing.issues);
    let mut descend = Vec::new();
    let mut found = Vec::new();
    for e in listing.entries {
        match e.kind {
            NodeKind::Dir if !skipped_dir(&e.path, home) => descend.push(e.path),
            NodeKind::File if keep(&e) && !skipped_file(&e.path) => found.push(e),
            _ => {}
        }
    }
    files.lock().unwrap().extend(found);
    descend.par_iter().for_each(|p| walk(fs, p, home, keep, files, issues));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeFileSystem;

    const HOME: &str = "/Users/me";

    #[test]
    fn skips_packages_hidden_node_modules_library_and_symlinks() {
        let mut fs = FakeFileSystem::new();
        for d in [HOME, "/Users/me/Library", "/Users/me/w", "/Users/me/w/.git", "/Users/me/w/node_modules",
                  "/Users/me/w/Foo.app", "/Users/me/w/Pics.photoslibrary", "/Users/me/w/sub"] {
            fs.dir(d, 0);
        }
        for f in ["/Users/me/Library/a", "/Users/me/w/.git/b", "/Users/me/w/node_modules/c", "/Users/me/w/Foo.app/d",
                  "/Users/me/w/Pics.photoslibrary/e", "/Users/me/w/sub/keep", "/Users/me/top"] {
            fs.file(f, 10);
        }
        fs.symlink("/Users/me/w/link", 10);
        fs.file("/Users/me/w/sub/Docker.raw", 10);
        let w = find_files(&fs, &[PathBuf::from(HOME)], Path::new(HOME), &|_| true);
        let got: Vec<_> = w.files.iter().map(|f| f.path.display().to_string()).collect();
        assert_eq!(got, vec!["/Users/me/top", "/Users/me/w/sub/keep"]);
    }

    #[test]
    fn roots_are_validated() {
        let home = Path::new(HOME);
        let ok = |p: &str| validate_roots(&[PathBuf::from(p)], home).is_ok();
        assert!(ok("/Users/me"));
        assert!(ok("/Users/me/Downloads"));
        assert!(ok("/Users/me/Documents"));
        assert!(ok("/Volumes/T7/Media"));
        assert!(!ok("/System"));
        assert!(!ok("/Users/me/Library/Caches"));
        assert!(!ok("/Users/me/w/Foo.app"));
        assert!(!ok("relative"));
        assert_eq!(validate_roots(&[], home), Err(FindError::NoRoots));
    }

    #[test]
    fn reachable_mirrors_the_walk() {
        let home = Path::new(HOME);
        let roots = vec![PathBuf::from("/Users/me/w")];
        assert!(reachable(Path::new("/Users/me/w/sub/keep"), &roots, home));
        assert!(!reachable(Path::new("/Users/me/w/Foo.app/d"), &roots, home));
        assert!(!reachable(Path::new("/Users/me/w/.git/b"), &roots, home));
        assert!(!reachable(Path::new("/Users/me/other"), &roots, home));
        assert!(!reachable(Path::new("/Users/me/w"), &roots, home));
        assert!(!reachable(Path::new("/Users/me/w/../x"), &roots, home));
    }
}
