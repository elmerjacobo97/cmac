//! `cmac apps` and `cmac uninstall`.

use cmac_core::domain::{App, AppsReport, Size};
use comfy_table::{Attribute, Cell, CellAlignment, Color};
use std::time::SystemTime;

use super::*;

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

pub(super) fn ago_color(t: Option<SystemTime>, now: SystemTime) -> Color {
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
