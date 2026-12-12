//! What cmac has removed. Frontends call `record_history` after every apply.

use crate::domain::{CleanReport, Disposal, History, HistoryEntry, HistoryRun, Outcome};
use crate::ports::HistoryLog;
use crate::rules::tools::PACKAGE;
use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SECS_PER_DAY: u64 = 86_400;

/// Filters applied when reading history runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    /// Restrict to these command names (case-insensitive exact match). Empty = all commands.
    pub commands: Vec<String>,
    /// Only include runs at or after this instant.
    pub since: Option<SystemTime>,
}

impl HistoryFilter {
    pub fn is_active(&self) -> bool {
        !self.commands.is_empty() || self.since.is_some()
    }

    fn matches(&self, run: &HistoryRun) -> bool {
        if !self.commands.is_empty()
            && !self.commands.iter().any(|c| c.eq_ignore_ascii_case(&run.command))
        {
            return false;
        }
        if let Some(since) = self.since
            && run.at < since
        {
            return false;
        }
        true
    }
}

/// Retention rules for pruning `history.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPruneOptions {
    /// Drop runs strictly older than this many days relative to `now`.
    pub older_than_days: Option<u64>,
    /// Keep at most this many newest runs.
    pub keep_runs: Option<usize>,
    pub now: SystemTime,
}

impl Default for HistoryPruneOptions {
    fn default() -> Self {
        Self { older_than_days: None, keep_runs: None, now: SystemTime::now() }
    }
}

/// Preview of what pruning `history.jsonl` would keep and drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPrunePlan {
    pub total_runs: usize,
    pub total_entries: usize,
    pub keep_runs: usize,
    pub keep_entries: usize,
    pub remove_runs: usize,
    pub remove_entries: usize,
    pub unreadable: usize,
    /// Entries to keep, oldest first (ready for `HistoryLog::replace`).
    pub kept: Vec<HistoryEntry>,
}

impl HistoryPrunePlan {
    pub fn has_changes(&self) -> bool {
        self.remove_entries > 0 || self.unreadable > 0
    }
}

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
    history_filtered(log, limit, &HistoryFilter::default())
}

/// The last `limit` runs matching `filter`, newest first.
pub fn history_filtered(log: &dyn HistoryLog, limit: usize, filter: &HistoryFilter) -> io::Result<History> {
    let read = log.read()?;
    let mut runs = group_runs(read.entries);
    if filter.is_active() {
        runs.retain(|r| filter.matches(r));
    }
    runs.reverse();
    runs.truncate(limit);
    Ok(History { runs, unreadable: read.unreadable })
}

/// Plans which runs and entries to keep when pruning the history log.
/// When both `older_than_days` and `keep_runs` are set, a run must satisfy both to be kept.
pub fn plan_history_prune(log: &dyn HistoryLog, opts: &HistoryPruneOptions) -> io::Result<HistoryPrunePlan> {
    let read = log.read()?;
    let total_entries = read.entries.len();
    let runs = group_runs(read.entries);
    let total_runs = runs.len();

    let cutoff = opts
        .older_than_days
        .map(|days| opts.now.checked_sub(Duration::from_secs(days.saturating_mul(SECS_PER_DAY))).unwrap_or(UNIX_EPOCH));

    // Filter by age first, preserving oldest-first order.
    let mut kept_runs: Vec<HistoryRun> = match cutoff {
        Some(limit) => runs.into_iter().filter(|r| r.at >= limit).collect(),
        None => runs,
    };

    // Then cap to the newest `keep_runs`.
    if let Some(max_runs) = opts.keep_runs
        && kept_runs.len() > max_runs
    {
        let drop_n = kept_runs.len() - max_runs;
        kept_runs.drain(..drop_n);
    }

    let keep_runs = kept_runs.len();
    let kept: Vec<HistoryEntry> = kept_runs.into_iter().flat_map(|r| r.entries).collect();
    let keep_entries = kept.len();

    Ok(HistoryPrunePlan {
        total_runs,
        total_entries,
        keep_runs,
        keep_entries,
        remove_runs: total_runs.saturating_sub(keep_runs),
        remove_entries: total_entries.saturating_sub(keep_entries),
        unreadable: read.unreadable,
        kept,
    })
}

