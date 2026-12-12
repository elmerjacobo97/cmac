//! Deciding what could go. Nothing here removes anything.

use rayon::prelude::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::app::live::Liveness;
use crate::app::projects::{find_artifacts, idle_since};
use crate::app::scan::{ScanOptions, scan};
use crate::domain::{Category, CleanPlan, CleanPolicy, Disposal, NodeKind, PlanItem, Risk, Skipped};
use crate::ports::{AppInspector, FileSystem, FsEntry, ProgressSink};
use crate::rules::Rule;

use super::shared::{check_store, links_into_store};
use super::*;

pub fn plan_clean(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    home: &Path,
    rules: &[Rule],
    sel: &Selection,
    progress: &dyn ProgressSink,
) -> Result<CleanPlan, CleanError> {
    let sources = all_sources(rules);
    let mut plan = CleanPlan::default();

    // ---- 1. which categories are in play
    let explicit = !sel.categories.is_empty();
    let mut chosen: Vec<&Source<'_>> = Vec::new();
    if explicit {
        for id in &sel.categories {
            let Some(src) = sources.iter().find(|s| s.category().id == id) else {
                let valid = sources.iter().map(|s| s.category().id).collect::<Vec<_>>().join(", ");
                return Err(CleanError::UnknownCategory { id: id.clone(), valid });
            };
            if src.policy() == CleanPolicy::Never {
                plan.skipped.push(Skipped {
                    what: src.category().id.to_string(),
                    reason: format!("not cleaned by cmac. {}", src.category().hint),
                });
                continue;
            }
            if src.category().id == "trash" && sel.disposal != Disposal::Permanent {
                return Err(CleanError::NeedsPermanent(id.clone()));
            }
            chosen.push(src);
        }
    } else {
        for src in &sources {
            let c = src.category();
            if sel.exclude_categories.iter().any(|e| e == c.id) {
                continue;
            }
            let wanted = if sel.ids.is_some() || sel.every_risk {
                // The user names or picks single items: any removable category may hold them.
                src.policy() != CleanPolicy::Never && (c.id != "trash" || sel.disposal == Disposal::Permanent)
            } else {
                c.risk == Risk::Safe && src.policy() != CleanPolicy::Never
            };
            if wanted {
                chosen.push(src);
            }
        }
    }

    // ---- 2. candidates
    let mut candidates: Vec<(Category, PathBuf, NodeKind)> = Vec::new();
    let all_locations: Vec<(&'static str, PathBuf)> = rules
        .iter()
        .flat_map(|r| r.locations.iter().map(move |l| (r.category.id, home.join(l))))
        .collect();

    for src in &chosen {
        match src {
            Source::Rule(rule) => collect_children(fs, home, rule, &all_locations, sel, &mut candidates, &mut plan),
            Source::Project(cat) => {
                if sel.projects.is_empty() {
                    if explicit {
                        plan.skipped.push(Skipped {
                            what: cat.id.to_string(),
                            reason: "project category: pass --projects <DIR> to search".into(),
                        });
                    }
                    continue;
                }
                for root in &sel.projects {
                    let search = find_artifacts(fs, root);
                    for f in search.found.into_iter().filter(|f| f.category.id == cat.id) {
                        // With --older-than-days, artifacts of projects still being worked on stay.
                        if let Some(days) = sel.older_than_days
                            && let Some(project) = f.path.parent()
                            && !idle_since(fs, project, days_before(sel.now, days))
                        {
                            let reason = format!("its project changed in the last {days} days");
                            plan.skipped.push(Skipped { what: f.path.display().to_string(), reason });
                            continue;
                        }
                        candidates.push((f.category, f.path, NodeKind::Dir));
                    }
                }
            }
        }
    }

    // ---- 3. drop anything nested inside another candidate (its parent already covers it)
    candidates.sort_by(|a, b| a.1.cmp(&b.1));
    candidates.dedup_by(|b, a| a.1 == b.1);
    let mut kept: Vec<(Category, PathBuf, NodeKind)> = Vec::new();
    for c in candidates {
        if kept.last().is_some_and(|last| c.1.starts_with(&last.1)) {
            continue;
        }
        kept.push(c);
    }

    // ---- 4. measure
    let leaf = ScanOptions { depth: 0, top_files: 0, ..Default::default() };
    let mut items: Vec<PlanItem> = kept
        .into_par_iter()
        .filter_map(|(category, path, kind)| {
            let size = scan(fs, &path, &leaf, progress).ok()?.total_size;
            (size > 0 || links_into_store(fs, home, &path)).then(|| PlanItem { id: item_id(&path), category, path, size, kind })
        })
        .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));

    // ---- 5. restrict to requested ids
    if let Some(ids) = &sel.ids {
        let have: BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
        if !missing.is_empty() {
            return Err(CleanError::UnknownIds(missing.join(", ")));
        }
        items.retain(|i| ids.contains(&i.id));
    }

    // ---- 6. leave out what is in use (open files, or the owning app is running)
    let live = Liveness::probe(fs, inspector, home, &items);
    items.retain(|i| match live.check(&i.path) {
        Ok(()) => true,
        Err(reason) => {
            plan.skipped.push(Skipped { what: i.path.display().to_string(), reason });
            false
        }
    });

    // ---- 7. leave out a shared store while something that uses it stays
    let leaving: BTreeSet<PathBuf> = items.iter().map(|i| i.path.clone()).collect();
    items.retain(|i| match check_store(fs, home, &i.path, &leaving) {
        Ok(()) => true,
        Err(reason) => {
            plan.skipped.push(Skipped { what: i.path.display().to_string(), reason });
            false
        }
    });

    plan.items = items;
    Ok(plan)
}

