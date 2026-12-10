//! App use cases: list installed apps, plan/apply an uninstall (bundle + leftovers),
//! and find data left behind by apps that are no longer installed.
//!
//! Leftovers are always *direct children* of a known `~/Library` folder, named after the
//! app's bundle id (or, in a few folders, its name). Apply re-validates exactly that,
//! so a stale or hand-edited plan cannot reach anything else.

use super::clean::item_id;
use super::guard::{check_live, dispose, removable_kind};
use super::scan::{ScanOptions, scan};
use crate::domain::{
    App, AppsReport, Category, CleanPlan, CleanReport, Disposal, ItemOutcome, NodeKind, Outcome, PlanItem, ScanIssue,
    Skipped, UninstallPlan,
};
use crate::ports::{AppInspector, BundleInfo, FileSystem, FsEntry, ProgressSink, Trasher};
use crate::rules::apps::{
    APP_BUNDLE, GENERIC_NAMES, LEFTOVER_LOCATIONS, LeftoverLocation, NAME_MATCH, ORPHAN, SYSTEM_LOCATIONS, app_dirs,
};
use crate::safety::{is_protected, is_within_allowed_roots};
use rayon::prelude::*;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UninstallError {
    #[error("no installed app matches {query:?}{}", suggest(.suggestions))]
    NotFound { query: String, suggestions: Vec<String> },
    #[error("{query:?} matches several apps: {}. Use the bundle id or the full path", .candidates.join(", "))]
    Ambiguous { query: String, candidates: Vec<String> },
    #[error("{0} is an Apple app; cmac does not uninstall Apple apps (drag it to the Trash in Finder if macOS allows it)")]
    AppleApp(String),
    #[error("{name} has an unusual bundle id {id:?}; refusing to guess which files are its own")]
    InvalidBundleId { name: String, id: String },
    #[error("unknown item id(s): {0}. Run a dry run (without --apply) to list current ids")]
    UnknownIds(String),
}

fn suggest(s: &[String]) -> String {
    if s.is_empty() { ". Run `cmac apps` to list installed apps".into() } else { format!(". Did you mean: {}?", s.join(", ")) }
}

// ---------------------------------------------------------------- discovery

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