/// Applies a previously computed prune plan. Does nothing if there are no changes.
pub fn apply_history_prune(log: &dyn HistoryLog, plan: &HistoryPrunePlan) -> io::Result<()> {
    if !plan.has_changes() {
        return Ok(());
    }
    log.replace(&plan.kept)
}

/// Applies automatic retention policy (if configured). Returns how many entries/corrupted lines were dropped.
pub fn rotate_history(
    log: &dyn HistoryLog,
    max_days: Option<u64>,
    max_runs: Option<usize>,
    now: SystemTime,
) -> io::Result<usize> {
    if max_days.is_none() && max_runs.is_none() {
        return Ok(0);
    }
    let plan = plan_history_prune(log, &HistoryPruneOptions { older_than_days: max_days, keep_runs: max_runs, now })?;
    let dropped = plan.remove_entries + plan.unreadable;
    apply_history_prune(log, &plan)?;
    Ok(dropped)
}

/// Parses `--since` as a relative duration (`30m`, `24h`, `7d`, `2w`) or an ISO date (`YYYY-MM-DD`, 00:00:00 UTC).
pub fn parse_since(spec: &str, now: SystemTime) -> Result<SystemTime, String> {
    let s = spec.trim();
    if s.is_empty() {
        return Err("empty --since value; expected a duration like 7d, 24h, 2w or a date like YYYY-MM-DD".into());
    }

    if let Some(t) = parse_iso_date(s) {
        return Ok(t);
    }

    if let Some(unit) = s.chars().last()
        && unit.is_ascii_alphabetic()
    {
        let num_str = &s[..s.len() - unit.len_utf8()];
        if !num_str.is_empty() && num_str.chars().all(|c| c.is_ascii_digit()) {
            let value: u64 = num_str.parse().map_err(|_| format!("invalid duration `{s}`"))?;
            let mult: u64 = match unit.to_ascii_lowercase() {
                'm' => 60,
                'h' => 3_600,
                'd' => SECS_PER_DAY,
                'w' => 7 * SECS_PER_DAY,
                _ => {
                    return Err(format!(
                        "invalid --since `{s}`: expected a duration (m, h, d, w) like 7d or a date like YYYY-MM-DD"
                    ));
                }
            };
            let delta = Duration::from_secs(value.saturating_mul(mult));
            return Ok(now.checked_sub(delta).unwrap_or(UNIX_EPOCH));
        }
    }

    Err(format!(
        "invalid --since `{s}`: expected a duration like 7d, 24h, 2w or a date like YYYY-MM-DD"
    ))
}

fn group_runs(entries: Vec<HistoryEntry>) -> Vec<HistoryRun> {
    let mut runs: Vec<HistoryRun> = Vec::new();
    for e in entries {
        match runs.last_mut() {
            Some(r) if r.at == e.at && r.command == e.command && r.disposal == e.disposal => r.entries.push(e),
            _ => runs.push(HistoryRun { at: e.at, command: e.command.clone(), disposal: e.disposal, entries: vec![e] }),
        }
    }
    runs
}

