//! `cmac history`.

use cmac_core::app::HistoryPrunePlan;
use cmac_core::domain::{Disposal, History, Size};
use std::time::SystemTime;

use super::*;

/// "just now", "5 min ago", "3 h ago", then days and months.
pub(super) fn since(t: SystemTime, now: SystemTime) -> String {
    match now.duration_since(t).map(|d| d.as_secs()).unwrap_or(0) {
        s if s < 60 => "just now".into(),
        s if s < 3_600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3_600),
        _ => ago(Some(t), now),
    }
}

pub fn history(h: &History, verbose: bool, filtered: bool, now: SystemTime) {
    println!();
    if h.runs.is_empty() {
        if filtered {
            println!(" No history matching the given filters.");
        } else {
            println!(" No history yet: nothing has been removed with --apply.");
        }
    }
    for r in &h.runs {
        let (n, size) = (r.removed(), r.removed_bytes());
        let how = match r.disposal {
            Disposal::Trash => "moved to the Trash",
            Disposal::Permanent => "deleted for good",
        };
        println!(" {} · {} · {n} {how} ({size})", since(r.at, now), r.command);
        let shown = if verbose { r.entries.len() } else { r.entries.len().min(5) };
        for e in &r.entries[..shown] {
            // A prune task is named by what it did, not by where.
            let what = if r.command == "prune" { e.category.clone() } else { display_name(&e.path) };
            match &e.error {
                None => println!("   {}  {what}", Size(e.size)),
                Some(why) => println!("   failed  {what}: {why}"),
            }
        }
        if shown < r.entries.len() {
            println!("   ... and {} more (--verbose lists them)", r.entries.len() - shown);
        }
        println!();
    }
    if h.unreadable > 0 {
        println!(" {} unreadable records in the history file were ignored.", h.unreadable);
    }
}

pub fn history_prune(plan: &HistoryPrunePlan, applied: bool, has_policy: bool) {
    println!();
    if !plan.has_changes() {
        if !has_policy {
            println!(
                " Nothing to prune ({} run(s), {} entry(s)). Pass --older-than-days or --keep, or set history_max_days / history_max_runs in config.toml.",
                plan.total_runs, plan.total_entries
            );
        } else {
            println!(
                " Nothing to prune: all {} run(s) ({} entry(s)) are within the retention policy.",
                plan.total_runs, plan.total_entries
            );
        }
        return;
    }

    let verb = if applied { "Pruned" } else { "Would prune" };
    let mut parts = Vec::new();
    if plan.remove_runs > 0 {
        parts.push(format!("{} run(s) ({} entry(s))", plan.remove_runs, plan.remove_entries));
    }
    if plan.unreadable > 0 {
        parts.push(format!("{} unreadable line(s)", plan.unreadable));
    }
    println!(
        " {verb} {}; keeping {} run(s) ({} entry(s)).",
        parts.join(" and "),
        plan.keep_runs,
        plan.keep_entries
    );
    if !applied {
        println!("\n Dry run: nothing was changed. Re-run with --apply to rewrite the history log.");
    }
}
