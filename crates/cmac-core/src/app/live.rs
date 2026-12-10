//! "Is this still in use?" checks for `clean`.
//!
//! Removing a cache while its owner runs can break the app: a helper that keeps an
//! open SQLite database may keep writing to the unlinked file. Two probes decide:
//! - any file under the item is open by one of the user's processes (`lsof`);
//! - for children of `~/Library/Caches`, the app the folder is named after is running.
//!
//! When a probe fails cmac cannot tell, and an unknown answer counts as "in use".

use super::apps::{Installed, claims, discover, strip_decorations, valid_id};
use crate::domain::PlanItem;
use crate::ports::{AppInspector, FileSystem, OpenFile};
use crate::rules::apps::GENERIC_NAMES;
use std::path::{Path, PathBuf};

pub(crate) struct Liveness {
    caches: PathBuf,
    open: Result<Vec<OpenFile>, String>,
    /// Installed apps that have a running process; `None` when not probed.
    running: Option<Result<Vec<Installed>, String>>,
}

impl Liveness {
    /// Probes once for all `items`. The app probe only runs if an item sits in `~/Library/Caches`.
    pub fn probe(fs: &dyn FileSystem, inspector: &dyn AppInspector, home: &Path, items: &[PlanItem]) -> Self {
        let caches = home.join("Library/Caches");
        let open = inspector.open_files().map_err(|e| e.to_string());
        let running = items.iter().any(|i| i.path.parent() == Some(caches.as_path())).then(|| {
            let exes = inspector.running_executables().map_err(|e| e.to_string())?;
            let mut issues = Vec::new();
            let apps = discover(fs, inspector, home, &mut issues);
            Ok(apps.into_iter().filter(|a| exes.iter().any(|e| e.starts_with(&a.path))).collect())
        });
        Liveness { caches, open, running }
    }

    /// `Err(reason)` when the item is, or may be, in use.
    pub fn check(&self, path: &Path) -> Result<(), String> {
        match &self.open {
            Err(e) => return Err(format!("cannot tell whether it is in use ({e})")),
            Ok(open) => {
                if let Some(f) = open.iter().find(|f| f.path.starts_with(path)) {
                    return Err(match f.path.strip_prefix(path) {
                        Ok(rel) if !rel.as_os_str().is_empty() => format!("in use: {} has {} open", f.process, rel.display()),
                        _ => format!("in use by {}", f.process),
                    });
                }
            }
        }
        if path.parent() != Some(self.caches.as_path()) {
            return Ok(());
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy()) else { return Ok(()) };
        match &self.running {
            None => Ok(()),
            Some(Err(e)) => Err(format!("cannot tell whether its app is running ({e})")),
            Some(Ok(apps)) => match running_owner(&name, apps) {
                Some(app) => Err(format!("{} is running; quit it first", app.name())),
                None => Ok(()),
            },
        }
    }
}

/// The running app a cache folder belongs to: by bundle id (`com.foo.app`, `com.foo.app.helper`)
/// or by the app's name (`Firefox`), never by a generic name.
fn running_owner<'a>(name: &str, apps: &'a [Installed]) -> Option<&'a Installed> {
    let norm = strip_decorations(name).to_lowercase();
    let by_id = apps.iter().filter(|a| valid_id(&a.id_lower) && claims(&norm, &a.id_lower)).max_by_key(|a| a.id_lower.len());
    if by_id.is_some() {
        return by_id;
    }
    let key = name.to_lowercase();
    if key.chars().count() < 3 || GENERIC_NAMES.contains(&key.as_str()) {
        return None;
    }
    apps.iter().find(|a| a.has_name(&key))
}
