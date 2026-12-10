use cmac_core::domain::{
    Agent, AgentScope, AgentStatus, History, App, AppsReport, CategoryStat, DupesPlan, CleanPlan, CleanReport, Disposal, Node, NodeKind, Outcome, Risk, ScanIssue, ScanReport, Size, StatsReport,
};
use cmac_api::VolumeDto;
use cmac_core::app::IGNORED_REASON;
use cmac_core::ports::ProgressSink;
use comfy_table::presets::UTF8_FULL_CONDENSED;
use comfy_table::{Attribute, Cell, CellAlignment, Color, ContentArrangement, Table};
use indicatif::{ProgressBar, ProgressStyle};
use std::path::Path;
use std::time::{Duration, SystemTime};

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
        // Avoid rebuilding the message for every directory.
        if dirs % 64 == 0 {
            self.0.set_message(current.display().to_string());
        }
    }
}

/// Spinner with a fixed message, for work that reports no progress.
pub struct Busy(ProgressBar);

impl Busy {
    pub fn new(msg: &str) -> Self {
        let pb = ProgressBar::new_spinner();
        pb.set_style(ProgressStyle::with_template("{spinner} {msg} ({elapsed})").unwrap());
        pb.set_message(msg.to_string());
        pb.enable_steady_tick(Duration::from_millis(100));
        Self(pb)
    }

    pub fn finish(&self) {
        self.0.finish_and_clear();
    }
}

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

fn add_rows(t: &mut Table, n: &Node, total: u64, level: usize, is_root: bool, show_empty: bool) {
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
             Privacy & Security > Full Disk Access, then restart it."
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

pub fn clean_plan(plan: &CleanPlan, verbose: bool) {
    println!();
    if plan.items.is_empty() {
        println!(" Nothing to clean with this selection.");
    } else {
        // One line per category...
        let mut per: Vec<(cmac_core::domain::Category, usize, u64)> = Vec::new();
        for i in &plan.items {
            match per.iter_mut().find(|p| p.0.id == i.category.id) {
                Some(p) => {
                    p.1 += 1;
                    p.2 += i.size;
                }
                None => per.push((i.category, 1, i.size)),
            }
        }
        per.sort_by(|a, b| b.2.cmp(&a.2));
        let mut t = table();
        t.set_header(vec![
            header("SIZE", CellAlignment::Right),
            header("ITEMS", CellAlignment::Right),
            header("RISK", CellAlignment::Left),
            header("CATEGORY", CellAlignment::Left),
        ]);
        for (c, n, size) in &per {
            let color = risk_color(c.risk);
            t.add_row(vec![
                size_cell(*size),
                Cell::new(n).set_alignment(CellAlignment::Right),
                Cell::new(format!("● {}", c.risk.as_str())).fg(color),
                Cell::new(c.name).add_attribute(Attribute::Bold),
            ]);
        }
        println!("{t}");

        // ...then the individual items, biggest first.
        let limit = if verbose { plan.items.len() } else { 15 };
        let mut t = table();
        t.set_header(vec![
            header("SIZE", CellAlignment::Right),
            header("ID", CellAlignment::Left),
            header("ITEM", CellAlignment::Left),
        ]);
        for i in plan.items.iter().take(limit) {
            t.add_row(vec![
                size_cell(i.size),
                Cell::new(&i.id).add_attribute(Attribute::Dim),
                Cell::new(display_name(&i.path)),
            ]);
        }
        println!("\n{t}");
        if plan.items.len() > limit {
            println!(" ... and {} more (use -v or --json to list them all)", plan.items.len() - limit);
        }
        println!("\n Total: {} in {} items", Size(plan.total()), plan.items.len());
    }
    for s in &plan.skipped {
        println!(" ⚠ skipped {}: {}", s.what, s.reason);
    }
}

pub fn clean_report(r: &CleanReport) {
    let done = r.count(|o| *o == Outcome::Done);
    let skipped: Vec<_> = r.outcomes.iter().filter(|o| matches!(o.outcome, Outcome::Skipped(_))).collect();
    let failed: Vec<_> = r.outcomes.iter().filter(|o| matches!(o.outcome, Outcome::Failed(_))).collect();

    println!();
    let line = match r.disposal {
        Disposal::Trash => format!(
            "✔ Moved {done} items ({}) to the Trash. Empty the Trash to reclaim the space.",
            Size(r.done_bytes())
        ),
        Disposal::Permanent => format!("✔ Permanently deleted {done} items ({}).", Size(r.done_bytes())),
    };
    let mut ok = table();
    ok.add_row(vec![Cell::new(line).add_attribute(Attribute::Bold).fg(Color::Green)]);
    println!("{ok}");

    for (label, list) in [("skipped", &skipped), ("failed", &failed)] {
        if list.is_empty() {
            continue;
        }
        let mut t = table();
        t.set_header(vec![Cell::new(format!("⚠ {} {label}", list.len())).fg(Color::Yellow).add_attribute(Attribute::Bold)]);
        for o in list.iter().take(10) {
            let why = match &o.outcome {
                Outcome::Skipped(m) | Outcome::Failed(m) => m,
                Outcome::Done => continue,
            };
            t.add_row(vec![format!("{}: {why}", display_name(&o.item.path))]);
        }
        println!("\n{t}");
    }
}

/// "today", "3 days ago", "5 months ago"; "unknown" when there is no date.
pub fn ago(t: Option<SystemTime>, now: SystemTime) -> String {
    let Some(t) = t else { return "unknown".into() };
    let days = now.duration_since(t).map(|d| d.as_secs() / 86_400).unwrap_or(0);
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        d if d < 60 => format!("{d} days ago"),
        d if d < 730 => format!("{} months ago", d / 30),
        d => format!("{} years ago", d / 365),
    }
}

