//! `cmac undo`.

use cmac_core::domain::{Outcome, Size, UndoOutcome, UndoPlan};
use std::path::Path;
use std::time::SystemTime;

use super::*;

pub fn undo_plan(plan: &UndoPlan, verbose: bool, now: SystemTime) {
    println!();
    if plan.items.is_empty() {
        println!(" Nothing to put back.");
        if plan.skipped.is_empty() {
            println!(" Only items moved to the Trash by cmac 0.6.0 or later can be restored, until the Trash is emptied.");
        }
    } else {
        let limit = if verbose { plan.items.len() } else { 15 };
        let mut t = table();
        t.set_header(vec![
            header("SIZE", CellAlignment::Right),
            header("ID", CellAlignment::Left),
            header("REMOVED", CellAlignment::Left),
            header("GOES BACK TO", CellAlignment::Left),
        ]);
        for i in plan.items.iter().take(limit) {
            t.add_row(vec![
                size_cell(i.size),
                Cell::new(&i.id).add_attribute(Attribute::Dim),
                Cell::new(format!("{} by {}", since(i.removed_at, now), i.command)),
                Cell::new(display_name(&i.path)),
            ]);
        }
        println!("{t}");
        if plan.items.len() > limit {
            println!(" ... and {} more (use -v or --json to list them all)", plan.items.len() - limit);
        }
        println!(" {} items, {}", plan.items.len(), Size(plan.total()));
    }
    let shown = if verbose { plan.skipped.len() } else { plan.skipped.len().min(10) };
    for s in &plan.skipped[..shown] {
        println!(" ⚠ skipped {}: {}", display_name(Path::new(&s.what)), s.reason);
    }
    if shown < plan.skipped.len() {
        println!(" ... and {} more skipped (-v lists them)", plan.skipped.len() - shown);
    }
}

pub fn undo_report(results: &[UndoOutcome]) {
    let done = results.iter().filter(|o| o.outcome.is_done()).count();
    println!("\n ✔ Put {done} items back.");
    for o in results {
        if let Outcome::Skipped(why) | Outcome::Failed(why) = &o.outcome {
            println!(" ⚠ not restored {}: {why}", display_name(&o.item.path));
        }
    }
}
