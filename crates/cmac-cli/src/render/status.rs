//! `cmac status`.

use cmac_core::domain::{Disk, Size, StatusReport};
use comfy_table::{Attribute, Cell, CellAlignment, Color};
use std::fmt::Write as _;
use std::time::Duration;

use super::*;

pub fn status_report(r: &StatusReport) {
    print!("{}", format_status_report(r));
}

fn format_status_report(r: &StatusReport) -> String {
    let mut out = String::from("\n");

    let mut overview = table();
    overview.set_header(vec![
        header("RESOURCE", CellAlignment::Left),
        header("USAGE", CellAlignment::Left),
        header("USED / TOTAL", CellAlignment::Right),
        header("DETAILS", CellAlignment::Left),
    ]);

    // Disk (internal Mac volume + any external/secondary mounted volumes)
    if let Some(d) = r.disk {
        overview.add_row(disk_row("Disk", d));
    } else {
        overview.add_row(unknown_row("Disk"));
    }
    for v in &r.volumes {
        overview.add_row(disk_row(&format!("└ {}", v.name), v.disk));
    }

    // Memory
    if let Some(m) = r.memory {
        if let Some(free_pct) = m.free_percent {
            let used_pct = 100u8.saturating_sub(free_pct);
            let frac = used_pct as f64 / 100.0;
            let color = usage_color(frac);
            let used_bytes = (m.total as f64 * frac).round() as u64;
            let free_bytes = m.total.saturating_sub(used_bytes);
            let mut details = format!("{} free", gib(free_bytes));
            if let Some(swap) = m.swap_used.filter(|&s| s > 0) {
                let _ = write!(details, " · swap {}", gib(swap));
            }
            overview.add_row(vec![
                Cell::new("Memory").add_attribute(Attribute::Bold),
                Cell::new(format!("{} {:>3}%", bar(frac), used_pct)).fg(color),
                Cell::new(format!("{} / {}", gib(used_bytes), gib(m.total)))
                    .add_attribute(Attribute::Bold)
                    .set_alignment(CellAlignment::Right),
                Cell::new(details).add_attribute(Attribute::Dim),
            ]);
        } else {
            let details = match m.swap_used.filter(|&s| s > 0) {
                Some(swap) => format!("swap {}", gib(swap)),
                None => "—".into(),
            };
            overview.add_row(vec![
                Cell::new("Memory").add_attribute(Attribute::Bold),
                Cell::new("—").add_attribute(Attribute::Dim),
                Cell::new(format!("{} total", gib(m.total)))
                    .add_attribute(Attribute::Bold)
                    .set_alignment(CellAlignment::Right),
                Cell::new(details).add_attribute(Attribute::Dim),
            ]);
        }
    } else {
        overview.add_row(unknown_row("Memory"));
    }

    // CPU
    if let Some(l) = r.load {
        let frac = if l.cores == 0 { 0.0 } else { l.averages[0] / l.cores as f64 };
        let color = usage_color(frac);
        overview.add_row(vec![
            Cell::new("CPU").add_attribute(Attribute::Bold),
            Cell::new(format!("{} {:>3.0}%", bar(frac), frac * 100.0)).fg(color),
            Cell::new(format!("{:.1} / {} cores", l.averages[0], l.cores))
                .add_attribute(Attribute::Bold)
                .set_alignment(CellAlignment::Right),
            Cell::new(format!("load {:.1} · {:.1} · {:.1}", l.averages[0], l.averages[1], l.averages[2]))
                .add_attribute(Attribute::Dim),
        ]);
    } else {
        overview.add_row(unknown_row("CPU"));
    }

    // Battery (only on Macs that have one)
    if let Some(b) = &r.battery {
        let frac = b.percent as f64 / 100.0;
        let color = battery_color(b.percent);
        overview.add_row(vec![
            Cell::new("Battery").add_attribute(Attribute::Bold),
            Cell::new(format!("{} {:>3}%", bar(frac), b.percent)).fg(color),
            Cell::new(format!("{}%", b.percent))
                .add_attribute(Attribute::Bold)
                .set_alignment(CellAlignment::Right),
            Cell::new(&b.state).add_attribute(Attribute::Dim),
        ]);
    }

    let _ = writeln!(out, "{overview}");

    // Top processes
    if !r.processes.is_empty() {
        let mut procs = table();
        procs.set_header(vec![
            header("CPU", CellAlignment::Right),
            header("MEMORY", CellAlignment::Right),
            header("TOP PROCESSES", CellAlignment::Left),
        ]);
        for p in &r.processes {
            let cpu_color = if p.cpu_percent >= 80.0 {
                Color::Red
            } else if p.cpu_percent >= 30.0 {
                Color::Yellow
            } else {
                Color::Green
            };
            procs.add_row(vec![
                Cell::new(format!("{:>5.1}%", p.cpu_percent))
                    .fg(cpu_color)
                    .set_alignment(CellAlignment::Right),
                size_cell(p.memory),
                Cell::new(&p.name),
            ]);
        }
        let _ = writeln!(out, "\n{procs}");
    }

    // Summary footer
    let mut summary = table();
    summary.add_row(vec![
        Cell::new("Uptime").add_attribute(Attribute::Bold),
        Cell::new(r.uptime.map(uptime).unwrap_or_else(|| "unknown".into())),
    ]);
    summary.add_row(vec![
        Cell::new("Reclaimable").fg(Color::Green).add_attribute(Attribute::Bold),
        Cell::new(format!("up to {} in safe caches  (run `cmac clean`)", Size(r.safe_bytes))),
    ]);
    match r.trash_bytes {
        Some(bytes) => {
            summary.add_row(vec![
                Cell::new("Trash").add_attribute(Attribute::Bold),
                Cell::new(format!("{}", Size(bytes))),
            ]);
        }
        None => {
            summary.add_row(vec![
                Cell::new("Trash").fg(Color::Yellow).add_attribute(Attribute::Bold),
                Cell::new("unknown — needs Full Disk Access (run `cmac doctor`)").fg(Color::Yellow),
            ]);
        }
    }
    let _ = writeln!(out, "\n{summary}");

    out
}

