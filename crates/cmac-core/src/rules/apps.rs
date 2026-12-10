//! Where apps live and where they leave files behind (data, not logic).

use crate::domain::{Category, Risk};
use std::path::{Path, PathBuf};

const fn cat(id: &'static str, name: &'static str, description: &'static str, risk: Risk, hint: &'static str) -> Category {
    Category { id, name, description, risk, hint }
}

/// A folder (relative to home) whose direct children are named after the app that created them.
#[derive(Debug, Clone, Copy)]
pub struct LeftoverLocation {
    pub category: Category,
    pub path: &'static str,
    /// Children may be named after the app's name instead of its bundle id
    /// (e.g. `Application Support/Notion` for `notion.id`).
    pub by_name: bool,
}

const fn loc(id: &'static str, name: &'static str, path: &'static str, by_name: bool) -> LeftoverLocation {
    LeftoverLocation {
        category: cat(id, name, "Files an app keeps in ~/Library", Risk::Safe, "Removed together with the app."),
        path,
        by_name,
    }
}

pub static LEFTOVER_LOCATIONS: &[LeftoverLocation] = &[
    loc("app-support", "Application Support", "Library/Application Support", true),
    loc("app-caches", "Caches", "Library/Caches", true),
    loc("app-preferences", "Preferences", "Library/Preferences", false),
    loc("app-preferences-byhost", "Preferences (ByHost)", "Library/Preferences/ByHost", false),
    loc("app-containers", "Containers", "Library/Containers", false),
    loc("app-group-containers", "Group Containers", "Library/Group Containers", false),
    loc("app-logs", "Logs", "Library/Logs", true),
    loc("app-saved-state", "Saved state", "Library/Saved Application State", false),
    loc("app-http-storage", "HTTP storage", "Library/HTTPStorages", false),
    loc("app-webkit", "WebKit data", "Library/WebKit", false),
    loc("app-cookies", "Cookies", "Library/Cookies", false),
    loc("app-launch-agents", "Launch agents", "Library/LaunchAgents", false),
    loc("app-scripts", "Application Scripts", "Library/Application Scripts", false),
];

/// System-wide folders. Matches here are reported, never removed (they need admin rights).
pub static SYSTEM_LOCATIONS: &[&str] = &[
    "/Library/Application Support",
    "/Library/Caches",
    "/Library/Preferences",
    "/Library/LaunchAgents",
    "/Library/LaunchDaemons",
    "/Library/PrivilegedHelperTools",
];

pub const APP_BUNDLE: Category = cat("app-bundle", "Application", "The .app bundle itself", Risk::Safe,
    "Reinstall the app to get it back.");
pub const NAME_MATCH: Category = cat("app-name-match", "Matched by app name", "Folder named after the app, not its bundle id", Risk::Review,
    "Very likely the app's data; check the path if the name is common.");
pub const ORPHAN: Category = cat("orphan", "Orphaned app data", "Data whose bundle id belongs to no app in /Applications or ~/Applications", Risk::Review,
    "May belong to a command-line tool, a helper, or an app installed elsewhere; check before removing.");

/// Names too generic to match a folder by name (vendor folders are shared by several apps).
pub const GENERIC_NAMES: &[&str] = &[
    "google", "microsoft", "adobe", "apple", "electron", "crashreporter", "crashpad", "mozilla", "jetbrains",
    "app", "application", "helper", "updater", "update", "data", "cache", "caches", "logs", "default",
];

/// Folders whose `.app` bundles (and one level of plain subfolders) are installed apps.
pub fn app_dirs(home: &Path) -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), home.join("Applications")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::is_protected;
    use std::collections::HashSet;

    #[test]
    fn locations_are_unique_and_not_protected() {
        let home = Path::new("/Users/me");
        let mut ids = HashSet::new();
        for l in LEFTOVER_LOCATIONS {
            assert!(ids.insert(l.category.id), "duplicate {}", l.category.id);
            assert!(!is_protected(&home.join(l.path), home), "{}", l.path);
        }
    }
}
