//! Which apps are installed and what sits in the leftover folders.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::app::guard::removable_kind;
use crate::domain::{NodeKind, ScanIssue};
use crate::ports::{AppInspector, BundleInfo, FileSystem, FsEntry};
use crate::rules::apps::{LEFTOVER_LOCATIONS, LeftoverLocation, app_dirs};

pub(crate) struct Installed {
    pub path: PathBuf,
    pub stem: String,
    pub info: BundleInfo,
    pub id_lower: String,
}

impl Installed {
    pub fn name(&self) -> String {
        self.info.display_name.clone().unwrap_or_else(|| self.stem.clone())
    }

    pub fn has_name(&self, lower: &str) -> bool {
        self.stem.to_lowercase() == lower || self.info.display_name.as_ref().is_some_and(|d| d.to_lowercase() == lower)
    }
}

pub(super) fn is_app_bundle(e: &FsEntry) -> bool {
    e.kind == NodeKind::Dir && e.path.extension().is_some_and(|x| x == "app")
}

pub(crate) fn discover(fs: &dyn FileSystem, inspector: &dyn AppInspector, home: &Path, issues: &mut Vec<ScanIssue>) -> Vec<Installed> {
    let mut bundles = Vec::new();
    for dir in app_dirs(home) {
        let listing = match fs.read_dir(&dir) {
            Ok(l) => l,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                issues.push(ScanIssue::from_io(dir, &e));
                continue;
            }
        };
        for e in listing.entries {
            if is_app_bundle(&e) {
                bundles.push(e.path);
            } else if e.kind == NodeKind::Dir
                && let Ok(sub) = fs.read_dir(&e.path)
            {
                // One level of plain folders (Utilities, "Chromium Apps.localized", vendor folders).
                bundles.extend(sub.entries.into_iter().filter(is_app_bundle).map(|s| s.path));
            }
        }
    }
    bundles.sort();
    bundles
        .into_iter()
        .filter_map(|path| match inspector.read_bundle(&path) {
            Ok(info) => {
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let id_lower = info.bundle_id.to_lowercase();
                Some(Installed { path, stem, info, id_lower })
            }
            Err(e) => {
                issues.push(ScanIssue::from_io(path, &e));
                None
            }
        })
        .collect()
}

pub(super) struct Entry {
    pub(super) loc: &'static LeftoverLocation,
    pub(super) entry: FsEntry,
    pub(super) name: String,
}

/// Lists every leftover location once. Symlinked locations are not followed.
pub(super) fn read_locations(fs: &dyn FileSystem, home: &Path, issues: &mut Vec<ScanIssue>) -> Vec<Entry> {
    let mut out = Vec::new();
    for loc in LEFTOVER_LOCATIONS {
        let root = home.join(loc.path);
        match fs.stat(&root) {
            Ok(e) if e.kind == NodeKind::Dir => {}
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                issues.push(ScanIssue::from_io(root, &e));
                continue;
            }
        }
        match fs.read_dir(&root) {
            Ok(listing) => {
                issues.extend(listing.issues);
                for entry in listing.entries.into_iter().filter(|e| removable_kind(e.kind)) {
                    let name = entry.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    out.push(Entry { loc, entry, name });
                }
            }
            Err(e) => issues.push(ScanIssue::from_io(root, &e)),
        }
    }
    out
}
