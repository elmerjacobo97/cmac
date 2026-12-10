//! Removing one app together with its files.

use rayon::prelude::*;
use std::path::{Component, Path};

use crate::app::clean::item_id;
use crate::app::guard::{check_live, dispose};
use crate::domain::{
    App, Category, CleanPlan, CleanReport, Disposal, ItemOutcome, NodeKind, Outcome, PlanItem, Skipped, UninstallPlan,
};
use crate::ports::{AppInspector, FileSystem, ProgressSink, Trasher};
use crate::rules::apps::{APP_BUNDLE, GENERIC_NAMES, NAME_MATCH, SYSTEM_LOCATIONS, app_dirs};
use crate::safety::{is_protected, is_within_allowed_roots};

use super::*;

pub(super) fn resolve(apps: &[Installed], query: &str) -> Result<usize, UninstallError> {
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

pub(super) fn no_dots(p: &Path) -> bool {
    p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

/// The plan's app record must still describe a real, non-Apple app in an app folder.
pub(super) fn validate_app(fs: &dyn FileSystem, inspector: &dyn AppInspector, home: &Path, app: &App) -> Result<(), String> {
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

/// A leftover must sit directly inside a known location, inside home, and still be named after the app.
pub(super) fn check_leftover(fs: &dyn FileSystem, home: &Path, app: &App, item: &PlanItem) -> Result<(), String> {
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
