use cmac_core::domain::{CategoryStat, Node, NodeKind, Risk, ScanIssue, ScanReport, Size, StatsReport};
use cmac_core::ports::ProgressSink;
use comfy_table::{Cell, CellAlignment, Table, presets::NOTHING};
use indicatif::{ProgressBar, ProgressStyle};
use std::path::Path;
use std::time::Duration;

pub struct Spinner(ProgressBar);

impl Spinner {
    pub fn new() -> Self {
        let pb = ProgressBar::new_spinner();
        pb.set_style(ProgressStyle::with_template("{spinner} {pos} folders · {msg}").unwrap());
        pb.enable_steady_tick(Duration::from_millis(100));
        Self(pb)
    }

    pub fn finish(&self) {
        self.0.finish_and_clear();
    }
}

impl ProgressSink for Spinner {
    fn on_dir_scanned(&self, dirs: u64, current: &Path) {
        self.0.set_position(dirs);
        // Evita reconstruir el mensaje en cada directorio.
        if dirs % 64 == 0 {
            self.0.set_message(current.display().to_string());
        }
    }
}

pub fn scan_report(r: &ScanReport, top: usize, show_empty: bool) {
    println!(
        "{}  {}  ({} files, {} folders)\n",
        r.root.path.display(),
        Size(r.total_size),
        r.files,
        r.dirs
    );

    let mut table = Table::new();
    table.load_style(NOTHING);
    add_rows(&mut table, &r.root, r.total_size, 0, true, show_empty);
    println!("{table}");

    if top > 0 && !r.largest_files.is_empty() {
        println!("\nLargest files:");
        let mut t = Table::new();
        t.load_style(NOTHING);
        for f in &r.largest_files {
            t.add_row(vec![
                Cell::new(Size(f.size)).set_alignment(CellAlignment::Right),
                Cell::new(f.path.display()),
            ]);
        }
        println!("{t}");
    }

    print_issues(&r.issues);
}

fn print_issues(issues: &[ScanIssue]) {
    const SHOWN: usize = 5;
    let (denied, other): (Vec<_>, Vec<_>) = issues.iter().partition(|i| i.permission_denied);

    if !denied.is_empty() {
        println!("\n{} paths skipped: permission denied", denied.len());
        for i in denied.iter().take(SHOWN) {
            println!("  {}", i.path.display());
        }
        if denied.len() > SHOWN {
            println!("  ... and {} more", denied.len() - SHOWN);
        }
        println!(
            "Sizes may be underreported. To include these paths, grant your terminal access in\n\
             System Settings > Privacy & Security > Full Disk Access, then restart it."
        );
    }
    if !other.is_empty() {
        println!("\n{} paths skipped: read errors", other.len());
        for i in other.iter().take(SHOWN) {
            println!("  {}: {}", i.path.display(), i.message);
        }
        if other.len() > SHOWN {
            println!("  ... and {} more", other.len() - SHOWN);
        }
    }
}

fn add_rows(t: &mut Table, n: &Node, total: u64, level: usize, is_root: bool, show_empty: bool) {
    if !is_root && (n.size > 0 || show_empty) {
        let pct = if total == 0 { 0.0 } else { n.size as f64 * 100.0 / total as f64 };
        let name = n.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let suffix = match n.kind {
            NodeKind::Dir => "/",
            NodeKind::Symlink => "@",
            _ => "",
        };
        let bar = "█".repeat((pct / 5.0).round() as usize);
        t.add_row(vec![
            Cell::new(Size(n.size)).set_alignment(CellAlignment::Right),
            Cell::new(format!("{pct:4.1}%")).set_alignment(CellAlignment::Right),
            Cell::new(bar),
            Cell::new(format!("{}{name}{suffix}", "  ".repeat(level - 1))),
        ]);
    }
    for c in &n.children {
        add_rows(t, c, total, level + 1, false, show_empty);
    }
}

pub fn stats_report(r: &StatsReport, min_bytes: u64, verbose: bool) {
    let shown: Vec<&CategoryStat> = r.categories.iter().filter(|c| c.total >= min_bytes).collect();
    if shown.is_empty() {
        println!("Nothing found to report.");
    } else {
        let mut t = Table::new();
        t.load_style(NOTHING);
        t.set_header(vec![
            Cell::new("SIZE").set_alignment(CellAlignment::Right),
            Cell::new("RISK"),
            Cell::new("CATEGORY"),
            Cell::new("ID"),
        ]);
        for c in &shown {
            let mut name = c.category.name.to_string();
            if let (Some(old), Some(days)) = (c.old_bytes, c.old_after_days) {
                name.push_str(&format!("  ({} older than {days} days)", Size(old)));
            }
            t.add_row(vec![
                Cell::new(Size(c.total)).set_alignment(CellAlignment::Right),
                Cell::new(c.category.risk.as_str()),
                Cell::new(name),
                Cell::new(c.category.id),
            ]);
            if verbose {
                for p in &c.paths {
                    t.add_row(vec![
                        Cell::new(Size(p.size)).set_alignment(CellAlignment::Right),
                        Cell::new(""),
                        Cell::new(format!("  {}", p.path.display())),
                        Cell::new(""),
                    ]);
                }
            }
        }
        println!("{t}");
    }

    println!(
        "\nSafe to clean: {}   Needs review: {}",
        Size(r.total_for(Risk::Safe)),
        Size(r.total_for(Risk::Review))
    );
    print_issues(&r.issues);
}
