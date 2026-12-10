//! `cmac apps`: every installed app with its footprint.

use rayon::prelude::*;
use std::path::{Path, PathBuf};

use crate::domain::{App, AppsReport};
use crate::ports::{AppInspector, FileSystem, ProgressSink};

use super::*;

pub fn list_apps(fs: &dyn FileSystem, inspector: &dyn AppInspector, home: &Path, progress: &dyn ProgressSink) -> AppsReport {
    let mut issues = Vec::new();
    let apps = discover(fs, inspector, home, &mut issues);
    let index = read_locations(fs, home, &mut issues);

    let mut owned: Vec<Vec<&Entry>> = (0..apps.len()).map(|_| Vec::new()).collect();
    for e in &index {
        match owner(e.loc, &e.name, &apps) {
            Some(Owner::Bundle(i) | Owner::Name(i)) => owned[i].push(e),
            None => {}
        }
    }
    let paths: Vec<PathBuf> = apps.iter().map(|a| a.path.clone()).collect();
    let mut last_used = inspector.last_used(&paths);
    last_used.resize(apps.len(), None);

    let mut out: Vec<App> = apps
        .par_iter()
        .enumerate()
        .map(|(i, a)| {
            let size = size_of(fs, &a.path, progress);
            let leftovers = owned[i].iter().map(|e| size_of(fs, &e.entry.path, progress)).sum();
            to_app(a, size, &owned[i], leftovers, last_used[i])
        })
        .collect();
    out.sort_by(|a, b| (b.size + b.leftover_size).cmp(&(a.size + a.leftover_size)).then_with(|| a.name.cmp(&b.name)));
    AppsReport { apps: out, issues }
}

/// Why each app cannot be uninstalled right now (`None`: it can), so a frontend can say
/// so up front. `plan_uninstall` and `apply_uninstall` enforce the same rules themselves.
pub fn uninstall_blocks(inspector: &dyn AppInspector, apps: &[App]) -> Vec<Option<&'static str>> {
    let running = inspector.running_executables();
    apps.iter()
        .map(|a| {
            let id = a.bundle_id.to_lowercase();
            if is_apple(&id) {
                return Some("Apple app");
            }
            if !valid_id(&id) {
                return Some("unusual bundle id");
            }
            match &running {
                Ok(exes) if exes.iter().any(|e| e.starts_with(&a.path)) => Some("running"),
                Ok(_) => None,
                Err(_) => Some("cannot check if running"),
            }
        })
        .collect()
}