fn disk_row(label: &str, d: Disk) -> Vec<Cell> {
    let used = d.total.saturating_sub(d.free);
    let frac = if d.total == 0 { 0.0 } else { used as f64 / d.total as f64 };
    let color = usage_color(frac);
    let mut details = format!("{} free", Size(d.free));
    if let Some(avail) = d.available {
        let purgeable = avail.saturating_sub(d.free);
        if purgeable > 0 {
            let _ = write!(details, " (+{} purgeable)", Size(purgeable));
        }
    }
    vec![
        Cell::new(label).add_attribute(Attribute::Bold),
        Cell::new(format!("{} {:>3.0}%", bar(frac), frac * 100.0)).fg(color),
        Cell::new(format!("{} / {}", Size(used), Size(d.total)))
            .add_attribute(Attribute::Bold)
            .set_alignment(CellAlignment::Right),
        Cell::new(details).add_attribute(Attribute::Dim),
    ]
}

fn unknown_row(label: &str) -> Vec<Cell> {
    vec![
        Cell::new(label).add_attribute(Attribute::Bold),
        Cell::new("—").add_attribute(Attribute::Dim),
        Cell::new("unknown").add_attribute(Attribute::Dim).set_alignment(CellAlignment::Right),
        Cell::new("—").add_attribute(Attribute::Dim),
    ]
}

fn usage_color(fraction: f64) -> Color {
    if fraction >= 0.85 {
        Color::Red
    } else if fraction >= 0.70 {
        Color::Yellow
    } else {
        Color::Green
    }
}

fn battery_color(percent: u8) -> Color {
    if percent < 20 {
        Color::Red
    } else if percent < 50 {
        Color::Yellow
    } else {
        Color::Green
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use cmac_core::domain::{Battery, Disk, Load, Memory, Process, VolumeDisk};
    use std::path::PathBuf;

    #[test]
    fn renders_disk_memory_cpu_processes_and_summary() {
        let report = StatusReport {
            disk: Some(Disk {
                total: 245_100_000_000,
                free: 32_000_000_000,
                available: Some(34_400_000_000),
            }),
            volumes: vec![VolumeDisk {
                name: "T7SHIELD".into(),
                mount: PathBuf::from("/Volumes/T7SHIELD"),
                disk: Disk {
                    total: 1_000_000_000_000,
                    free: 600_000_000_000,
                    available: Some(600_000_000_000),
                },
            }],
            memory: Some(Memory {
                total: 16 * (1 << 30),
                free_percent: Some(48),
                swap_used: Some((0.8 * (1u64 << 30) as f64) as u64),
            }),
            load: Some(Load { averages: [2.7, 2.5, 2.4], cores: 10 }),
            processes: vec![Process {
                name: "WindowServer".into(),
                cpu_percent: 8.1,
                memory: 58_000_000,
            }],
            uptime: Some(Duration::from_secs(8 * 3600 + 23 * 60)),
            battery: Some(Battery { percent: 82, state: "discharging".into() }),
            safe_bytes: 8_000_000_000,
            trash_bytes: Some(0),
        };

        let rendered = format_status_report(&report);
        assert!(rendered.contains("Disk"), "{rendered}");
        assert!(rendered.contains("213.1 GB / 245.1 GB"), "{rendered}");
        assert!(rendered.contains("32.0 GB free"), "{rendered}");
        assert!(rendered.contains("+2.4"), "{rendered}");
        assert!(rendered.contains("purgeable"), "{rendered}");
        assert!(rendered.contains("87%"), "{rendered}");
        assert!(rendered.contains("└ T7SHIELD"), "{rendered}");
        assert!(rendered.contains("400.0 GB / 1.0 TB"), "{rendered}");
        assert!(rendered.contains("600.0 GB free"), "{rendered}");
        assert!(rendered.contains("8.3 GB / 16 GB"), "{rendered}");
        assert!(rendered.contains("52%"), "{rendered}");
        assert!(rendered.contains("7.7 GB free"), "{rendered}");
        assert!(rendered.contains("0.8 GB"), "{rendered}");
        assert!(rendered.contains("2.7 / 10 cores"), "{rendered}");
        assert!(rendered.contains("Battery"), "{rendered}");
        assert!(rendered.contains("WindowServer"), "{rendered}");
        assert!(rendered.contains("8 h 23 min"), "{rendered}");
        assert!(rendered.contains("8.0 GB in safe caches"), "{rendered}");
    }

    #[test]
    fn handles_missing_metrics_gracefully() {
        let report = StatusReport {
            disk: None,
            volumes: Vec::new(),
            memory: None,
            load: None,
            processes: Vec::new(),
            uptime: None,
            battery: None,
            safe_bytes: 0,
            trash_bytes: None,
        };

        let rendered = format_status_report(&report);
        assert!(rendered.contains("unknown"), "{rendered}");
        assert!(rendered.contains("needs Full Disk Access"), "{rendered}");
        assert!(!rendered.contains("TOP PROCESSES"), "{rendered}");
    }
}
