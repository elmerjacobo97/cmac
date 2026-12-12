//! `cmac status`.

use cmac_core::domain::{Size, StatusReport};
use std::time::Duration;

use super::*;

pub fn status_report(r: &StatusReport) {
    let unknown = || "unknown".to_string();
    let disk = r.disk.map(|d| {
        let used = if d.total == 0 { 0.0 } else { 1.0 - d.free as f64 / d.total as f64 };
        let mut text = format!("{} free (df) of {}  {} {:.0}% used", Size(d.free), Size(d.total), bar(used), used * 100.0);
        if let Some(available) = d.available {
            text += &format!(" · {} available incl. purgeable ({} estimate)", Size(available), Size(available.saturating_sub(d.free)));
        }
        text
    });
    let memory = r.memory.map(|m| {
        let mut text = gib(m.total);
        if let Some(free) = m.free_percent {
            text += &format!(" · {free}% free");
        }
        if let Some(swap) = m.swap_used {
            text += &format!(" · swap {}", gib(swap));
        }
        text
    });
    let cpu = r.load.map(|l| format!("load {:.1} on {} cores", l.averages[0], l.cores));

    println!();
    line("Disk", &disk.unwrap_or_else(unknown));
    line("Memory", &memory.unwrap_or_else(unknown));
    line("CPU", &cpu.unwrap_or_else(unknown));
    for p in &r.processes {
        line("", &format!("{:>5.1}%  {:>7}  {}", p.cpu_percent, Size(p.memory).to_string(), p.name));
    }
    if let Some(b) = &r.battery {
        line("Battery", &format!("{}% · {}", b.percent, b.state));
    }
    line("Uptime", &r.uptime.map(uptime).unwrap_or_else(unknown));
    let trash = match r.trash_bytes {
        Some(bytes) => format!("{} in the Trash", Size(bytes)),
        None => "Trash unknown (needs Full Disk Access — run `cmac doctor`)".into(),
    };
    line("Reclaim", &format!("up to {} in safe caches (cmac clean) · {trash}", Size(r.safe_bytes)));
}

fn line(label: &str, text: &str) {
    println!(" {label:<8}  {text}");
}

/// Memory is counted in powers of two, as macOS shows it.
fn gib(bytes: u64) -> String {
    let n = bytes as f64 / (1u64 << 30) as f64;
    if n.fract() < 0.05 { format!("{n:.0} GB") } else { format!("{n:.1} GB") }
}

fn uptime(up: Duration) -> String {
    let (days, hours, minutes) = (up.as_secs() / 86_400, up.as_secs() / 3_600 % 24, up.as_secs() / 60 % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes} min"),
        (0, h) => format!("{h} h {minutes} min"),
        (d, h) => format!("{d} d {h} h"),
    }
}
