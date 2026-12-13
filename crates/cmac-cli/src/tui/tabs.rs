//! Per-tab state builders and renderers for the Dashboard.

use cmac_core::app::{IGNORED_REASON, IgnoreList, plan_explore, removable};
use cmac_core::domain::{
    AccessStatus, App, CheckStatus, CleanPlan, DoctorReport, PlanItem, Risk, ScanReport, Size,
    StatusReport, Tool, ToolsReport, UndoPlan, UninstallPlan,
};
use cmac_core::rules::tools::{DATA, PACKAGE};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::commands::ignore_list;
use crate::picker::{Browser, MacActions, Picker, Row, RowActions};
use crate::render::{ago, display_name, tool_place};

use super::modal::{ConfirmModal, PendingAction};
use super::worker::LoadState;

pub(crate) struct StatusTabState {
    pub report: StatusReport,
    pub doctor: DoctorReport,
    pub show_doctor: bool,
}

pub(crate) struct CleanTabState {
    pub plan: CleanPlan,
    pub picker: Picker,
    pub missing_projects: Vec<PathBuf>,
}

pub(crate) struct ScanTabState {
    pub root: PathBuf,
    pub browser: Browser,
}

pub(crate) struct AppsTabState {
    pub apps: Vec<App>,
    pub apps_picker: Picker,
    pub stage: AppsStage,
}

pub(crate) struct AppFilesState {
    pub ups: Vec<UninstallPlan>,
    pub items: Vec<PlanItem>,
    pub picker: Picker,
}

pub(crate) enum AppsStage {
    PickingApps,
    LoadingPlan {
        started: Instant,
        progress: Arc<AtomicU64>,
    },
    PickingFiles(Box<AppFilesState>),
}

pub(crate) struct ToolsTabState {
    pub show_all: bool,
    pub report: ToolsReport,
    pub blocks: Vec<Option<String>>,
    pub ignore: IgnoreList,
    pub shown: Vec<usize>,
    pub tools_picker: Picker,
    pub stage: ToolsStage,
}

pub(crate) struct ToolItemsState {
    pub plans: Vec<(Tool, CleanPlan)>,
    pub items: Vec<PlanItem>,
    pub picker: Picker,
}

pub(crate) enum ToolsStage {
    PickingTools,
    LoadingPlan {
        started: Instant,
    },
    PickingItems(Box<ToolItemsState>),
}

pub(crate) struct UndoTabState {
    pub plan: UndoPlan,
    pub picker: Picker,
}

pub(crate) fn build_clean_tab(
    plan: CleanPlan,
    missing_projects: Vec<PathBuf>,
    actions: Box<dyn RowActions>,
) -> CleanTabState {
    let rows = plan
        .items
        .iter()
        .map(|i| Row {
            label: display_name(&i.path),
            path: Some(i.path.clone()),
            size: i.size,
            date: None,
            note: format!("{:<6}  {}", i.category.risk.as_str(), i.category.name),
            detail: i.category.hint.to_string(),
            locked: None,
            safe: i.category.risk == Risk::Safe,
            selected: false,
        })
        .collect();
    let mut notice = Vec::new();
    if !plan.skipped.is_empty() {
        notice.push(format!("{} skipped", plan.skipped.len()));
    }
    if !missing_projects.is_empty() {
        notice.push(format!("{} missing project dir(s)", missing_projects.len()));
    }
    let picker = Picker::new("Cleanable items", rows)
        .paths()
        .with_notice(notice.join(" · "))
        .with_actions(actions);
    CleanTabState { plan, picker, missing_projects }
}

pub(crate) fn build_scan_tab(
    root: PathBuf,
    report: ScanReport,
    ignore: IgnoreList,
    home: PathBuf,
    actions: Box<dyn RowActions>,
) -> ScanTabState {
    let root_for_block = root.clone();
    let home_for_block = home;
    let blocked = move |path: &Path| {
        removable(path, &root_for_block, &home_for_block)
            .err()
            .or_else(|| ignore.protects(path).then_some("on your ignore list"))
    };
    let browser = Browser::new(report.root, blocked).with_actions(actions);
    ScanTabState { root, browser }
}

