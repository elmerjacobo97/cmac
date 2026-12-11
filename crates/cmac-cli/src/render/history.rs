//! `cmac history`.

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

pub fn history(h: &History, verbose: bool, now: SystemTime) {
    println!();
    if h.runs.is_empty() {
        println!(" No history yet: nothing has been removed with --apply.");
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
