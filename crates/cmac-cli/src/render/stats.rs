//! `cmac stats`.

use cmac_core::domain::{CategoryStat, Risk, Size, StatsReport};
use comfy_table::{Attribute, Cell, CellAlignment, Color};

use super::*;

pub fn stats_report(r: &StatsReport, min_bytes: u64, verbose: bool) {
    let shown: Vec<&CategoryStat> = r.categories.iter().filter(|c| c.total >= min_bytes).collect();
    println!();
    if shown.is_empty() {
        println!(" Nothing found to report.");
    } else {
        let max = shown.iter().map(|c| c.total).max().unwrap_or(1).max(1);
        let mut t = table();
        t.set_header(vec![
            header("SIZE", CellAlignment::Right),
            header("USAGE", CellAlignment::Left),
            header("RISK", CellAlignment::Left),
            header("CATEGORY", CellAlignment::Left),
            header("ID", CellAlignment::Left),
        ]);
        for c in &shown {
            let color = risk_color(c.category.risk);
            let mut name = c.category.name.to_string();
            if let (Some(old), Some(days)) = (c.old_bytes, c.old_after_days) {
                name.push_str(&format!("\n{} older than {days} days", Size(old)));
            }
            t.add_row(vec![
                size_cell(c.total),
                Cell::new(bar(c.total as f64 / max as f64)).fg(color),
                Cell::new(format!("● {}", c.category.risk.as_str())).fg(color),
                Cell::new(name).add_attribute(Attribute::Bold),
                Cell::new(c.category.id).add_attribute(Attribute::Dim),
            ]);
            if verbose {
                for p in &c.paths {
                    t.add_row(vec![
                        Cell::new(Size(p.size)).set_alignment(CellAlignment::Right).add_attribute(Attribute::Dim),
                        Cell::new(""),
                        Cell::new(""),
                        Cell::new(format!("└ {}", p.path.display())).add_attribute(Attribute::Dim),
                        Cell::new(""),
                    ]);
                }
            }
        }
        println!("{t}");
    }

    let safe = r.total_for(Risk::Safe);
    let review = r.total_for(Risk::Review);
    let mut s = table();
    s.add_row(vec![
        Cell::new("● Safe to clean").fg(Color::Green).add_attribute(Attribute::Bold),
        size_cell(safe),
    ]);
    s.add_row(vec![
        Cell::new("● Needs review").fg(Color::Yellow).add_attribute(Attribute::Bold),
        size_cell(review),
    ]);
    s.add_row(vec![
        Cell::new("Total reclaimable").add_attribute(Attribute::Bold),
        size_cell(safe + review),
    ]);
    println!("\n{s}");
    println!(" safe = regenerates on its own   review = may hold files you care about");
    print_issues(&r.issues);
}
