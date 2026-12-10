//! `cmac tools`.

use cmac_core::domain::{Size, Tool, ToolsReport};
use comfy_table::{Attribute, Cell, CellAlignment};

use super::*;

pub fn tools_report(r: &ToolsReport, tools: &[&Tool]) {
    println!();
    if tools.is_empty() {
        println!(" No tools to show.");
    } else {
        let mut t = table();
        t.set_header(vec![
            header("TOTAL", CellAlignment::Right),
            header("SIZE", CellAlignment::Right),
            header("DATA", CellAlignment::Right),
            header("TOOL", CellAlignment::Left),
            header("VIA", CellAlignment::Left),
            header("VERSION", CellAlignment::Left),
            header("NOTE", CellAlignment::Left),
        ]);
        for tool in tools {
            let data = match tool.data.is_empty() {
                true => Cell::new(""),
                false => Cell::new(Size(tool.data_size)),
            };
            t.add_row(vec![
                size_cell(tool.size + tool.data_size),
                Cell::new(Size(tool.size)).set_alignment(CellAlignment::Right),
                data.set_alignment(CellAlignment::Right),
                Cell::new(&tool.name).add_attribute(Attribute::Bold),
                Cell::new(tool.via.as_str()),
                Cell::new(tool.version.as_deref().unwrap_or("-")),
                Cell::new(note(tool)).add_attribute(Attribute::Dim),
            ]);
        }
        println!("{t}");
        let size: u64 = tools.iter().map(|t| t.size).sum();
        let data: u64 = tools.iter().map(|t| t.data_size).sum();
        println!("\n {} tools · {} installed + {} of data", tools.len(), Size(size), Size(data));
        println!(" DATA = known config, history and cache folders in your home. Nothing was changed.");
    }
    for s in &r.skipped {
        println!(" ⚠ skipped {}: {}", s.what, s.reason);
    }
}

fn note(t: &Tool) -> String {
    if let Some(prefix) = &t.prefix {
        return format!("in {}", display_name(prefix));
    }
    if !t.needed_by.is_empty() {
        let more = t.needed_by.len().saturating_sub(3);
        let names = t.needed_by.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        return match more {
            0 => format!("needed by {names}"),
            n => format!("needed by {names} +{n}"),
        };
    }
    if t.requested { String::new() } else { "dependency".into() }
}