fn ago_color(t: Option<SystemTime>, now: SystemTime) -> Color {
    match t.and_then(|t| now.duration_since(t).ok()).map(|d| d.as_secs() / 86_400) {
        None => Color::Grey,
        Some(d) if d >= 180 => Color::Red,
        Some(d) if d >= 60 => Color::Yellow,
        Some(_) => Color::Green,
    }
}

pub fn apps_report(r: &AppsReport, apps: &[&App], now: SystemTime) {
    println!();
    if apps.is_empty() {
        println!(" No apps to show.");
    } else {
        let mut t = table();
        t.set_header(vec![
            header("TOTAL", CellAlignment::Right),
            header("APP", CellAlignment::Right),
            header("DATA", CellAlignment::Right),
            header("LAST ACTIVE", CellAlignment::Left),
            header("NAME", CellAlignment::Left),
            header("VERSION", CellAlignment::Left),
            header("BUNDLE ID", CellAlignment::Left),
        ]);
        for a in apps {
            let mut name = a.name.clone();
            if !a.path.starts_with("/Applications") {
                name.push_str(&format!("\n{}", display_name(&a.path)));
            }
            t.add_row(vec![
                size_cell(a.size + a.leftover_size),
                Cell::new(Size(a.size)).set_alignment(CellAlignment::Right),
                Cell::new(Size(a.leftover_size)).set_alignment(CellAlignment::Right),
                Cell::new(ago(a.last_active, now)).fg(ago_color(a.last_active, now)),
                Cell::new(name).add_attribute(Attribute::Bold),
                Cell::new(a.version.as_deref().unwrap_or("-")),
                Cell::new(&a.bundle_id).add_attribute(Attribute::Dim),
            ]);
        }
        println!("{t}");
        let app: u64 = apps.iter().map(|a| a.size).sum();
        let data: u64 = apps.iter().map(|a| a.leftover_size).sum();
        println!("\n {} apps · {} in apps + {} of data = {}", apps.len(), Size(app), Size(data), Size(app + data));
        println!(" DATA = files the app keeps in ~/Library. LAST ACTIVE = last opened (Spotlight) or last change to its data.");
        println!(" `cmac uninstall <name>` shows what removing an app would free.");
    }
    print_issues(&r.issues);
}

pub fn app_header(app: &App, running: bool) {
    let version = app.version.as_deref().map(|v| format!(" · version {v}")).unwrap_or_default();
    println!("\n {}{version} · {} · {}", app.name, app.bundle_id, display_name(&app.path));
    if running {
        let mut t = table();
        t.add_row(vec![Cell::new(format!("⚠ {} is running. Quit it before applying.", app.name))
            .fg(Color::Yellow)
            .add_attribute(Attribute::Bold)]);
        println!("{t}");
    }
}

