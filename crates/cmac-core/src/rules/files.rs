//! Data for the file finders (duplicates, large files) and launch agents.

use crate::domain::{Category, Risk};

const fn cat(id: &'static str, name: &'static str, description: &'static str, risk: Risk, hint: &'static str) -> Category {
    Category { id, name, description, risk, hint }
}

pub const DUPLICATE: Category = cat("duplicate", "Duplicate copy", "Identical content to a file that is kept", Risk::Review,
    "One copy is always kept; check that the kept path is the one you want.");
pub const LARGE_FILE: Category = cat("large-file", "Large file", "A big file in a folder you chose", Risk::Review,
    "Your file: only you can tell whether you still need it.");
pub const EXPLORED: Category = cat("explored", "Chosen by you", "Picked while exploring a folder", Risk::Review,
    "Your files: only you can tell whether you still need them.");
pub const INSTALLER: Category = cat("installer", "Installer file", "A disk image or installer package", Risk::Review,
    "Usually downloadable again, but a disk image can also be your own archive.");
pub const INSTALLER_EXTENSIONS: &[&str] = &["dmg", "pkg", "mpkg", "iso", "xip"];
/// Searched by `cmac installer` when no folder is given.
pub const INSTALLER_DIRS: &[&str] = &["Downloads", "Desktop"];
pub const BROKEN_AGENT: Category = cat("broken-agent", "Broken launch agent", "A background job whose program no longer exists", Risk::Safe,
    "It cannot run anyway; usually left behind by an uninstalled app.");

/// macOS packages: folders that look like files. Never walked into, since removing a
/// file inside one breaks it.
pub const PACKAGE_EXTENSIONS: &[&str] = &[
    "app", "appex", "bundle", "framework", "xcframework", "dsym", "plugin", "kext", "photoslibrary", "musiclibrary", "tvlibrary",
    "photolibrary", "aplibrary", "migratedphotolibrary", "fcpbundle", "logicx", "band", "imovielibrary", "xcodeproj",
    "xcworkspace", "playground", "xcarchive", "pkg", "mpkg", "rtfd", "pages", "numbers", "key", "sparsebundle",
    "lrlibrary", "lrdata", "dmgpart", "vmwarevm", "pvm", "utm",
];

/// Files never listed: removing them destroys data managed by another tool.
pub const SKIP_FILE_NAMES: &[&str] = &["Docker.raw", "Docker.qcow2"];

/// Folder names never walked into (besides hidden folders).
pub const SKIP_DIR_NAMES: &[&str] = &["node_modules"];

/// Home-relative folders never walked into.
pub const SKIP_HOME_DIRS: &[&str] = &["Library", ".Trash"];

/// Where launchd jobs live. `true` = relative to home (user scope).
pub const AGENT_DIRS: &[(&str, bool)] =
    &[("Library/LaunchAgents", true), ("/Library/LaunchAgents", false), ("/Library/LaunchDaemons", false)];
