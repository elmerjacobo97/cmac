//! What cmac has removed. Frontends call `record_history` after every apply.

use crate::domain::{CleanReport, Disposal, History, HistoryEntry, HistoryRun, Outcome};
use crate::ports::HistoryLog;
use crate::rules::tools::PACKAGE;
use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Records what was removed or failed. Skipped items were not touched, so they are left out.
pub fn record_history(log: &dyn HistoryLog, command: &str, report: &CleanReport, now: SystemTime) -> io::Result<()> {
    // Whole seconds: that is what the log keeps.
    let at = UNIX_EPOCH + Duration::from_secs(now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    let entries: Vec<HistoryEntry> = report
        .outcomes
        .iter()
        .filter_map(|o| {
            let (error, trashed) = match &o.outcome {
                Outcome::Done(trashed) => (None, trashed.clone()),
                Outcome::Failed(why) => (Some(why.clone()), None),
                Outcome::Skipped(_) => return None,
            };
            Some(HistoryEntry {
                at,
                command: command.to_string(),
                // A package manager's uninstall never goes through the Trash.
                disposal: if o.item.category.id == PACKAGE.id { Disposal::Permanent } else { report.disposal },
                category: o.item.category.id.to_string(),
                path: o.item.path.clone(),
                size: o.item.size,
                error,
                trashed,
            })
        })
        .collect();
    if entries.is_empty() {
        return Ok(());
    }
    log.append(&entries)
}

/// The last `limit` runs, newest first.
pub fn history(log: &dyn HistoryLog, limit: usize) -> io::Result<History> {
    let read = log.read()?;
    let mut runs: Vec<HistoryRun> = Vec::new();
    for e in read.entries {
        match runs.last_mut() {
            Some(r) if r.at == e.at && r.command == e.command && r.disposal == e.disposal => r.entries.push(e),
            _ => runs.push(HistoryRun { at: e.at, command: e.command.clone(), disposal: e.disposal, entries: vec![e] }),
        }
    }
    runs.reverse();
    runs.truncate(limit);
    Ok(History { runs, unreadable: read.unreadable })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ItemOutcome, NodeKind, PlanItem};
    use crate::rules::CATALOG;
    use crate::testing::FakeHistoryLog;

    fn report(outcomes: &[(&str, Outcome)]) -> CleanReport {
        let outcomes = outcomes
            .iter()
            .map(|(path, outcome)| ItemOutcome {
                item: PlanItem { id: "c-1".into(), category: CATALOG[0].category, path: path.into(), size: 10, kind: NodeKind::Dir },
                outcome: outcome.clone(),
            })
            .collect();
        CleanReport { disposal: Disposal::Trash, outcomes }
    }

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn records_removed_and_failed_but_not_skipped() {
        let log = FakeHistoryLog::default();
        let r = report(&[("/a", Outcome::Done(None)), ("/b", Outcome::Skipped("in use".into())), ("/c", Outcome::Failed("denied".into()))]);
        record_history(&log, "clean", &r, at(100)).unwrap();
        let h = history(&log, 10).unwrap();
        assert_eq!(h.runs.len(), 1);
        assert_eq!(h.runs[0].entries.len(), 2);
        assert_eq!(h.runs[0].removed(), 1);
        assert_eq!(h.runs[0].removed_bytes().0, 10);
        assert_eq!(h.runs[0].entries[1].error.as_deref(), Some("denied"));
    }

    #[test]
    fn runs_are_newest_first_and_limited() {
        let log = FakeHistoryLog::default();
        for (cmd, t) in [("clean", 1), ("large", 2), ("dupes", 3)] {
            record_history(&log, cmd, &report(&[("/a", Outcome::Done(None)), ("/b", Outcome::Done(None))]), at(t)).unwrap();
        }
        let h = history(&log, 2).unwrap();
        assert_eq!(h.runs.iter().map(|r| r.command.as_str()).collect::<Vec<_>>(), ["dupes", "large"]);
        assert_eq!(h.runs[0].entries.len(), 2);
    }

    #[test]
    fn nothing_removed_writes_nothing() {
        let log = FakeHistoryLog::default();
        record_history(&log, "clean", &report(&[("/a", Outcome::Skipped("x".into()))]), at(1)).unwrap();
        assert!(history(&log, 10).unwrap().runs.is_empty());
    }
}
