//! Deciding which app a file in `~/Library` belongs to, if any.

use std::path::Path;

use crate::domain::NodeKind;
use crate::rules::apps::{GENERIC_NAMES, LEFTOVER_LOCATIONS, LeftoverLocation};

use super::*;

/// A bundle id cmac is willing to match files against: at least two non-empty components.
pub(crate) fn valid_id(id_lower: &str) -> bool {
    let parts: Vec<&str> = id_lower.split('.').collect();
    parts.len() >= 2 && parts.iter().all(|p| !p.is_empty())
}

/// Apple's own namespaces (Shortcuts uses `is.workflow`, the TV app `tvappservices`).
pub(super) fn is_apple(id_lower: &str) -> bool {
    id_lower == "com.apple" || ["com.apple.", "is.workflow.", "tvappservices."].iter().any(|p| id_lower.starts_with(p))
}

/// Strips what macOS adds around a bundle id in file names: `.plist`, `.savedState`,
/// `.binarycookies`, a 10-character team id prefix and `group.`/`groups.`/`systemgroup.`. Keeps the case.
pub(crate) fn strip_decorations(name: &str) -> &str {
    let mut n = name;
    for suffix in [".plist", ".savedState", ".binarycookies"] {
        if let Some(cut) = n.len().checked_sub(suffix.len())
            && cut > 0
            && n.get(cut..).is_some_and(|s| s.eq_ignore_ascii_case(suffix))
        {
            n = &n[..cut];
            break;
        }
    }
    let b = n.as_bytes();
    if b.len() > 11 && b[10] == b'.' && b[..10].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        n = &n[11..];
    }
    for prefix in ["group.", "groups.", "systemgroup."] {
        if n.len() > prefix.len() && n.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix)) {
            n = &n[prefix.len()..];
            break;
        }
    }
    n
}

/// `norm` (lowercase) is the bundle id itself or something derived from it (`id.helper`, `id.<UUID>`).
pub(crate) fn claims(norm: &str, id_lower: &str) -> bool {
    norm == id_lower || norm.strip_prefix(id_lower).is_some_and(|rest| rest.starts_with('.'))
}

/// Looks like a reverse-DNS bundle id: `com.vendor.app`, `notion.id`. The first component
/// must be lowercase letters, which rules out names like `StoreTests.<UUID>`.
pub(super) fn looks_like_bundle_id(stripped: &str) -> bool {
    let parts: Vec<&str> = stripped.split('.').collect();
    parts.len() >= 2
        && parts[0].bytes().all(|c| c.is_ascii_lowercase())
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
}

/// First two components: `com.google.Chrome` -> `com.google`.
pub(crate) fn vendor(id_lower: &str) -> String {
    id_lower.split('.').take(2).collect::<Vec<_>>().join(".")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    /// Index into the installed apps; matched by bundle id.
    Bundle(usize),
    /// Matched by the app's name (only in `by_name` locations).
    Name(usize),
}

/// Which installed app a child of `loc` named `name` belongs to.
/// The most specific bundle id wins, so `com.foo` never takes `com.foo.bar`'s files.
pub(super) fn owner(loc: &LeftoverLocation, name: &str, apps: &[Installed]) -> Option<Owner> {
    let norm = strip_decorations(name).to_lowercase();
    let best = apps
        .iter()
        .enumerate()
        .filter(|(_, a)| valid_id(&a.id_lower) && claims(&norm, &a.id_lower))
        .max_by_key(|(_, a)| a.id_lower.len());
    if let Some((i, _)) = best {
        return Some(Owner::Bundle(i));
    }
    if !loc.by_name {
        return None;
    }
    let key = name.to_lowercase();
    if key.chars().count() < 3 || GENERIC_NAMES.contains(&key.as_str()) {
        return None;
    }
    let hits: Vec<usize> = apps.iter().enumerate().filter(|(_, a)| a.has_name(&key)).map(|(i, _)| i).collect();
    (hits.len() == 1).then(|| Owner::Name(hits[0]))
}

/// Data named after a bundle id that no installed app (or its vendor) accounts for.
pub(super) fn is_orphan(loc: &LeftoverLocation, name: &str, kind: NodeKind, apps: &[Installed]) -> bool {
    let stripped = strip_decorations(name);
    // A plain file must be a preferences/cookies file; `default.store` and the like are app data files.
    let lower = name.to_lowercase();
    if kind != NodeKind::Dir && !(lower.ends_with(".plist") || lower.ends_with(".binarycookies")) {
        return false;
    }
    if !looks_like_bundle_id(stripped) || owner(loc, name, apps).is_some() {
        return false;
    }
    let norm = stripped.to_lowercase();
    if is_apple(&norm) || norm.starts_with("homebrew.") {
        return false;
    }
    let v = vendor(&norm);
    // Conservative: anything from the vendor of an installed app may be its helper/updater.
    !apps.iter().any(|a| claims(&a.id_lower, &norm) || vendor(&a.id_lower) == v)
}

pub(super) fn location_of<'a>(home: &Path, path: &Path) -> Option<&'a LeftoverLocation> {
    let parent = path.parent()?;
    LEFTOVER_LOCATIONS.iter().find(|l| home.join(l.path) == parent)
}
