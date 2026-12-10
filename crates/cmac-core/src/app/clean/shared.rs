//! Stores that several items link into, so one of them cannot be judged alone.
//!
//! In the Hugging Face cache a repo's `blobs/` may hold symlinks into `hub/blobs`.
//! Removing that store while such a repo stays would break it.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::domain::NodeKind;
use crate::ports::FileSystem;
use crate::rules::SHARED_STORES;

pub(super) fn is_store(home: &Path, path: &Path) -> bool {
    SHARED_STORES.iter().any(|s| home.join(s) == path)
}

/// Whether `path` sits next to a shared store and links into it. Such a folder takes
/// almost no space, but it has to be listed or the store could never be removed.
pub(super) fn links_into_store(fs: &dyn FileSystem, home: &Path, path: &Path) -> bool {
    SHARED_STORES.iter().any(|s| {
        let store = home.join(s);
        path != store && path.parent() == store.parent() && has_links(fs, path)
    })
}

/// A store may only go when everything that links into it goes too (`leaving`).
pub(super) fn check_store(
    fs: &dyn FileSystem,
    home: &Path,
    path: &Path,
    leaving: &BTreeSet<PathBuf>,
) -> Result<(), String> {
    if !is_store(home, path) {
        return Ok(());
    }
    let Some(listing) = path.parent().and_then(|p| fs.read_dir(p).ok()) else {
        return Err("shared files: cannot check what uses them".into());
    };
    let mut users: Vec<String> = listing
        .entries
        .iter()
        .filter(|e| e.kind == NodeKind::Dir && e.path != path && !leaving.contains(&e.path))
        .filter(|e| has_links(fs, &e.path))
        .map(|e| repo_name(&e.path))
        .collect();
    if users.is_empty() {
        return Ok(());
    }
    users.sort();
    let more = users.len().saturating_sub(3);
    let mut names = users.into_iter().take(3).collect::<Vec<_>>().join(", ");
    if more > 0 {
        names.push_str(&format!(" and {more} more"));
    }
    Err(format!("shared files still used by {names}; remove those too"))
}

/// An unreadable folder counts as linking: unknown means in use.
fn has_links(fs: &dyn FileSystem, repo: &Path) -> bool {
    match fs.read_dir(&repo.join("blobs")) {
        Ok(l) => l.entries.iter().any(|e| e.kind == NodeKind::Symlink),
        Err(e) => !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
    }
}

/// `models--org--name` -> `org/name`.
fn repo_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.split_once("--").map_or_else(|| name.to_string(), |(_, rest)| rest.replace("--", "/"))
}
