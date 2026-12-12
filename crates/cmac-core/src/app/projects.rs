//! Finds regenerable build artifacts (node_modules, target/, ...) inside project folders.

use crate::domain::{Category, NodeKind, ScanIssue};
use crate::ports::FileSystem;
use crate::rules::files::PACKAGE_EXTENSIONS;
use crate::rules::projects as cats;
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// Directories never descended into while searching. `vendor` holds third-party code
/// whose folders (`dist/`, ...) are part of what was installed, not build output.
const SKIP_DIRS: &[&str] = &[".git", ".hg", ".svn", ".Trash", "vendor"];

/// Inside a macOS package (`.app`, ...) everything is part of the product.
fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|x| PACKAGE_EXTENSIONS.iter().any(|p| x.eq_ignore_ascii_case(p)))
}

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
            None if SKIP_DIRS.contains(&name.as_str()) || is_package(&e.path) => {}
            None => descend.push(e.path.clone()),
        }
    }
    descend.par_iter().for_each(|p| walk(fs, p, found, issues));
}

/// Whether nothing in the project (its build output aside) changed after `cutoff`.
/// Anything unreadable or undated counts as recent: idleness has to be proven.
pub(crate) fn idle_since(fs: &dyn FileSystem, project: &Path, cutoff: SystemTime) -> bool {
    if fs.stat(project).is_err() {
        return false;
    }
    let Ok(listing) = fs.read_dir(project) else { return false };
    if !listing.issues.is_empty() {
        return false;
    }
    let names: HashSet<String> =
        listing.entries.iter().filter_map(|e| e.path.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    listing.entries.iter().all(|e| {
        if e.kind != NodeKind::Dir {
            return e.modified.is_some_and(|m| m < cutoff);
        }
        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        classify(fs, &name, &names, &e.path).is_some() || idle_since(fs, &e.path, cutoff)
    })
}

/// Decides whether directory `name` is a known artifact, using its siblings as evidence.
fn classify(fs: &dyn FileSystem, name: &str, siblings: &HashSet<String>, path: &Path) -> Option<Category> {
    let has = |n: &str| siblings.contains(n);
    let gradle = || ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"].iter().any(|f| has(f));
    let nuxt = || has("nuxt.config.ts") || has("nuxt.config.js");
    match name {
        "node_modules" => Some(cats::NODE_MODULES),
        "target" if has("Cargo.toml") => Some(cats::RUST_TARGET),
        ".next" if has("package.json") => Some(cats::NEXT_BUILD),
        ".gradle" if gradle() => Some(cats::GRADLE_PROJECT),
        // `build/` only where it is always generated: in JavaScript projects it often holds sources.
        "build" if has("pubspec.yaml") => Some(cats::FLUTTER_BUILD),
        "build" if gradle() => Some(cats::GRADLE_BUILD),
        ".dart_tool" if has("pubspec.yaml") => Some(cats::FLUTTER_BUILD),
        ".build" if has("Package.swift") => Some(cats::SWIFT_BUILD),
        ".nuxt" | ".output" if nuxt() => Some(cats::WEB_CACHE),
        ".svelte-kit" if has("svelte.config.js") => Some(cats::WEB_CACHE),
        ".turbo" if has("turbo.json") || has("package.json") => Some(cats::WEB_CACHE),
        ".angular" if has("angular.json") => Some(cats::WEB_CACHE),
        "dist" if has("package.json") => Some(cats::JS_DIST),
        "Pods" if has("Podfile") => Some(cats::COCOAPODS),
        ".mypy_cache" => Some(cats::MYPY_CACHE),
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
        fs.dir("/p/py/.mypy_cache", 0);
        fs.dir("/p/py/venv", 0); // plain folder named venv: no pyvenv.cfg

        let s = find_artifacts(&fs, Path::new("/p"));
        assert_eq!(
            ids(&s),
            vec![
                ("project-mypy-cache", "/p/py/.mypy_cache".into()),
                ("project-python-venv", "/p/py/.venv".into()),
                ("project-rust-target", "/p/rs/target".into()),
                ("project-next-build", "/p/web/.next".into()),
                ("project-node-modules", "/p/web/node_modules".into()),
            ]
        );
    }

    #[test]
    fn build_and_dist_need_the_right_marker() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/p", 0);
        for (project, marker, dirs) in [
            ("flutter", "pubspec.yaml", &["build", ".dart_tool"][..]),
            ("android", "build.gradle.kts", &["build"]),
            ("electron", "package.json", &["build", "dist"]),
            ("plain", "readme.md", &["build", "dist", "Pods", ".build"]),
        ] {
            fs.dir(&format!("/p/{project}"), 0);
            fs.file(&format!("/p/{project}/{marker}"), 1);
            for d in dirs {
                fs.dir(&format!("/p/{project}/{d}"), 0);
            }
        }
        assert_eq!(
            ids(&find_artifacts(&fs, Path::new("/p"))),
            vec![
                ("project-gradle-build", "/p/android/build".into()),
                ("project-js-dist", "/p/electron/dist".into()),
                ("project-flutter-build", "/p/flutter/.dart_tool".into()),
                ("project-flutter-build", "/p/flutter/build".into()),
            ]
        );
    }

    #[test]
    fn idleness_ignores_build_output_and_needs_proof() {
        use std::time::{Duration, UNIX_EPOCH};
        let day = |n: u64| UNIX_EPOCH + Duration::from_secs(n * 86_400);
        let mut fs = FakeFileSystem::new();
        for d in ["/p", "/p/src", "/p/target"] {
            fs.dir(d, 0);
        }
        fs.file_modified("/p/Cargo.toml", 1, day(1));
        fs.file_modified("/p/src/main.rs", 1, day(2));
        fs.file_modified("/p/target/out", 1, day(90));
        assert!(idle_since(&fs, Path::new("/p"), day(10)));
        fs.file_modified("/p/src/new.rs", 1, day(50));
        assert!(!idle_since(&fs, Path::new("/p"), day(10)));
        assert!(!idle_since(&fs, Path::new("/missing"), day(10)));
    }

    #[test]
    fn never_looks_inside_packages_or_vendor() {
        let mut fs = FakeFileSystem::new();
        for d in ["/p", "/p/Tool.app", "/p/Tool.app/ext", "/p/Tool.app/ext/dist", "/p/vendor", "/p/vendor/lib", "/p/vendor/lib/node_modules"] {
            fs.dir(d, 0);
        }
        fs.file("/p/Tool.app/ext/package.json", 1);
        assert!(find_artifacts(&fs, Path::new("/p")).found.is_empty());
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
