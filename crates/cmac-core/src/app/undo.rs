//! Puts back what an earlier `--apply` moved to the Trash. It never overwrites.

use crate::app::item_id;
use crate::domain::{HistoryRun, Outcome, Skipped, UndoItem, UndoOutcome, UndoPlan};
use crate::ports::{FileSystem, HistoryLog, Restorer};
use std::collections::HashSet;
use std::io::{self, ErrorKind};
use std::path::{Component, Path};

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error("cannot read the history: {0}")]
    History(#[from] io::Error),
    #[error("not in the history: {}", .0.join(", "))]
    UnknownIds(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct UndoOptions {
    /// How many of the latest runs that still have something in the Trash.
    pub runs: usize,
    /// Only these items, from any run. `runs` is then ignored.
    pub ids: Vec<String>,
}

enum Blocked {
    /// Not in the Trash any more: restored, or the Trash was emptied.
    Gone(String),
    /// Still in the Trash but cannot go back now.
    Here(String),
}

fn plain(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|c| c == Component::ParentDir)
}

fn check(fs: &dyn FileSystem, item: &UndoItem) -> Result<(), Blocked> {
    let from = &item.trashed.path;
    let in_trash = from.components().any(|c| c.as_os_str() == ".Trash" || c.as_os_str() == ".Trashes");
    if !plain(&item.path) || !plain(from) || !in_trash {
        return Err(Blocked::Here("the history record does not look right".into()));
    }
    let now = match fs.stat(from) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(Blocked::Gone("no longer in the Trash".into())),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            return Err(Blocked::Here("cannot read the Trash: give your terminal Full Disk Access".into()));
        }
        Err(e) => return Err(Blocked::Here(format!("cannot read it in the Trash: {e}"))),
    };
    if item.trashed.id.is_none() || now.id != item.trashed.id {
        return Err(Blocked::Gone("the Trash now holds a different file with that name".into()));
    }
    match fs.stat(&item.path) {
        Ok(_) => Err(Blocked::Here("something is already there; it is not overwritten".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Blocked::Here(format!("cannot check the original place: {e}"))),
    }
}

fn items_of(run: &HistoryRun) -> Vec<UndoItem> {
    let mut items: Vec<UndoItem> = run
        .entries
        .iter()
        .filter_map(|e| {
            let trashed = e.trashed.clone()?;
            Some(UndoItem {
                id: item_id(&trashed.path),
                path: e.path.clone(),
                trashed,
                category: e.category.clone(),
                size: e.size,
                command: e.command.clone(),
                removed_at: e.at,
            })
        })
        .collect();
    items.sort_by_key(|i| i.path.components().count());
    items
}

/// Reads only.
pub fn plan_undo(fs: &dyn FileSystem, log: &dyn HistoryLog, opts: &UndoOptions) -> Result<UndoPlan, UndoError> {
    let runs = crate::app::history(log, usize::MAX)?.runs;
    let mut plan = UndoPlan::default();
    let mut taken = HashSet::new();
    let mut add = |plan: &mut UndoPlan, item: UndoItem, state: Result<(), Blocked>| match state {
        // A newer run wins when two removed the same path.
        Ok(()) if taken.insert(item.path.clone()) => plan.items.push(item),
        Ok(()) => plan.skipped.push(skip(&item, "a newer copy of this path is being restored".into())),
        Err(Blocked::Gone(why) | Blocked::Here(why)) => plan.skipped.push(skip(&item, why)),
    };

    if !opts.ids.is_empty() {
        let all: Vec<UndoItem> = runs.iter().flat_map(items_of).collect();
        let unknown: Vec<String> = opts.ids.iter().filter(|id| !all.iter().any(|i| &i.id == *id)).cloned().collect();
        if !unknown.is_empty() {
            return Err(UndoError::UnknownIds(unknown));
        }
        let mut wanted: Vec<&String> = opts.ids.iter().collect();
        wanted.sort();
        wanted.dedup();
        for id in wanted {
            // The Trash reuses names, so one id can have several records: take the one that is still there.
            let mut same = all.iter().filter(|i| &i.id == id).map(|i| (i, check(fs, i))).collect::<Vec<_>>();
            let best = same.iter().position(|(_, s)| !matches!(s, Err(Blocked::Gone(_)))).unwrap_or(0);
            let (item, state) = same.swap_remove(best);
            add(&mut plan, item.clone(), state);
        }
        plan.items.sort_by_key(|i| i.path.components().count());
        return Ok(plan);
    }

    let mut found = 0;
    for run in &runs {
        if found == opts.runs {
            break;
        }
        let checked: Vec<_> = items_of(run).into_iter().map(|i| (check(fs, &i), i)).collect();
        // Runs already restored or emptied from the Trash are passed over.
        if checked.iter().all(|(s, _)| matches!(s, Err(Blocked::Gone(_)))) {
            continue;
        }
        found += 1;
        for (state, item) in checked {
            add(&mut plan, item, state);
        }
    }
    Ok(plan)
}

fn skip(item: &UndoItem, reason: String) -> Skipped {
    Skipped { what: item.path.display().to_string(), reason }
}