pub(crate) fn build_apps_picker(
    apps: &[App],
    blocks: &[Option<&'static str>],
    ignore: &IgnoreList,
    actions: Box<dyn RowActions>,
) -> Picker {
    let now = SystemTime::now();
    let rows = apps
        .iter()
        .zip(blocks.iter())
        .map(|(a, block)| Row {
            label: a.name.clone(),
            path: Some(a.path.clone()),
            size: a.size + a.leftover_size,
            date: a.last_active,
            note: ago(a.last_active, now),
            detail: format!(
                "{}{} · app {} + data {}",
                display_name(&a.path),
                a.version.as_deref().map(|v| format!(" · version {v}")).unwrap_or_default(),
                Size(a.size),
                Size(a.leftover_size)
            ),
            locked: ignore.protects(&a.path).then_some(IGNORED_REASON).or(*block).map(str::to_string),
            safe: false,
            selected: false,
        })
        .collect();
    Picker::new("Select apps to uninstall", rows).with_actions(actions)
}

pub(crate) fn build_app_files_picker(
    ups: &[UninstallPlan],
    actions: Box<dyn RowActions>,
) -> (Vec<PlanItem>, Picker) {
    let items: Vec<(usize, &PlanItem)> =
        ups.iter().enumerate().flat_map(|(n, u)| u.plan.items.iter().map(move |i| (n, i))).collect();
    let rows = items
        .iter()
        .map(|(n, i)| Row {
            label: display_name(&i.path),
            path: Some(i.path.clone()),
            size: i.size,
            date: None,
            note: i.category.risk.as_str().to_string(),
            detail: format!("{} · {} · {}", ups[*n].app.name, i.category.name, i.category.hint),
            locked: None,
            safe: i.category.risk == Risk::Safe,
            selected: i.category.risk == Risk::Safe,
        })
        .collect();
    let picker = Picker::new("Select app files to remove", rows)
        .paths()
        .with_back(true)
        .with_actions(actions);
    (items.into_iter().map(|(_, i)| i.clone()).collect(), picker)
}

pub(crate) fn build_tools_picker(
    report: &ToolsReport,
    blocks: &[Option<String>],
    ignore: &IgnoreList,
    show_all: bool,
    actions: Box<dyn RowActions>,
) -> (Vec<usize>, Picker) {
    let shown: Vec<usize> = report
        .tools
        .iter()
        .enumerate()
        .filter(|(_, t)| show_all || t.requested)
        .map(|(i, _)| i)
        .collect();
    let rows = shown
        .iter()
        .map(|&idx| {
            let t = &report.tools[idx];
            let block = blocks[idx].clone();
            Row {
                label: t.name.clone(),
                path: t.paths.first().cloned(),
                size: t.size + t.data_size,
                date: None,
                note: match tool_place(t) {
                    Some(place) => format!("{} · {place}", t.via.as_str()),
                    None => t.via.as_str().into(),
                },
                detail: format!(
                    "{}{} · program {} + data {}",
                    t.paths.first().map(|p| display_name(p)).unwrap_or_default(),
                    t.version.as_deref().map(|v| format!(" · version {v}")).unwrap_or_default(),
                    Size(t.size),
                    Size(t.data_size)
                ),
                locked: if t.paths.iter().any(|p| ignore.protects(p)) {
                    Some(IGNORED_REASON.into())
                } else {
                    block
                },
                safe: false,
                selected: false,
            }
        })
        .collect();
    let notice = if show_all { "showing all (t: requested only)" } else { "t: show dependencies" };
    let picker = Picker::new("Select tools to remove", rows)
        .with_notice(notice.into())
        .with_actions(actions);
    (shown, picker)
}

pub(crate) fn build_tool_items_picker(
    plans: &[(Tool, CleanPlan)],
    actions: Box<dyn RowActions>,
) -> (Vec<PlanItem>, Picker) {
    let items: Vec<(&Tool, &PlanItem)> =
        plans.iter().flat_map(|(t, p)| p.items.iter().map(move |i| (t, i))).collect();
    let rows = items
        .iter()
        .map(|(t, i)| {
            let how = match (i.category.id == PACKAGE.id)
                .then(|| t.via.uninstall_command(&t.name, t.prefix.as_deref()))
                .flatten()
            {
                Some(words) => words.join(" "),
                None => i.category.name.into(),
            };
            Row {
                label: display_name(&i.path),
                path: Some(i.path.clone()),
                size: i.size,
                date: None,
                note: i.category.risk.as_str().into(),
                detail: format!("{} · {how} · {}", t.name, i.category.hint),
                locked: None,
                safe: i.category.id != DATA.id,
                selected: i.category.id != DATA.id,
            }
        })
        .collect();
    let picker = Picker::new("Select tool items to remove", rows)
        .paths()
        .with_back(true)
        .with_actions(actions);
    (items.into_iter().map(|(_, i)| i.clone()).collect(), picker)
}

pub(crate) fn build_undo_tab(plan: UndoPlan, actions: Box<dyn RowActions>) -> UndoTabState {
    let now = SystemTime::now();
    let rows = plan
        .items
        .iter()
        .map(|i| Row {
            label: display_name(&i.path),
            path: Some(i.path.clone()),
            size: i.size,
            date: Some(i.removed_at),
            note: format!("{} · {}", i.category, ago(Some(i.removed_at), now)),
            detail: format!("{} · from {}", i.command, display_name(&i.trashed.path)),
            locked: None,
            safe: true,
            selected: false,
        })
        .collect();
    let notice = if !plan.skipped.is_empty() {
        format!("{} skipped", plan.skipped.len())
    } else {
        String::new()
    };
    let picker = Picker::new("Restore from Trash (latest 5 runs)", rows)
        .paths()
        .with_notice(notice)
        .with_actions(actions);
    UndoTabState { plan, picker }
}

pub(crate) fn modal_for_clean(plan: &CleanPlan, chosen: &[usize]) -> ConfirmModal {
    let selected: Vec<PlanItem> = chosen.iter().map(|&i| plan.items[i].clone()).collect();
    let bytes: u64 = selected.iter().map(|i| i.size).sum();
    ConfirmModal::YesNo {
        title: "Move items to Trash".into(),
        lines: vec![
            format!("Move {} selected item(s) ({}) to the Trash?", selected.len(), Size(bytes)),
            "Items moved to the Trash can be restored from the Undo tab.".into(),
        ],
        action: PendingAction::Clean(CleanPlan { items: selected, skipped: Vec::new() }),
    }
}

pub(crate) fn modal_for_explore(
    home: &Path,
    root: &Path,
    marked: &[cmac_core::app::Marked],
) -> Result<ConfirmModal, String> {
    let mut plan = plan_explore(home, root, marked);
    if let Ok(ignore) = ignore_list(home) {
        ignore.filter(&mut plan);
    }
    if plan.items.is_empty() {
        let reason = plan
            .skipped
            .first()
            .map(|s| format!("{}: {}", s.what, s.reason))
            .unwrap_or_else(|| "nothing marked may be removed".into());
        return Err(reason);
    }
    let bytes = plan.total();
    let count = plan.items.len();
    Ok(ConfirmModal::YesNo {
        title: "Move explored items to Trash".into(),
        lines: vec![
            format!("Move {count} item(s) ({}) to the Trash?", Size(bytes)),
            "Items moved to the Trash can be restored from the Undo tab.".into(),
        ],
        action: PendingAction::Explore {
            root: root.to_path_buf(),
            plan,
        },
    })
}

pub(crate) fn modal_for_uninstall(
    ups: &[UninstallPlan],
    items: &[PlanItem],
    chosen: &[usize],
) -> ConfirmModal {
    let ids: HashSet<&str> = chosen.iter().map(|&i| items[i].id.as_str()).collect();
    let mut filtered = ups.to_vec();
    for up in &mut filtered {
        up.plan.items.retain(|i| ids.contains(i.id.as_str()));
    }
    filtered.retain(|u| !u.plan.items.is_empty());
    let total_items: usize = filtered.iter().map(|u| u.plan.items.len()).sum();
    let bytes: u64 = filtered.iter().map(|u| u.plan.total()).sum();
    ConfirmModal::YesNo {
        title: "Uninstall app(s)".into(),
        lines: vec![
            format!("Move {total_items} item(s) ({}) across {} app(s) to the Trash?", Size(bytes), filtered.len()),
            "Any removed launch agents stay loaded until you log out.".into(),
        ],
        action: PendingAction::Uninstall { ups: filtered },
    }
}

pub(crate) fn modal_for_tools(
    report: &ToolsReport,
    plans: &[(Tool, CleanPlan)],
    items: &[PlanItem],
    chosen: &[usize],
) -> ConfirmModal {
    let ids: HashSet<&str> = chosen.iter().map(|&i| items[i].id.as_str()).collect();
    let mut filtered = plans.to_vec();
    for (_, p) in &mut filtered {
        p.items.retain(|i| ids.contains(i.id.as_str()));
    }
    filtered.retain(|(_, p)| !p.items.is_empty());
    let pkg_count: usize = filtered
        .iter()
        .flat_map(|(_, p)| p.items.iter())
        .filter(|i| i.category.id == PACKAGE.id)
        .count();
    let data_count: usize = filtered
        .iter()
        .flat_map(|(_, p)| p.items.iter())
        .filter(|i| i.category.id != PACKAGE.id)
        .count();

    if pkg_count > 0 {
        ConfirmModal::Typed {
            title: "Uninstall tool(s)".into(),
            lines: vec![
                format!("Uninstall {pkg_count} tool(s) via their package manager (not recoverable from Trash)."),
                if data_count > 0 {
                    format!("{data_count} data folder(s) will move to the Trash.")
                } else {
                    "Tool data folders are kept unless selected.".into()
                },
            ],
            expected: "uninstall",
            input: String::new(),
            action: PendingAction::Tools { report: report.clone(), chosen: filtered },
        }
    } else {
        let bytes: u64 = filtered.iter().map(|(_, p)| p.total()).sum();
        ConfirmModal::YesNo {
            title: "Move tool data to Trash".into(),
            lines: vec![format!("Move {data_count} tool data item(s) ({}) to the Trash?", Size(bytes))],
            action: PendingAction::Tools { report: report.clone(), chosen: filtered },
        }
    }
}

pub(crate) fn modal_for_undo(plan: &UndoPlan, chosen: &[usize]) -> ConfirmModal {
    let items: Vec<_> = chosen.iter().map(|&i| plan.items[i].clone()).collect();
    let bytes: u64 = items.iter().map(|i| i.size).sum();
    ConfirmModal::YesNo {
        title: "Restore from Trash".into(),
        lines: vec![
            format!("Put {} item(s) ({}) back where they were?", items.len(), Size(bytes)),
            "Existing files at destination paths are never overwritten.".into(),
        ],
        action: PendingAction::Undo(UndoPlan { items, skipped: Vec::new() }),
    }
}

pub(crate) fn draw_loading(frame: &mut Frame, area: Rect, label: &str, started: Instant, progress: Option<&AtomicU64>) {
    const FRAMES: [&str; 4] = ["|", "/", "-", "\\"];
    let tick = (started.elapsed().as_millis() / 120) as usize % FRAMES.len();
    let dirs = progress.map(|p| p.load(Ordering::Relaxed)).unwrap_or(0);
    let suffix = if dirs > 0 { format!(" ({dirs} folders)") } else { String::new() };
    let text = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled(format!(" {} ", FRAMES[tick]), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::raw(format!("{label}{suffix}...")),
        ]),
    ];
    frame.render_widget(Paragraph::new(text), area);
}

