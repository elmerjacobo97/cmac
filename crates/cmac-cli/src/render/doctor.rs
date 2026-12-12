//! `cmac doctor`.

use cmac_core::domain::{AccessStatus, CheckStatus, DoctorReport};
use comfy_table::{Attribute, Cell, Color};

use super::*;

pub fn doctor_report(r: &DoctorReport) {
    println!();
    let fda = match r.full_disk_access {
        AccessStatus::Granted => "granted",
        AccessStatus::Denied => "denied (some folders cannot be read)",
        AccessStatus::Unknown => "unknown",
    };
    let term = r.terminal.as_deref().unwrap_or("unknown");
    println!(" Full Disk Access: {fda}   (terminal: {term})");

    for (group, title) in [
        ("permissions", "Permissions"),
        ("config", "Configuration & state"),
        ("tools", "Tools"),
    ] {
        let items: Vec<_> = r.checks.iter().filter(|c| c.group == group).collect();
        if items.is_empty() {
            continue;
        }
        let mut t = table();
        t.set_header(vec![Cell::new(title).fg(Color::Cyan).add_attribute(Attribute::Bold), Cell::new("")]);
        for c in items {
            let (icon, color) = match c.status {
                CheckStatus::Ok => ("✔", Color::Green),
                CheckStatus::Warn => ("⚠", Color::Yellow),
                CheckStatus::Fail => ("✗", Color::Red),
            };
            t.add_row(vec![
                Cell::new(format!("{icon} {}", c.label)).fg(color),
                Cell::new(&c.detail),
            ]);
            if let Some(hint) = &c.hint {
                t.add_row(vec![Cell::new(""), Cell::new(hint).add_attribute(Attribute::Dim)]);
            }
        }
        println!("\n{t}");
    }
}