/// Checks every item again right before moving it.
pub fn apply_undo(fs: &dyn FileSystem, restorer: &dyn Restorer, plan: &UndoPlan) -> Vec<UndoOutcome> {
    plan.items
        .iter()
        .map(|item| {
            let outcome = match check(fs, item) {
                Err(Blocked::Gone(why) | Blocked::Here(why)) => Outcome::Skipped(why),
                Ok(()) => match restorer.restore(&item.trashed.path, &item.path) {
                    Ok(()) => Outcome::Done(None),
                    Err(e) => Outcome::Failed(e.to_string()),
                },
            };
            UndoOutcome { item: item.clone(), outcome }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Disposal, FileId, HistoryEntry, Trashed};
    use crate::testing::{FakeFileSystem, FakeHistoryLog, FakeRestorer};
    use std::time::{Duration, UNIX_EPOCH};

    fn entry(at: u64, path: &str, trashed: Option<(&str, u64)>) -> HistoryEntry {
        HistoryEntry {
            at: UNIX_EPOCH + Duration::from_secs(at),
            command: "clean".into(),
            disposal: Disposal::Trash,
            category: "user-caches".into(),
            path: path.into(),
            size: 10,
            error: None,
            trashed: trashed.map(|(path, ino)| Trashed { path: path.into(), id: Some(FileId { dev: 1, ino }) }),
        }
    }

    /// A file system where each `(path, ino)` exists.
    fn disk(files: &[(&str, u64)]) -> FakeFileSystem {
        let mut fs = FakeFileSystem::new();
        for (path, ino) in files {
            fs.hardlink(path, path, 10, 1, *ino);
        }
        fs
    }

    fn log(entries: &[HistoryEntry]) -> FakeHistoryLog {
        let log = FakeHistoryLog::default();
        log.append(entries).unwrap();
        log
    }

    fn last() -> UndoOptions {
        UndoOptions { runs: 1, ids: Vec::new() }
    }

    fn reasons(plan: &UndoPlan) -> Vec<&str> {
        plan.skipped.iter().map(|s| s.reason.as_str()).collect()
    }

    #[test]
    fn restores_the_last_run_with_parents_first() {
        let fs = disk(&[("/h/.Trash/b", 2), ("/h/.Trash/a", 1), ("/h/.Trash/old", 3)]);
        let log = log(&[
            entry(1, "/h/old", Some(("/h/.Trash/old", 3))),
            entry(2, "/h/dir/sub/b", Some(("/h/.Trash/b", 2))),
            entry(2, "/h/dir", Some(("/h/.Trash/a", 1))),
        ]);
        let plan = plan_undo(&fs, &log, &last()).unwrap();
        assert_eq!(plan.items.len(), 2);
        let restorer = FakeRestorer::default();
        assert!(apply_undo(&fs, &restorer, &plan).iter().all(|o| o.outcome.is_done()));
        assert_eq!(restorer.restored()[0].1, Path::new("/h/dir"));
        assert_eq!(restorer.restored()[1].0, Path::new("/h/.Trash/b"));
    }

    #[test]
    fn never_overwrites() {
        let fs = disk(&[("/h/.Trash/a", 1), ("/h/a", 9)]);
        let plan = plan_undo(&fs, &log(&[entry(1, "/h/a", Some(("/h/.Trash/a", 1)))]), &last()).unwrap();
        assert!(plan.items.is_empty());
        assert!(reasons(&plan)[0].contains("already there"));
    }

    #[test]
    fn passes_over_runs_that_left_the_trash_or_have_no_record() {
        let fs = disk(&[("/h/.Trash/a", 1), ("/h/.Trash/reused", 50)]);
        let log = log(&[
            entry(1, "/h/a", Some(("/h/.Trash/a", 1))),
            entry(2, "/h/emptied", Some(("/h/.Trash/emptied", 2))),
            entry(3, "/h/reused", Some(("/h/.Trash/reused", 3))),
            entry(4, "/h/before-undo-existed", None),
        ]);
        let plan = plan_undo(&fs, &log, &last()).unwrap();
        assert_eq!(plan.items.iter().map(|i| i.path.clone()).collect::<Vec<_>>(), [Path::new("/h/a")]);
    }

    #[test]
    fn ids_reach_any_run_and_unknown_ones_are_an_error() {
        let fs = disk(&[("/h/.Trash/a", 1), ("/h/.Trash/b", 2)]);
        let log = log(&[entry(1, "/h/a", Some(("/h/.Trash/a", 1))), entry(2, "/h/b", Some(("/h/.Trash/b", 2)))]);
        let opts = UndoOptions { runs: 1, ids: vec![item_id(Path::new("/h/.Trash/a"))] };
        assert_eq!(plan_undo(&fs, &log, &opts).unwrap().items[0].path, Path::new("/h/a"));
        let bad = UndoOptions { runs: 1, ids: vec!["c-nope".into()] };
        assert!(matches!(plan_undo(&fs, &log, &bad), Err(UndoError::UnknownIds(_))));
    }

    #[test]
    fn refuses_a_source_outside_the_trash_and_a_dotdot_target() {
        let fs = disk(&[("/h/elsewhere", 1), ("/h/.Trash/b", 2)]);
        let log = log(&[
            entry(1, "/h/a", Some(("/h/elsewhere", 1))),
            entry(1, "/h/x/../b", Some(("/h/.Trash/b", 2))),
        ]);
        let plan = plan_undo(&fs, &log, &last()).unwrap();
        assert!(plan.items.is_empty());
        assert_eq!(plan.skipped.len(), 2);
    }
}