pub(crate) fn draw_error(frame: &mut Frame, area: Rect, err: &str) {
    let text = vec![
        Line::from(""),
        Line::from(format!(" Error: {err}")).fg(Color::Red),
        Line::from(" Press r to retry.").fg(Color::DarkGray),
    ];
    frame.render_widget(Paragraph::new(text), area);
}

pub(crate) fn draw_status_tab(frame: &mut Frame, area: Rect, state: &LoadState<StatusTabState>) {
    match state {
        LoadState::Idle => {}
        LoadState::Loading { started, progress } => {
            draw_loading(frame, area, "Inspecting system and caches", *started, Some(progress));
        }
        LoadState::Error(e) => draw_error(frame, area, e),
        LoadState::Ready(data) => {
            let mut lines = vec![Line::from("")];
            let r = &data.report;
            let format_disk = |d: cmac_core::domain::Disk| {
                let used_bytes = d.total.saturating_sub(d.free);
                let used = if d.total == 0 { 0.0 } else { used_bytes as f64 / d.total as f64 };
                let bar = usage_bar(used, 16);
                let mut text = format!(
                    "{bar} {:>3.0}%   {} / {}  ({} free",
                    used * 100.0,
                    Size(used_bytes),
                    Size(d.total),
                    Size(d.free),
                );
                if let Some(avail) = d.available {
                    let purgeable = avail.saturating_sub(d.free);
                    if purgeable > 0 {
                        text += &format!(", +{} purgeable", Size(purgeable));
                    }
                }
                text.push(')');
                text
            };
            let disk = r.disk.map(format_disk);
            let memory = r.memory.map(|m| {
                let mut text = if let Some(free_pct) = m.free_percent {
                    let used_pct = 100u8.saturating_sub(free_pct);
                    let frac = used_pct as f64 / 100.0;
                    let used_bytes = (m.total as f64 * frac).round() as u64;
                    let free_bytes = m.total.saturating_sub(used_bytes);
                    let bar = usage_bar(frac, 16);
                    format!("{bar} {:>3}%   {} / {}  ({} free)", used_pct, gib(used_bytes), gib(m.total), gib(free_bytes))
                } else {
                    format!("{} total", gib(m.total))
                };
                if let Some(swap) = m.swap_used.filter(|&s| s > 0) {
                    text += &format!(" · swap {}", gib(swap));
                }
                text
            });
            let cpu = r.load.map(|l| {
                let frac = if l.cores == 0 { 0.0 } else { l.averages[0] / l.cores as f64 };
                let bar = usage_bar(frac, 16);
                format!(
                    "{bar} {:>3.0}%   {:.1} / {} cores  (load {:.1} · {:.1} · {:.1})",
                    frac * 100.0,
                    l.averages[0],
                    l.cores,
                    l.averages[0],
                    l.averages[1],
                    l.averages[2],
                )
            });

            lines.push(kv("Disk", &disk.unwrap_or_else(|| "unknown".into())));
            for v in &r.volumes {
                lines.push(kv(&v.name, &format_disk(v.disk)));
            }
            lines.push(kv("Memory", &memory.unwrap_or_else(|| "unknown".into())));
            lines.push(kv("CPU", &cpu.unwrap_or_else(|| "unknown".into())));
            for p in &r.processes {
                lines.push(kv("", &format!("{:>5.1}%  {:>8}  {}", p.cpu_percent, Size(p.memory).to_string(), p.name)));
            }
            if let Some(b) = &r.battery {
                lines.push(kv("Battery", &format!("{}% · {}", b.percent, b.state)));
            }
            lines.push(kv("Uptime", &r.uptime.map(uptime).unwrap_or_else(|| "unknown".into())));
            let trash = match r.trash_bytes {
                Some(bytes) => format!("{} in the Trash", Size(bytes)),
                None => "Trash unknown (needs Full Disk Access)".into(),
            };
            lines.push(kv("Reclaim", &format!("up to {} in safe caches (Tab -> Clean) · {trash}", Size(r.safe_bytes))));

            let fda = match data.doctor.full_disk_access {
                AccessStatus::Granted => ("Full Disk Access granted", Color::Green),
                AccessStatus::Denied => ("Full Disk Access denied (some folders hidden)", Color::Yellow),
                AccessStatus::Unknown => ("Full Disk Access unknown", Color::Gray),
            };
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled(" Doctor    ", Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::styled(fda.0, Style::new().fg(fda.1)),
                Span::styled("   [d] toggle details", Style::new().fg(Color::DarkGray)),
            ]));

            if data.show_doctor {
                for c in &data.doctor.checks {
                    let (icon, color) = match c.status {
                        CheckStatus::Ok => ("✔", Color::Green),
                        CheckStatus::Warn => ("⚠", Color::Yellow),
                        CheckStatus::Fail => ("✗", Color::Red),
                    };
                    lines.push(Line::from(vec![
                        Span::raw("   "),
                        Span::styled(format!("{icon} {:<34} ", c.label), Style::new().fg(color)),
                        Span::raw(&c.detail),
                    ]));
                    if let Some(hint) = &c.hint {
                        lines.push(Line::from(format!("     {hint}")).fg(Color::DarkGray));
                    }
                }
            }

            let [body, help] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
            frame.render_widget(Paragraph::new(lines), body);
            frame.render_widget(
                Line::from(" Tab switch · 1-6 jump · d doctor details · r refresh · q quit").fg(Color::DarkGray),
                help,
            );
        }
    }
}

pub(crate) fn draw_empty_notice(frame: &mut Frame, area: Rect, msg: &str, extra: &[String]) {
    let mut lines = vec![Line::from(""), Line::from(format!(" {msg}")).fg(Color::Yellow)];
    for e in extra.iter().take(10) {
        lines.push(Line::from(format!("   {e}")).fg(Color::DarkGray));
    }
    let [body, help] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
    frame.render_widget(Paragraph::new(lines), body);
    frame.render_widget(Line::from(" Tab switch · 1-6 jump · r refresh · q quit").fg(Color::DarkGray), help);
}

pub(crate) fn actions_for(home: &Path) -> Box<dyn RowActions> {
    Box::new(MacActions::new(home.to_path_buf()))
}

fn kv(label: &str, text: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" {label:<8}  "), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::raw(text.to_string()),
    ])
}

fn usage_bar(fraction: f64, width: usize) -> String {
    let filled = ((fraction.clamp(0.0, 1.0) * width as f64).round() as usize).min(width);
    let filled = if fraction > 0.0 { filled.max(1) } else { 0 };
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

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
