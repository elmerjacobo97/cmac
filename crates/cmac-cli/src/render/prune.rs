//! The plan of `cmac prune`.

use cmac_core::domain::CleanPlan;
use cmac_core::rules::prune::task_for;
use comfy_table::{Attribute, Cell, CellAlignment};

use super::*;

pub fn prune_plan(plan: &CleanPlan) {
    println!();
    if plan.items.is_empty() {
        println!(" Nothing to prune.");
    } else {
        let mut t = table();
        t.set_header(vec![
            header("UP TO", CellAlignment::Right),
            header("ID", CellAlignment::Left),
            header("RISK", CellAlignment::Left),
            header("RUNS", CellAlignment::Left),
        ]);
        for i in &plan.items {
            let size = match i.size {
                0 => Cell::new("?").set_alignment(CellAlignment::Right),
                n => size_cell(n),
            };
            t.add_row(vec![
                size,
                Cell::new(&i.id).add_attribute(Attribute::Bold),
                Cell::new(format!("● {}", i.category.risk.as_str())).fg(risk_color(i.category.risk)),
                Cell::new(task_for(&i.id).map(|t| t.command.join(" ")).unwrap_or_default()),
            ]);
        }
        println!("{t}");
        for i in &plan.items {
            let place = match i.id.as_str() {
                "pnpm-store" => format!(" Store: {}.", display_name(&i.path)),
                _ => String::new(),
            };
            println!(" {}: {}. {}{place}", i.id, i.category.name, i.category.hint);
        }
        // The estimates overlap (untagged images are also unused ones), so no total.
        println!("\n Sizes are each program's own estimate (\"?\": it cannot say). None of this goes to the Trash.");
    }
    for s in &plan.skipped {
        println!(" ⚠ skipped {}: {}", s.what, s.reason);
    }
}
