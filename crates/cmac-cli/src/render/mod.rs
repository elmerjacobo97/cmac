//! Terminal output. Nothing here decides anything.

mod progress;
mod scan;
mod stats;
mod status;
mod plan;
mod prune;
mod apps;
mod agents;
mod doctor;
mod history;
mod tools;
mod undo;

pub use agents::*;
pub use apps::*;
pub use doctor::*;
pub use history::*;
use history::since;
pub use plan::*;
pub use prune::*;
pub use progress::*;
pub use scan::*;
pub use stats::*;
pub use status::*;
pub use tools::*;
pub use undo::*;

use cmac_core::domain::{Risk, ScanIssue, Size};
use comfy_table::presets::UTF8_FULL_CONDENSED;
use comfy_table::{Attribute, Cell, CellAlignment, Color, ContentArrangement, Table};
use std::path::Path;

const BAR_WIDTH: usize = 14;

/// Rounded-border table, adapted to the terminal width.
fn table() -> Table {
    let mut t = Table::new();
    t.load_style(UTF8_FULL_CONDENSED.with_rounded_corners())
        .set_content_arrangement(ContentArrangement::Dynamic);
    t
}

fn header(label: &str, align: CellAlignment) -> Cell {
    Cell::new(label).add_attribute(Attribute::Bold).fg(Color::Cyan).set_alignment(align)
}

/// Hotter colors for bigger sizes so the eye lands on what matters.
fn size_color(bytes: u64) -> Color {
    match bytes {
        b if b >= 10_000_000_000 => Color::Red,
        b if b >= 1_000_000_000 => Color::Yellow,
        b if b >= 100_000_000 => Color::Green,
        _ => Color::Grey,
    }
}

fn risk_color(risk: Risk) -> Color {
    match risk {
        Risk::Safe => Color::Green,
        Risk::Review => Color::Yellow,
        Risk::Dangerous => Color::Red,
    }
}

fn size_cell(bytes: u64) -> Cell {
    Cell::new(Size(bytes))
        .add_attribute(Attribute::Bold)
        .fg(size_color(bytes))
        .set_alignment(CellAlignment::Right)
}

/// `████░░░░░░░░░░` filled proportionally to `fraction` (0.0..=1.0).
fn bar(fraction: f64) -> String {
    let filled = ((fraction.clamp(0.0, 1.0) * BAR_WIDTH as f64).round() as usize).min(BAR_WIDTH);
    let filled = if fraction > 0.0 { filled.max(1) } else { 0 };
    format!("{}{}", "█".repeat(filled), "░".repeat(BAR_WIDTH - filled))
}

pub fn print_issues(issues: &[ScanIssue]) {
    const SHOWN: usize = 5;
    let (denied, other): (Vec<_>, Vec<_>) = issues.iter().partition(|i| i.permission_denied);

    if !denied.is_empty() {
        let mut t = table();
        t.set_header(vec![Cell::new(format!("⚠ {} paths skipped: permission denied", denied.len()))
            .fg(Color::Yellow)
            .add_attribute(Attribute::Bold)]);
        for i in denied.iter().take(SHOWN) {
            t.add_row(vec![i.path.display().to_string()]);
        }
        if denied.len() > SHOWN {
            t.add_row(vec![format!("... and {} more", denied.len() - SHOWN)]);
        }
        t.add_row(vec![
            "Sizes may be underreported. Grant your terminal access in System Settings > \
             Privacy & Security > Full Disk Access, then restart it. Run `cmac doctor` for a full permissions check."
                .to_string(),
        ]);
        println!("\n{t}");
    }
    if !other.is_empty() {
        let mut t = table();
        t.set_header(vec![Cell::new(format!("⚠ {} paths skipped: read errors", other.len()))
            .fg(Color::Yellow)
            .add_attribute(Attribute::Bold)]);
        for i in other.iter().take(SHOWN) {
            t.add_row(vec![format!("{}: {}", i.path.display(), i.message)]);
        }
        if other.len() > SHOWN {
            t.add_row(vec![format!("... and {} more", other.len() - SHOWN)]);
        }
        println!("\n{t}");
    }
}

pub fn display_name(path: &Path) -> String {
    path.to_string_lossy().replace(&std::env::var("HOME").unwrap_or_default(), "~")
}