fn is_app_bundle(e: &FsEntry) -> bool {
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

// ---------------------------------------------------------------- matching

/// A bundle id cmac is willing to match files against: at least two non-empty components.
pub(crate) fn valid_id(id_lower: &str) -> bool {
    let parts: Vec<&str> = id_lower.split('.').collect();
    parts.len() >= 2 && parts.iter().all(|p| !p.is_empty())
}

/// Apple's own namespaces (Shortcuts uses `is.workflow`, the TV app `tvappservices`).
fn is_apple(id_lower: &str) -> bool {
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
fn looks_like_bundle_id(stripped: &str) -> bool {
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
enum Owner {
    /// Index into the installed apps; matched by bundle id.
    Bundle(usize),
    /// Matched by the app's name (only in `by_name` locations).
    Name(usize),
}

/// Which installed app a child of `loc` named `name` belongs to.
/// The most specific bundle id wins, so `com.foo` never takes `com.foo.bar`'s files.
fn owner(loc: &LeftoverLocation, name: &str, apps: &[Installed]) -> Option<Owner> {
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
fn is_orphan(loc: &LeftoverLocation, name: &str, kind: NodeKind, apps: &[Installed]) -> bool {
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

// ---------------------------------------------------------------- leftover index

struct Entry {
    loc: &'static LeftoverLocation,
    entry: FsEntry,
    name: String,
}

/// Lists every leftover location once. Symlinked locations are not followed.
fn read_locations(fs: &dyn FileSystem, home: &Path, issues: &mut Vec<ScanIssue>) -> Vec<Entry> {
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

fn size_of(fs: &dyn FileSystem, path: &Path, progress: &dyn ProgressSink) -> u64 {
    let leaf = ScanOptions { depth: 0, top_files: 0, ..Default::default() };
    scan(fs, path, &leaf, progress).map(|r| r.total_size).unwrap_or(0)
}

fn to_app(a: &Installed, size: u64, leftovers: &[&Entry], leftover_size: u64, last_used: Option<SystemTime>) -> App {
    let activity = leftovers.iter().filter_map(|e| e.entry.modified).max();
    App {
        path: a.path.clone(),
        name: a.name(),
        bundle_id: a.info.bundle_id.clone(),
        version: a.info.version.clone(),
        size,
        leftover_size,
        last_used,
        last_active: last_used.max(activity),
    }
}

fn issues_to_skipped(issues: Vec<ScanIssue>) -> Vec<Skipped> {
    issues.into_iter().map(|i| Skipped { what: i.path.display().to_string(), reason: i.message }).collect()
}

fn filter_ids(items: &mut Vec<PlanItem>, ids: Option<&[String]>) -> Result<(), UninstallError> {
    if let Some(ids) = ids {
        let have: BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
        if !missing.is_empty() {
            return Err(UninstallError::UnknownIds(missing.join(", ")));
        }
        items.retain(|i| ids.contains(&i.id));
    }
    Ok(())
}

// ---------------------------------------------------------------- list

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

// ---------------------------------------------------------------- uninstall

fn resolve(apps: &[Installed], query: &str) -> Result<usize, UninstallError> {
    let q = query.trim();
    let not_found = |suggestions| UninstallError::NotFound { query: q.to_string(), suggestions };
    if q.contains('/') {
        let p = Path::new(q.trim_end_matches('/'));
        return apps.iter().position(|a| a.path == p).ok_or_else(|| not_found(vec![]));
    }
    let lower = q.to_lowercase();
    let name = lower.strip_suffix(".app").unwrap_or(&lower);
    let hits: Vec<usize> =
        apps.iter().enumerate().filter(|(_, a)| a.id_lower == lower || a.has_name(name)).map(|(i, _)| i).collect();
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => {
            let mut s: Vec<String> = apps
                .iter()
                .filter(|a| !name.is_empty() && (a.name().to_lowercase().contains(name) || a.id_lower.contains(name)))
                .map(Installed::name)
                .collect();
            s.truncate(5);
            Err(not_found(s))
        }
        many => Err(UninstallError::Ambiguous {
            query: q.to_string(),
            candidates: many.iter().map(|i| apps[*i].path.display().to_string()).collect(),
        }),
    }
}

fn is_running(inspector: &dyn AppInspector, bundle: &Path) -> Result<bool, String> {
    inspector.running_executables().map(|exes| exes.iter().any(|e| e.starts_with(bundle))).map_err(|e| e.to_string())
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

pub fn plan_uninstall(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    home: &Path,
    query: &str,
    ids: Option<&[String]>,
    progress: &dyn ProgressSink,
) -> Result<UninstallPlan, UninstallError> {
    let mut issues = Vec::new();
    let apps = discover(fs, inspector, home, &mut issues);
    let t = resolve(&apps, query)?;
    let target = &apps[t];
    if is_apple(&target.id_lower) {
        return Err(UninstallError::AppleApp(target.name()));
    }
    if !valid_id(&target.id_lower) {
        return Err(UninstallError::InvalidBundleId { name: target.name(), id: target.info.bundle_id.clone() });
    }

    let index = read_locations(fs, home, &mut issues);
    let mut found: Vec<(Category, &Entry)> = Vec::new();
    for e in &index {
        match owner(e.loc, &e.name, &apps) {
            Some(Owner::Bundle(i)) if apps[i].id_lower == target.id_lower => found.push((e.loc.category, e)),
            Some(Owner::Name(i)) if i == t => found.push((NAME_MATCH, e)),
            _ => {}
        }
    }

    let mut plan = CleanPlan::default();
    // Another copy of the same app (same bundle id) still needs this data.
    if let Some(twin) = apps.iter().enumerate().find(|(i, a)| *i != t && a.id_lower == target.id_lower) {
        for (_, e) in found.drain(..) {
            plan.skipped.push(Skipped {
                what: e.entry.path.display().to_string(),
                reason: format!("shared with another copy of the app at {}", twin.1.path.display()),
            });
        }
    }

    // System-wide files: reported so nothing is hidden, but never removed.
    for root in SYSTEM_LOCATIONS {
        let Ok(listing) = fs.read_dir(Path::new(root)) else { continue };
        for c in listing.entries {
            let name = c.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let by_id = claims(&strip_decorations(&name).to_lowercase(), &target.id_lower);
            let by_name = root.ends_with("Application Support") && target.has_name(&name.to_lowercase());
            if by_id || by_name {
                plan.skipped.push(Skipped {
                    what: c.path.display().to_string(),
                    reason: "system-wide file: needs admin rights, not removed by cmac".into(),
                });
            }
        }
    }

    let bundle_size = size_of(fs, &target.path, progress);
    let mut leftovers: Vec<PlanItem> = found
        .par_iter()
        .map(|(category, e)| PlanItem {
            id: item_id(&e.entry.path),
            category: *category,
            path: e.entry.path.clone(),
            size: size_of(fs, &e.entry.path, progress),
            kind: e.entry.kind,
        })
        .collect();
    leftovers.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    let leftover_size = leftovers.iter().map(|i| i.size).sum();

    let mut items = vec![PlanItem {
        id: item_id(&target.path),
        category: APP_BUNDLE,
        path: target.path.clone(),
        size: bundle_size,
        kind: NodeKind::Dir,
    }];
    items.extend(leftovers);
    filter_ids(&mut items, ids)?;
    plan.items = items;
    plan.skipped.extend(issues_to_skipped(issues));

    let last_used = inspector.last_used(std::slice::from_ref(&target.path)).into_iter().next().flatten();
    Ok(UninstallPlan {
        app: to_app(target, bundle_size, &found.iter().map(|(_, e)| *e).collect::<Vec<_>>(), leftover_size, last_used),
        plan,
        running: is_running(inspector, &target.path).unwrap_or(false),
    })
}

fn no_dots(p: &Path) -> bool {
    p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

/// The plan's app record must still describe a real, non-Apple app in an app folder.
fn validate_app(fs: &dyn FileSystem, inspector: &dyn AppInspector, home: &Path, app: &App) -> Result<(), String> {
    let p = &app.path;
    let dirs = app_dirs(home);
    let parent = p.parent().ok_or("app has no parent folder")?;
    let in_app_dir = dirs.iter().any(|d| d == parent)
        || (parent.extension().is_none_or(|x| x != "app") && parent.parent().is_some_and(|gp| dirs.iter().any(|d| d == gp)));
    if !no_dots(p) || p.extension().is_none_or(|x| x != "app") || !in_app_dir {
        return Err(format!("{} is not an app in /Applications or ~/Applications", p.display()));
    }
    match fs.stat(p) {
        Ok(e) if e.kind == NodeKind::Dir => {}
        _ => return Err(format!("{} no longer exists", p.display())),
    }
    let id = inspector.read_bundle(p).map_err(|e| format!("cannot read {}: {e}", p.display()))?.bundle_id.to_lowercase();
    if id != app.bundle_id.to_lowercase() {
        return Err("the app's bundle id changed since the plan was made".into());
    }
    if is_apple(&id) || !valid_id(&id) {
        return Err("refusing to uninstall this app".into());
    }
    Ok(())
}

fn location_of<'a>(home: &Path, path: &Path) -> Option<&'a LeftoverLocation> {
    let parent = path.parent()?;
    LEFTOVER_LOCATIONS.iter().find(|l| home.join(l.path) == parent)
}

/// A leftover must sit directly inside a known location, inside home, and still be named after the app.
fn check_leftover(fs: &dyn FileSystem, home: &Path, app: &App, item: &PlanItem) -> Result<(), String> {
    if is_protected(&item.path, home) || !is_within_allowed_roots(&item.path, &[home.to_path_buf()]) {
        return Err("outside the folders cmac may touch".into());
    }
    let loc = location_of(home, &item.path).ok_or("not directly inside a known app data folder")?;
    let name = item.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let id = app.bundle_id.to_lowercase();
    let stem = app.path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let lower = name.to_lowercase();
    let by_id = claims(&strip_decorations(&name).to_lowercase(), &id);
    let by_name = item.category.id == NAME_MATCH.id
        && loc.by_name
        && !GENERIC_NAMES.contains(&lower.as_str())
        && (lower == app.name.to_lowercase() || lower == stem);
    if !by_id && !by_name {
        return Err(format!("does not belong to {}", app.name));
    }
    check_live(fs, item)
}

pub fn apply_uninstall(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    trasher: &dyn Trasher,
    home: &Path,
    up: &UninstallPlan,
    disposal: Disposal,
) -> CleanReport {
    let skip_all = |why: String| CleanReport {
        disposal,
        outcomes: up.plan.items.iter().map(|i| ItemOutcome { item: i.clone(), outcome: Outcome::Skipped(why.clone()) }).collect(),
    };
    if let Err(why) = validate_app(fs, inspector, home, &up.app) {
        return skip_all(why);
    }
    match is_running(inspector, &up.app.path) {
        Ok(false) => {}
        Ok(true) => return skip_all(format!("{} is running; quit it first", up.app.name)),
        Err(e) => return skip_all(format!("cannot tell whether {} is running: {e}", up.app.name)),
    }

    // The bundle goes first, whatever order the plan has: if it cannot be removed the
    // app stays installed, and removing its data would only break it.
    let (bundle, rest): (Vec<&PlanItem>, Vec<&PlanItem>) = up.plan.items.iter().partition(|i| i.category.id == APP_BUNDLE.id);
    let mut outcomes = Vec::new();
    let mut stop: Option<String> = None;
    for item in bundle {
        if item.path != up.app.path || item.kind != NodeKind::Dir {
            outcomes.push(ItemOutcome { item: item.clone(), outcome: Outcome::Skipped("not this app's bundle".into()) });
            continue;
        }
        let outcome = match check_live(fs, item) {
            Ok(()) => dispose(trasher, item, disposal),
            Err(why) => Outcome::Skipped(why),
        };
        if outcome != Outcome::Done {
            stop = Some("the app itself was not removed, so its data was kept".into());
        }
        outcomes.push(ItemOutcome { item: item.clone(), outcome });
    }
    for item in rest {
        let outcome = match &stop {
            Some(why) => Outcome::Skipped(why.clone()),
            None => match check_leftover(fs, home, &up.app, item) {
                Ok(()) => dispose(trasher, item, disposal),
                Err(why) => Outcome::Skipped(why),
            },
        };
        outcomes.push(ItemOutcome { item: item.clone(), outcome });
    }
    CleanReport { disposal, outcomes }
}

// ---------------------------------------------------------------- orphans

pub fn plan_orphans(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    home: &Path,
    ids: Option<&[String]>,
    progress: &dyn ProgressSink,
) -> Result<CleanPlan, UninstallError> {
    let mut issues = Vec::new();
    let apps = discover(fs, inspector, home, &mut issues);
    let index = read_locations(fs, home, &mut issues);
    let mut items: Vec<PlanItem> = index
        .par_iter()
        .filter(|e| is_orphan(e.loc, &e.name, e.entry.kind, &apps))
        .map(|e| PlanItem {
            id: item_id(&e.entry.path),
            category: ORPHAN,
            path: e.entry.path.clone(),
            size: size_of(fs, &e.entry.path, progress),
            kind: e.entry.kind,
        })
        .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    filter_ids(&mut items, ids)?;
    Ok(CleanPlan { items, skipped: issues_to_skipped(issues) })
}

pub fn apply_orphans(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    trasher: &dyn Trasher,
    home: &Path,
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    // Installed apps are re-read now: something installed since the plan claims its data back.
    let apps = discover(fs, inspector, home, &mut Vec::new());
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let check = || -> Result<(), String> {
                if is_protected(&item.path, home) || !is_within_allowed_roots(&item.path, &[home.to_path_buf()]) {
                    return Err("outside the folders cmac may touch".into());
                }
                let loc = location_of(home, &item.path).ok_or("not directly inside a known app data folder")?;
                let name = item.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                if !is_orphan(loc, &name, item.kind, &apps) {
                    return Err("no longer orphaned (an installed app may use it)".into());
                }
                check_live(fs, item)
            };
            let outcome = match check() {
                Ok(()) => dispose(trasher, item, disposal),
                Err(why) => Outcome::Skipped(why),
            };
            ItemOutcome { item: item.clone(), outcome }
        })
        .collect();
    CleanReport { disposal, outcomes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::NoProgress;
    use crate::testing::{FakeAppInspector, FakeFileSystem, FakeTrasher};

    const HOME: &str = "/Users/me";

    fn home() -> &'static Path {
        Path::new(HOME)
    }

    /// Notion + Raycast installed, with typical leftovers, plus some unrelated data.
    fn setup() -> (FakeFileSystem, FakeAppInspector) {
        let mut fs = FakeFileSystem::new();
        let mut ins = FakeAppInspector::default();
        for d in ["/Applications", HOME, "/Users/me/Library", "/Users/me/Applications"] {
            fs.dir(d, 0);
        }
        for l in LEFTOVER_LOCATIONS {
            fs.dir(&format!("{HOME}/{}", l.path), 0);
        }
        fs.dir("/Applications/Notion.app", 0);
        fs.file("/Applications/Notion.app/bin", 300_000);
        ins.app("/Applications/Notion.app", "notion.id", Some("Notion"));
        fs.dir("/Applications/Raycast.app", 0);
        fs.file("/Applications/Raycast.app/bin", 200_000);
        ins.app("/Applications/Raycast.app", "com.raycast.macos", Some("Raycast"));
        fs.dir("/Applications/Safari.app", 0);
        ins.app("/Applications/Safari.app", "com.apple.Safari", Some("Safari"));

        let lib = "/Users/me/Library";
        fs.dir(&format!("{lib}/Application Support/Notion"), 0);
        fs.file(&format!("{lib}/Application Support/Notion/db"), 50_000);
        fs.dir(&format!("{lib}/Caches/notion.id"), 0);
        fs.file(&format!("{lib}/Caches/notion.id/c"), 20_000);
        fs.file(&format!("{lib}/Preferences/notion.id.plist"), 4_000);
        fs.dir(&format!("{lib}/Group Containers/SY64MV22J9.com.raycast.macos.shared"), 0);
        fs.file(&format!("{lib}/Group Containers/SY64MV22J9.com.raycast.macos.shared/x"), 8_000);
        fs.file(&format!("{lib}/HTTPStorages/com.raycast.macos.binarycookies"), 4_000);
        fs.dir(&format!("{lib}/Saved Application State/com.raycast.macos.savedState"), 0);
        fs.file(&format!("{lib}/Preferences/ByHost/com.raycast.macos.1234-ABCD.plist"), 4_000);
        // Unrelated / orphaned data.
        fs.dir(&format!("{lib}/Caches/com.gone.app"), 0);
        fs.file(&format!("{lib}/Caches/com.gone.app/blob"), 70_000);
        fs.file(&format!("{lib}/Preferences/com.apple.finder.plist"), 4_000);
        fs.file(&format!("{lib}/Preferences/StoreTests.0A1B.plist"), 4_000);
        fs.file(&format!("{lib}/LaunchAgents/homebrew.mxcl.redis.plist"), 4_000);
        fs.file(&format!("{lib}/LaunchAgents/com.raycast.updater.plist"), 4_000);
        fs.dir(&format!("{lib}/Application Support/Google"), 0);
        fs.file(&format!("{lib}/Application Support/default.store"), 4_000);
        fs.dir(&format!("{lib}/Group Containers/group.is.workflow.shortcuts"), 0);
        fs.file(&format!("{lib}/Group Containers/group.is.workflow.shortcuts/x"), 4_000);
        (fs, ins)
    }

    fn names(plan: &CleanPlan) -> Vec<String> {
        plan.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    // ---------------- blocks

    #[test]
    fn blocks_say_which_apps_cannot_be_uninstalled() {
        let (fs, ins) = setup();
        ins.run("/Applications/Raycast.app/Contents/MacOS/Raycast");
        let report = list_apps(&fs, &ins, home(), &NoProgress);
        let blocks = uninstall_blocks(&ins, &report.apps);
        let of = |name: &str| blocks[report.apps.iter().position(|a| a.name == name).unwrap()];
        assert_eq!(of("Notion"), None);
        assert_eq!(of("Raycast"), Some("running"));
        assert_eq!(of("Safari"), Some("Apple app"));
    }

    // ---------------- matching

    #[test]
    fn strips_macos_decorations() {
        assert_eq!(strip_decorations("com.foo.app.plist"), "com.foo.app");
        assert_eq!(strip_decorations("com.foo.app.savedState"), "com.foo.app");
        assert_eq!(strip_decorations("com.foo.app.binarycookies"), "com.foo.app");
        assert_eq!(strip_decorations("SY64MV22J9.com.foo.app.shared"), "com.foo.app.shared");
        assert_eq!(strip_decorations("group.com.foo.app"), "com.foo.app");
        assert_eq!(strip_decorations("ABCDE12345.group.com.foo"), "com.foo");
        assert_eq!(strip_decorations("243LU875E5.groups.com.apple.podcasts"), "com.apple.podcasts");
        assert_eq!(strip_decorations("systemgroup.com.apple.x.plist"), "com.apple.x");
        assert_eq!(strip_decorations(".plist"), ".plist");
        assert_eq!(strip_decorations("Notion"), "Notion");
    }

    #[test]
    fn claims_needs_a_component_boundary() {
        assert!(claims("com.foo.app", "com.foo.app"));
        assert!(claims("com.foo.app.helper", "com.foo.app"));
        assert!(!claims("com.foo.apple", "com.foo.app"));
        assert!(!claims("com.foo", "com.foo.app"));
    }

    #[test]
    fn bundle_id_shape() {
        assert!(looks_like_bundle_id("com.gone.app"));
        assert!(looks_like_bundle_id("notion.id"));
        assert!(!looks_like_bundle_id("StoreTests.0A1B"));
        assert!(!looks_like_bundle_id("Avatar Cache Index"));
        assert!(!looks_like_bundle_id("com..x"));
    }

    fn installed(id: &str, name: &str) -> Installed {
        Installed {
            path: format!("/Applications/{name}.app").into(),
            stem: name.into(),
            info: BundleInfo { bundle_id: id.into(), display_name: None, version: None },
            id_lower: id.to_lowercase(),
        }
    }

    #[test]
    fn most_specific_bundle_id_wins() {
        let apps = vec![installed("com.foo", "Foo"), installed("com.foo.bar", "Bar")];
        let caches = &LEFTOVER_LOCATIONS[1];
        assert_eq!(owner(caches, "com.foo.bar.helper", &apps), Some(Owner::Bundle(1)));
        assert_eq!(owner(caches, "com.foo.other", &apps), Some(Owner::Bundle(0)));
    }

    #[test]
    fn name_matches_only_where_allowed_and_not_generic() {
        let apps = vec![installed("notion.id", "Notion"), installed("com.google.Chrome", "Google")];
        let support = LEFTOVER_LOCATIONS.iter().find(|l| l.category.id == "app-support").unwrap();
        let prefs = LEFTOVER_LOCATIONS.iter().find(|l| l.category.id == "app-preferences").unwrap();
        assert_eq!(owner(support, "Notion", &apps), Some(Owner::Name(0)));
        assert_eq!(owner(prefs, "Notion", &apps), None);
        assert_eq!(owner(support, "Google", &apps), None, "generic vendor folder");
    }

    // ---------------- list

    #[test]
    fn lists_apps_with_leftover_sizes() {
        let (fs, ins) = setup();
        let r = list_apps(&fs, &ins, home(), &NoProgress);
        let notion = r.apps.iter().find(|a| a.bundle_id == "notion.id").unwrap();
        assert_eq!(notion.size, 300_000);
        assert_eq!(notion.leftover_size, 50_000 + 20_000 + 4_000);
        let raycast = r.apps.iter().find(|a| a.bundle_id == "com.raycast.macos").unwrap();
        assert_eq!(raycast.leftover_size, 8_000 + 4_000 + 4_000);
        assert_eq!(r.apps[0].bundle_id, "notion.id", "sorted by total footprint");
    }

    #[test]
    fn last_active_is_the_newest_of_spotlight_and_data_changes() {
        use std::time::{Duration, UNIX_EPOCH};
        let (mut fs, mut ins) = setup();
        let day = |n: u64| UNIX_EPOCH + Duration::from_secs(n * 86_400);
        fs.file_modified("/Users/me/Library/Preferences/notion.id.plist", 4_000, day(50));
        ins.used("/Applications/Notion.app", day(10));
        ins.used("/Applications/Raycast.app", day(70));
        let r = list_apps(&fs, &ins, home(), &NoProgress);
        let get = |id: &str| r.apps.iter().find(|a| a.bundle_id == id).unwrap().clone();
        assert_eq!(get("notion.id").last_used, Some(day(10)));
        assert_eq!(get("notion.id").last_active, Some(day(50)));
        assert_eq!(get("com.raycast.macos").last_active, Some(day(70)));
    }

    // ---------------- plan uninstall

    #[test]
    fn plan_has_bundle_first_then_leftovers() {
        let (fs, ins) = setup();
        let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        assert_eq!(names(&up.plan), vec!["Notion.app", "Notion", "notion.id", "notion.id.plist"]);
        assert_eq!(up.plan.items[0].category.id, "app-bundle");
        assert_eq!(up.plan.items[1].category.id, "app-name-match");
        assert_eq!(up.plan.total(), 374_000);
        assert!(!up.running);
    }

    #[test]
    fn plan_finds_team_prefixed_and_decorated_names() {
        let (fs, ins) = setup();
        let up = plan_uninstall(&fs, &ins, home(), "com.raycast.macos", None, &NoProgress).unwrap();
        let n = names(&up.plan);
        for want in [
            "SY64MV22J9.com.raycast.macos.shared",
            "com.raycast.macos.binarycookies",
            "com.raycast.macos.savedState",
            "com.raycast.macos.1234-ABCD.plist",
        ] {
            assert!(n.contains(&want.to_string()), "{want} in {n:?}");
        }
        assert!(!n.contains(&"com.raycast.updater.plist".to_string()), "vendor helper is not the app's own file");
    }

    #[test]
    fn query_by_name_path_and_errors() {
        let (mut fs, mut ins) = setup();
        assert!(plan_uninstall(&fs, &ins, home(), "/Applications/Notion.app", None, &NoProgress).is_ok());
        assert!(plan_uninstall(&fs, &ins, home(), "Notion.app", None, &NoProgress).is_ok());
        let e = plan_uninstall(&fs, &ins, home(), "notio", None, &NoProgress).unwrap_err();
        assert!(matches!(e, UninstallError::NotFound { ref suggestions, .. } if suggestions == &vec!["Notion".to_string()]));
        assert_eq!(
            plan_uninstall(&fs, &ins, home(), "safari", None, &NoProgress).unwrap_err(),
            UninstallError::AppleApp("Safari".into())
        );
        fs.dir("/Users/me/Applications/Notion.app", 0);
        ins.app("/Users/me/Applications/Notion.app", "notion.id", Some("Notion"));
        assert!(matches!(
            plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap_err(),
            UninstallError::Ambiguous { .. }
        ));
    }

    #[test]
    fn second_copy_keeps_the_shared_data() {
        let (mut fs, mut ins) = setup();
        fs.dir("/Users/me/Applications/Notion.app", 0);
        ins.app("/Users/me/Applications/Notion.app", "notion.id", Some("Notion"));
        let up = plan_uninstall(&fs, &ins, home(), "/Users/me/Applications/Notion.app", None, &NoProgress).unwrap();
        assert_eq!(names(&up.plan), vec!["Notion.app"]);
        assert!(up.plan.skipped.iter().any(|s| s.reason.contains("another copy")));
    }

    #[test]
    fn system_files_are_reported_not_planned() {
        let (mut fs, ins) = setup();
        fs.dir("/Library", 0);
        fs.dir("/Library/LaunchDaemons", 0);
        fs.file("/Library/LaunchDaemons/notion.id.helper.plist", 4_000);
        let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        assert!(up.plan.items.iter().all(|i| !i.path.starts_with("/Library")));
        assert!(up.plan.skipped.iter().any(|s| s.what.contains("LaunchDaemons") && s.reason.contains("admin")));
    }

    #[test]
    fn ids_are_stable_and_filter() {
        let (fs, ins) = setup();
        let a = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        let id = a.plan.items[2].id.clone();
        let b = plan_uninstall(&fs, &ins, home(), "notion", Some(std::slice::from_ref(&id)), &NoProgress).unwrap();
        assert_eq!(b.plan.items.len(), 1);
        assert_eq!(b.plan.items[0].id, id);
        let e = plan_uninstall(&fs, &ins, home(), "notion", Some(&["c-0000000000".to_string()][..]), &NoProgress).unwrap_err();
        assert!(matches!(e, UninstallError::UnknownIds(_)));
    }

    // ---------------- apply uninstall

    fn uninstall(fs: &FakeFileSystem, ins: &FakeAppInspector, t: &FakeTrasher, up: &UninstallPlan) -> CleanReport {
        apply_uninstall(fs, ins, t, home(), up, Disposal::Trash)
    }

    #[test]
    fn apply_moves_bundle_and_leftovers() {
        let (fs, ins) = setup();
        let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        let t = FakeTrasher::default();
        let r = uninstall(&fs, &ins, &t, &up);
        assert_eq!(r.count(|o| *o == Outcome::Done), 4);
        assert_eq!(t.trashed()[0], PathBuf::from("/Applications/Notion.app"));
    }

    #[test]
    fn running_app_is_not_touched() {
        let (fs, ins) = setup();
        let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        ins.run("/Applications/Notion.app/Contents/MacOS/Notion");
        let t = FakeTrasher::default();
        let r = uninstall(&fs, &ins, &t, &up);
        assert!(t.trashed().is_empty());
        assert!(r.outcomes.iter().all(|o| matches!(&o.outcome, Outcome::Skipped(m) if m.contains("running"))));
    }

    #[test]
    fn failed_bundle_keeps_the_data() {
        let (fs, ins) = setup();
        let up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        let t = FakeTrasher::default();
        t.fail_on("/Applications/Notion.app");
        let r = uninstall(&fs, &ins, &t, &up);
        assert!(t.trashed().is_empty());
        assert_eq!(r.count(|o| matches!(o, Outcome::Failed(_))), 1);
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 3);
    }

    #[test]
    fn bundle_is_removed_first_even_if_listed_last() {
        let (fs, ins) = setup();
        let mut up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        up.plan.items.rotate_left(1);
        let t = FakeTrasher::default();
        uninstall(&fs, &ins, &t, &up);
        assert_eq!(t.trashed()[0], PathBuf::from("/Applications/Notion.app"));
    }

    #[test]
    fn apply_refuses_tampered_items() {
        let (mut fs, ins) = setup();
        let mut up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        fs.dir("/Users/me/Documents", 0);
        fs.dir("/Users/me/Documents/notion.id", 0);
        let bad = [
            ("/Users/me/Documents/notion.id", "app-caches"),           // not a leftover location
            ("/Users/me/Library/Caches", "app-caches"),                // a location itself
            ("/Users/me/Library/Caches/com.gone.app", "app-caches"),   // someone else's
            ("/Users/me/Library/Application Support/Google", "app-name-match"),
            ("/Applications/Raycast.app", "app-bundle"),               // another app's bundle
        ];
        for (p, cat) in bad {
            let category = if cat == "app-bundle" { APP_BUNDLE } else if cat == "app-name-match" { NAME_MATCH } else { LEFTOVER_LOCATIONS[1].category };
            up.plan.items.push(PlanItem { id: "x".into(), category, path: p.into(), size: 1, kind: NodeKind::Dir });
        }
        let t = FakeTrasher::default();
        let r = uninstall(&fs, &ins, &t, &up);
        assert_eq!(t.trashed().len(), 4, "only the real plan items: {:?}", t.trashed());
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 5);
    }

    #[test]
    fn apply_refuses_a_forged_app_record() {
        let (fs, ins) = setup();
        let mut up = plan_uninstall(&fs, &ins, home(), "notion", None, &NoProgress).unwrap();
        up.app.bundle_id = "com.gone".into(); // would claim com.gone.app
        let t = FakeTrasher::default();
        uninstall(&fs, &ins, &t, &up);
        assert!(t.trashed().is_empty());
    }

    // ---------------- orphans

    #[test]
    fn orphans_exclude_installed_apple_vendor_and_non_ids() {
        let (fs, ins) = setup();
        let p = plan_orphans(&fs, &ins, home(), None, &NoProgress).unwrap();
        assert_eq!(names(&p), vec!["com.gone.app"]);
        assert_eq!(p.items[0].category.id, "orphan");
    }

    #[test]
    fn orphan_reclaimed_by_a_new_install_is_skipped() {
        let (mut fs, mut ins) = setup();
        let p = plan_orphans(&fs, &ins, home(), None, &NoProgress).unwrap();
        fs.dir("/Applications/Gone.app", 0);
        ins.app("/Applications/Gone.app", "com.gone.app", None);
        let t = FakeTrasher::default();
        let r = apply_orphans(&fs, &ins, &t, home(), &p, Disposal::Trash);
        assert!(t.trashed().is_empty());
        assert_eq!(r.count(|o| matches!(o, Outcome::Skipped(_))), 1);
    }

    #[test]
    fn orphans_apply() {
        let (fs, ins) = setup();
        let p = plan_orphans(&fs, &ins, home(), None, &NoProgress).unwrap();
        let t = FakeTrasher::default();
        apply_orphans(&fs, &ins, &t, home(), &p, Disposal::Permanent);
        assert_eq!(t.removed(), vec![PathBuf::from("/Users/me/Library/Caches/com.gone.app")]);
    }
}