fn parse_iso_date(s: &str) -> Option<SystemTime> {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: i64 = s[5..7].parse().ok()?;
    let d: i64 = s[8..10].parse().ok()?;
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    let max_day = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if d > max_day {
        return None;
    }
    let days = days_from_civil(y, m, d);
    u64::try_from(days).ok().map(|days| UNIX_EPOCH + Duration::from_secs(days * SECS_PER_DAY))
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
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

    fn day(n: u64) -> SystemTime {
        at(n * SECS_PER_DAY)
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

    #[test]
    fn filters_by_command_and_since_before_limit() {
        let log = FakeHistoryLog::default();
        for (cmd, d) in [("clean", 1), ("dupes", 2), ("clean", 5), ("prune", 8), ("clean", 10), ("dupes", 12)] {
            record_history(&log, cmd, &report(&[("/a", Outcome::Done(None))]), day(d)).unwrap();
        }

        // Limit applies AFTER filtering, so asking for 2 `clean` runs skips newer `dupes`/`prune`.
        let only_clean = history_filtered(&log, 2, &HistoryFilter { commands: vec!["CLEAN".into()], since: None }).unwrap();
        assert_eq!(only_clean.runs.len(), 2);
        assert_eq!(only_clean.runs[0].at, day(10));
        assert_eq!(only_clean.runs[1].at, day(5));

        // Combined command + since filter.
        let recent = history_filtered(
            &log,
            10,
            &HistoryFilter { commands: vec!["clean".into(), "prune".into()], since: Some(day(8)) },
        )
        .unwrap();
        assert_eq!(recent.runs.iter().map(|r| r.command.as_str()).collect::<Vec<_>>(), ["clean", "prune"]);
    }

    #[test]
    fn parses_since_durations_and_iso_dates() {
        let now = day(100);
        assert_eq!(parse_since("30m", now).unwrap(), now - Duration::from_secs(1_800));
        assert_eq!(parse_since("24H", now).unwrap(), day(99));
        assert_eq!(parse_since("7d", now).unwrap(), day(93));
        assert_eq!(parse_since("2w", now).unwrap(), day(86));
        assert_eq!(parse_since("1970-01-01", now).unwrap(), UNIX_EPOCH);
        assert_eq!(parse_since("2024-02-29", now).unwrap(), UNIX_EPOCH + Duration::from_secs(19_782 * SECS_PER_DAY));

        for bad in ["", "7x", "-5d", "2023-02-29", "2026-13-01", "2026-04-31", "1969-12-31", "yesterday"] {
            assert!(parse_since(bad, now).is_err(), "expected error for `{bad}`");
        }
    }

    #[test]
    fn prunes_by_age_count_both_and_compacts_unreadable() {
        let log = FakeHistoryLog::default();
        for (cmd, d) in [("clean", 1), ("dupes", 50), ("large", 90), ("prune", 95), ("clean", 100)] {
            record_history(&log, cmd, &report(&[("/a", Outcome::Done(None)), ("/b", Outcome::Done(None))]), day(d)).unwrap();
        }
        log.set_unreadable(2);

        // Age only: keep >= day(70) -> 3 runs (90, 95, 100).
        let by_age = plan_history_prune(&log, &HistoryPruneOptions { older_than_days: Some(30), keep_runs: None, now: day(100) }).unwrap();
        assert_eq!((by_age.total_runs, by_age.keep_runs, by_age.remove_runs), (5, 3, 2));
        assert_eq!((by_age.total_entries, by_age.keep_entries, by_age.remove_entries, by_age.unreadable), (10, 6, 4, 2));
        assert!(by_age.has_changes());

        // Both age AND keep_runs: age leaves 3, keep_runs=2 leaves 2 newest (95, 100).
        let both = plan_history_prune(&log, &HistoryPruneOptions { older_than_days: Some(30), keep_runs: Some(2), now: day(100) }).unwrap();
        assert_eq!((both.keep_runs, both.remove_runs), (2, 3));
        assert_eq!(both.kept.first().unwrap().at, day(95));
        assert_eq!(both.kept.last().unwrap().at, day(100));

        apply_history_prune(&log, &both).unwrap();
        let after = history(&log, 10).unwrap();
        assert_eq!(after.unreadable, 0);
        assert_eq!(after.runs.iter().map(|r| r.at).collect::<Vec<_>>(), [day(100), day(95)]);
    }

    #[test]
    fn rotate_history_is_noop_when_unconfigured_and_prunes_when_set() {
        let log = FakeHistoryLog::default();
        for d in [1, 2, 3, 4] {
            record_history(&log, "clean", &report(&[("/a", Outcome::Done(None))]), day(d)).unwrap();
        }
        assert_eq!(rotate_history(&log, None, None, day(10)).unwrap(), 0);
        assert_eq!(history(&log, 10).unwrap().runs.len(), 4);

        assert_eq!(rotate_history(&log, None, Some(2), day(10)).unwrap(), 2);
        let remaining = history(&log, 10).unwrap();
        assert_eq!(remaining.runs.iter().map(|r| r.at).collect::<Vec<_>>(), [day(4), day(3)]);
    }
}
