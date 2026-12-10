//! `cmac scan`.

use cmac_core::domain::{Node, NodeKind, ScanReport, Size};
use comfy_table::{Attribute, Cell, CellAlignment, Color, Table};

use super::*;

pub fn scan_report(r: &ScanReport, top: usize, show_empty: bool) {
    println!(
        "\n {}  {}  {}",
        r.root.path.display(),
        Size(r.total_size),
        format!("({} files, {} folders)", r.files, r.dirs)
    );
    println!();

    let mut t = table();
    t.set_header(vec![
        header("SIZE", CellAlignment::Right),
        header("%", CellAlignment::Right),
        header("USAGE", CellAlignment::Left),
        header("NAME", CellAlignment::Left),
    ]);
    add_rows(&mut t, &r.root, r.total_size, 0, true, show_empty);
    println!("{t}");

    if top > 0 && !r.largest_files.is_empty() {
        println!("\n Largest files");
        let mut t = table();
        t.set_header(vec![header("SIZE", CellAlignment::Right), header("PATH", CellAlignment::Left)]);
        for f in &r.largest_files {
            t.add_row(vec![size_cell(f.size), Cell::new(f.path.display())]);
        }
        println!("{t}");
    }

    print_issues(&r.issues);
}

pub(super) fn add_rows(t: &mut Table, n: &Node, total: u64, level: usize, is_root: bool, show_empty: bool) {
    if !is_root && (n.size > 0 || show_empty) {
        let fraction = if total == 0 { 0.0 } else { n.size as f64 / total as f64 };
        let name = n.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let indent = "  ".repeat(level - 1);
        let name_cell = match n.kind {
            NodeKind::Dir => Cell::new(format!("{indent}{name}/")).fg(Color::Blue).add_attribute(Attribute::Bold),
            NodeKind::Symlink => Cell::new(format!("{indent}{name}@")).fg(Color::Magenta),
            _ => Cell::new(format!("{indent}{name}")),
        };
        let bar_color = match fraction {
            f if f >= 0.40 => Color::Red,
            f if f >= 0.15 => Color::Yellow,
            _ => Color::Cyan,
        };
        t.add_row(vec![
            size_cell(n.size),
            Cell::new(format!("{:.1}%", fraction * 100.0)).set_alignment(CellAlignment::Right),
            Cell::new(bar(fraction)).fg(bar_color),
            name_cell,
        ]);
    }
    for c in &n.children {
        add_rows(t, c, total, level + 1, false, show_empty);
    }
}