pub fn dupes(dp: &DupesPlan, verbose: bool) {
    println!();
    for s in dp.plan.skipped.iter().filter(|s| s.reason == IGNORED_REASON) {
        println!(" ⚠ skipped {}: {}", s.what, s.reason);
    }
    if dp.groups.is_empty() {
        println!(" No duplicates found.");
        return;
    }
    let limit = if verbose { dp.groups.len() } else { 15 };
    let mut t = table();
    t.set_header(vec![
        header("WASTED", CellAlignment::Right),
        header("ID", CellAlignment::Left),
        header("FILES", CellAlignment::Left),
    ]);
    for g in dp.groups.iter().take(limit) {
        t.add_row(vec![
            size_cell(g.wasted()),
            Cell::new(format!("{} × {}", g.copies.len() + 1, Size(g.size))).add_attribute(Attribute::Dim),
            Cell::new(format!("✔ keep  {}", display_name(&g.keep))).fg(Color::Green),
        ]);
        let ids: std::collections::HashMap<&Path, &str> =
            dp.plan.items.iter().map(|i| (i.path.as_path(), i.id.as_str())).collect();
        for c in &g.copies {
            t.add_row(vec![
                Cell::new(""),
                Cell::new(ids.get(c.as_path()).copied().unwrap_or("")).add_attribute(Attribute::Dim),
                Cell::new(format!("✗ copy  {}", display_name(c))),
            ]);
        }
    }
    println!("{t}");
    if dp.groups.len() > limit {
        println!(" ... and {} more groups (use -v or --json to list them all)", dp.groups.len() - limit);
    }
    println!(
        "\n Total: {} in {} extra copies ({} groups). One copy of each file is always kept.",
        Size(dp.plan.total()),
        dp.plan.items.len(),
        dp.groups.len()
    );
    println!(" APFS copies made with Finder may share space, so the real gain can be smaller.");
}

pub fn agents(agents: &[Agent]) {
    println!();
    if agents.is_empty() {
        println!(" No launch agents or daemons found.");
        return;
    }
    let mut t = table();
    t.set_header(vec![
        header("STATUS", CellAlignment::Left),
        header("LOADED", CellAlignment::Left),
        header("SCOPE", CellAlignment::Left),
        header("JOB", CellAlignment::Left),
        header("OWNER", CellAlignment::Left),
        header("PROGRAM", CellAlignment::Left),
    ]);
    for a in agents {
        let (status, color, detail) = match &a.status {
            AgentStatus::Ok => ("● ok", Color::Green, None),
            AgentStatus::Broken(r) => ("● broken", Color::Red, Some(r)),
            AgentStatus::Unknown(r) => ("● unknown", Color::Grey, Some(r)),
        };
        let name = a.label.clone().unwrap_or_else(|| {
            a.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        });
        let mut program = a.program.as_deref().map(display_name).unwrap_or_default();
        if let Some(d) = detail {
            if !program.is_empty() {
                program.push('\n');
            }
            program.push_str(d);
        }
        let mut flags = Vec::new();
        if a.run_at_load {
            flags.push("at login");
        }
        if a.keep_alive {
            flags.push("kept alive");
        }
        let job = if flags.is_empty() { name } else { format!("{name}\n{}", flags.join(", ")) };
        t.add_row(vec![
            Cell::new(status).fg(color),
            Cell::new(if a.loaded { "yes" } else { "" }),
            Cell::new(match a.scope {
                AgentScope::User => "user",
                AgentScope::System => "system",
            })
            .add_attribute(Attribute::Dim),
            Cell::new(job).add_attribute(Attribute::Bold),
            Cell::new(a.owner.as_deref().unwrap_or("")),
            Cell::new(program).add_attribute(Attribute::Dim),
        ]);
    }
    println!("{t}");
    println!(" user = ~/Library/LaunchAgents (cmac removes broken ones)   system = /Library (needs admin; never touched)");
    println!(" LOADED is only known for your user's jobs.");
}

/// "just now", "5 min ago", "3 h ago", then days and months.
fn since(t: SystemTime, now: SystemTime) -> String {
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
            match &e.error {
                None => println!("   {}  {}", Size(e.size), display_name(&e.path)),
                Some(why) => println!("   failed  {}: {why}", display_name(&e.path)),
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

/// "Free space on /: 12.6 GB (+1.2 GB)". Moving to the Trash frees nothing, so no gain is shown then.
pub fn free_space(volumes: &[VolumeDto], disposal: Disposal) {
    for v in volumes {
        let name = if v.mount == "/System/Volumes/Data" { "this Mac" } else { &v.mount };
        let gain = v.free_bytes_after.saturating_sub(v.free_bytes_before);
        let change = match disposal {
            Disposal::Permanent if gain > 0 => format!(" (+{})", Size(gain)),
            Disposal::Permanent => String::new(),
            Disposal::Trash => " (unchanged until you empty the Trash)".into(),
        };
        println!(" Free space on {name}: {}{change}", Size(v.free_bytes_after));
    }
}
