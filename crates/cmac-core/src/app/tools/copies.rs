//! Which of several copies of an npm package answers when its command is typed.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::domain::{Tool, Via};
use crate::ports::FileSystem;

/// Sets `copies` and `runs`. `search` is the `PATH`, in order.
pub(super) fn mark_copies(fs: &dyn FileSystem, search: &[PathBuf], tools: &mut [Tool]) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, t) in tools.iter().enumerate() {
        if t.via == Via::Npm {
            groups.entry(t.name.clone()).or_default().push(i);
        }
    }
    for members in groups.into_values().filter(|m| m.len() > 1) {
        let roots: Vec<Option<PathBuf>> =
            members.iter().map(|&i| tools[i].paths.first().and_then(|p| fs.canonicalize(p).ok())).collect();
        let names: BTreeSet<OsString> =
            members.iter().zip(&roots).flat_map(|(&i, root)| commands(fs, &tools[i], root.as_deref())).collect();
        // For each command, the first one on the PATH wins.
        let winners: Vec<PathBuf> = names
            .iter()
            .filter_map(|name| search.iter().find_map(|dir| fs.canonicalize(&dir.join(name)).ok()))
            .collect();
        let runs: Vec<bool> = roots
            .iter()
            .map(|root| root.as_ref().is_some_and(|r| winners.iter().any(|w| w.starts_with(r))))
            .collect();
        let known = runs.contains(&true);
        for (&i, run) in members.iter().zip(runs) {
            tools[i].copies = members.len();
            tools[i].runs = known.then_some(run);
        }
    }
}

/// The commands this copy put in `<prefix>/bin`.
fn commands(fs: &dyn FileSystem, tool: &Tool, root: Option<&Path>) -> Vec<OsString> {
    let Some(root) = root else { return Vec::new() };
    // `<prefix>/lib/node_modules/<name>`
    let bin = tool
        .paths
        .first()
        .and_then(|p| p.ancestors().find(|a| a.ends_with("lib/node_modules")))
        .and_then(|modules| modules.parent()?.parent())
        .map(|prefix| prefix.join("bin"));
    let Some(listing) = bin.and_then(|bin| fs.read_dir(&bin).ok()) else { return Vec::new() };
    listing
        .entries
        .into_iter()
        .filter(|e| fs.canonicalize(&e.path).is_ok_and(|target| target.starts_with(root)))
        .filter_map(|e| e.path.file_name().map(Into::into))
        .collect()
}