pub(super) fn collect_children(
    fs: &dyn FileSystem,
    home: &Path,
    rule: &Rule,
    all_locations: &[(&'static str, PathBuf)],
    sel: &Selection,
    out: &mut Vec<(Category, PathBuf, NodeKind)>,
    plan: &mut CleanPlan,
) {
    let id = rule.category.id;
    let cutoff = sel
        .older_than_days
        .or(rule.old_after_days)
        .map(|d| days_before(sel.now, d));

    for rel in rule.locations {
        let root = home.join(rel);
        match fs.stat(&root) {
            Ok(e) if e.kind == NodeKind::Symlink => {
                plan.skipped.push(Skipped {
                    what: root.display().to_string(),
                    reason: "location is a symlink; refusing to follow it".into(),
                });
                continue;
            }
            Ok(e) if e.kind != NodeKind::Dir => continue,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                plan.skipped.push(Skipped { what: root.display().to_string(), reason: e.to_string() });
                continue;
            }
        }
        let Ok(listing) = fs.read_dir(&root) else {
            plan.skipped.push(Skipped { what: root.display().to_string(), reason: "cannot read directory".into() });
            continue;
        };
        let owned_elsewhere = |child: &FsEntry| {
            all_locations.iter().any(|(owner, l)| *owner != id && l.starts_with(&child.path))
        };
        if let Some(cutoff) = cutoff {
            let matching: Vec<(Category, PathBuf, NodeKind)> = listing
                .entries
                .into_par_iter()
                // A child that is, or contains, another category's location belongs to that category.
                .filter(|child| !owned_elsewhere(child))
                .filter(|child| newest_mtime(fs, child).is_some_and(|m| m < cutoff))
                .map(|child| (rule.category, child.path, child.kind))
                .collect();
            out.extend(matching);
        } else {
            for child in listing.entries {
                if owned_elsewhere(&child) {
                    continue;
                }
                out.push((rule.category, child.path, child.kind));
            }
        }
    }
}

pub(super) fn days_before(now: SystemTime, days: u64) -> SystemTime {
    now.checked_sub(Duration::from_secs(days.saturating_mul(86_400))).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Most recent modification time in a subtree (files only; `None` if unknown).
pub(super) fn newest_mtime(fs: &dyn FileSystem, e: &FsEntry) -> Option<SystemTime> {
    if e.kind != NodeKind::Dir {
        return e.modified;
    }
    let listing = fs.read_dir(&e.path).ok()?;
    let mut newest = e.modified;
    for c in &listing.entries {
        // An unreadable/unknown child means we cannot prove the folder is old.
        let m = newest_mtime(fs, c)?;
        newest = Some(newest.map_or(m, |n| n.max(m)));
    }
    newest
}
