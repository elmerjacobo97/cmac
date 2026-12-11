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
use crate::rules::{OWNED_BY_APP, SYSTEM_PROCESSES};
use crate::rules::apps::GENERIC_NAMES;
use std::path::{Path, PathBuf};

pub(crate) struct Liveness {
    caches: PathBuf,
    /// Folders with a known owner app (`OWNED_BY_APP`).
    owned: Vec<(PathBuf, &'static str)>,
    open: Result<Vec<OpenFile>, String>,
    /// Installed apps that have a running process; `None` when not probed.
    running: Option<Result<Vec<Installed>, String>>,
}

impl Liveness {
    /// Probes once for all `items`. The app probe only runs if an item belongs to an app.
    pub fn probe(fs: &dyn FileSystem, inspector: &dyn AppInspector, home: &Path, items: &[PlanItem]) -> Self {
        let caches = home.join("Library/Caches");
        let open = inspector.open_files().map_err(|e| e.to_string());
        let owned: Vec<(PathBuf, &str)> = OWNED_BY_APP.iter().map(|(dir, id)| (home.join(dir), *id)).collect();
        let owned_item = |p: &Path| p.parent() == Some(caches.as_path()) || owned.iter().any(|(d, _)| p.starts_with(d));
        let running = items.iter().any(|i| owned_item(&i.path)).then(|| {
            let exes = inspector.running_executables().map_err(|e| e.to_string())?;
            let mut issues = Vec::new();
            let apps = discover(fs, inspector, home, &mut issues);
            Ok(apps.into_iter().filter(|a| exes.iter().any(|e| e.starts_with(&a.path))).collect())
        });
        Liveness { caches, owned, open, running }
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
        let owner = self.owned.iter().find(|(d, _)| path.starts_with(d)).map(|(_, id)| id.to_lowercase());
        let cache_name = (path.parent() == Some(self.caches.as_path())).then(|| path.file_name()).flatten();
        if owner.is_none() && cache_name.is_none() {
            return Ok(());
        }
        let apps = match &self.running {
            None => return Ok(()),
            Some(Err(e)) => return Err(format!("cannot tell whether its app is running ({e})")),
            Some(Ok(apps)) => apps,
        };
        let app = match (owner, cache_name) {
            (Some(id), _) => apps.iter().find(|a| a.id_lower == id),
            (None, Some(name)) => running_owner(&name.to_string_lossy(), apps),
            (None, None) => None,
        };
        match app {
            Some(app) => Err(format!("{} is running; quit it first", app.name())),
            None => Ok(()),
        }
    }
}

/// Who is using a skipped item, read back from the reasons `check` writes.
/// System services are all "macOS". `None` for any other reason.
pub fn in_use_by(reason: &str) -> Option<&str> {
    let process = if let Some(rest) = reason.strip_prefix("in use: ") {
        rest.split_once(" has ")?.0
    } else if let Some(process) = reason.strip_prefix("in use by ") {
        process
    } else {
        reason.strip_suffix(" is running; quit it first")?
    };
    Some(if SYSTEM_PROCESSES.contains(&process) { "macOS" } else { process })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_who_is_using_an_item() {
        assert_eq!(in_use_by("in use: Raycast has async.log open"), Some("Raycast"));
        assert_eq!(in_use_by("in use by UserEventAgent"), Some("macOS"));
        assert_eq!(in_use_by("Zed is running; quit it first"), Some("Zed"));
        assert_eq!(in_use_by("cannot tell whether it is in use (x)"), None);
        assert_eq!(in_use_by("protected by your ignore list"), None);
    }
}
