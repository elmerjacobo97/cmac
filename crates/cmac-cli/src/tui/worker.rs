//! Background workers so the Dashboard stays responsive during scans and cleanups.

use cmac_core::app::{
    Config, Guarded, IgnoreList, ScanOptions, Selection, StatsOptions, UndoOptions, apply_clean,
    apply_explore, apply_tool, apply_undo, apply_uninstall, list_apps, list_tools, plan_clean,
    plan_tool, plan_undo, plan_uninstall, record_history, rotate_history, scan, status, tool_blocks,
    uninstall_blocks,
};
use cmac_core::domain::{
    AppsReport, CleanPlan, CleanReport, Disposal, DoctorReport, Outcome, ScanReport, StatusReport,
    Tool, ToolsReport, UndoOutcome, UndoPlan, UninstallPlan,
};
use cmac_core::ports::{NoProgress, ProgressSink};
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{
    FIRMLINK_DUPLICATES, FileHistory, MacAppInspector, MacPackages, MacRestorer, MacSystem,
    MacTrasher, StdFileSystem,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Instant, SystemTime};

use crate::commands::{ignore_list, load_config, resolve_project_roots, run_doctor_report};

use super::Tab;
use super::modal::PendingAction;

pub(crate) enum LoadState<T> {
    Idle,
    Loading {
        started: Instant,
        progress: Arc<AtomicU64>,
    },
    Ready(T),
    Error(String),
}

struct SharedProgress(Arc<AtomicU64>);

impl ProgressSink for SharedProgress {
    fn on_dir_scanned(&self, dirs_so_far: u64, _: &Path) {
        self.0.store(dirs_so_far, Ordering::Relaxed);
    }
}

pub(crate) enum BgEvent {
    StatusLoaded {
        report: StatusReport,
        doctor: DoctorReport,
    },
    CleanLoaded(Result<(CleanPlan, Vec<PathBuf>), String>),
    ScanLoaded {
        root: PathBuf,
        report: Result<ScanReport, String>,
        ignore: Result<IgnoreList, String>,
    },
    AppsLoaded(Result<(AppsReport, Vec<Option<&'static str>>, IgnoreList), String>),
    AppPlanLoaded(Result<Vec<UninstallPlan>, String>),
    ToolsLoaded(Result<(ToolsReport, Vec<Option<String>>, IgnoreList), String>),
    ToolPlanLoaded(Result<Vec<(Tool, CleanPlan)>, String>),
    UndoLoaded(Result<UndoPlan, String>),
    ActionFinished {
        message: String,
        stale: Vec<Tab>,
    },
}

pub(crate) fn spawn_status(
    tx: Sender<BgEvent>,
    home: PathBuf,
    config: Config,
    progress: Arc<AtomicU64>,
) {
    std::thread::spawn(move || {
        let opts = StatsOptions {
            now: SystemTime::now(),
            projects: Vec::new(),
            exclude_categories: config.exclude_categories,
        };
        let sink = SharedProgress(progress);
        let report = status(&StdFileSystem, &MacSystem, &home, CATALOG, &opts, &sink);
        let doctor = run_doctor_report(&home);
        let _ = tx.send(BgEvent::StatusLoaded { report, doctor });
    });
}

pub(crate) fn spawn_clean(
    tx: Sender<BgEvent>,
    home: PathBuf,
    cli_projects: Vec<PathBuf>,
    config: Config,
    progress: Arc<AtomicU64>,
) {
    std::thread::spawn(move || {
        let res = (|| -> anyhow::Result<(CleanPlan, Vec<PathBuf>)> {
            let (projects, missing) = resolve_project_roots(&cli_projects, &config)?;
            let sel = Selection {
                categories: Vec::new(),
                exclude_categories: config.exclude_categories,
                every_risk: true,
                ids: None,
                projects,
                older_than_days: config.older_than_days,
                disposal: Disposal::Trash,
                now: SystemTime::now(),
            };
            let ignore = ignore_list(&home)?;
            let sink = SharedProgress(progress);
            let mut plan = plan_clean(&StdFileSystem, &MacAppInspector, &home, CATALOG, &sel, &sink)?;
            ignore.filter(&mut plan);
            Ok((plan, missing))
        })()
        .map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::CleanLoaded(res));
    });
}

pub(crate) fn spawn_scan(tx: Sender<BgEvent>, home: PathBuf, progress: Arc<AtomicU64>) {
    std::thread::spawn(move || {
        let opts = ScanOptions {
            depth: usize::MAX,
            top_files: 0,
            same_device: false,
            skip_paths: FIRMLINK_DUPLICATES.iter().map(PathBuf::from).collect(),
        };
        let sink = SharedProgress(progress);
        let report = scan(&StdFileSystem, &home, &opts, &sink).map_err(|e| e.to_string());
        let ignore = ignore_list(&home).map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::ScanLoaded { root: home, report, ignore });
    });
}

pub(crate) fn spawn_apps(tx: Sender<BgEvent>, home: PathBuf, progress: Arc<AtomicU64>) {
    std::thread::spawn(move || {
        let res = (|| -> anyhow::Result<(AppsReport, Vec<Option<&'static str>>, IgnoreList)> {
            let ignore = ignore_list(&home)?;
            let sink = SharedProgress(progress);
            let report = list_apps(&StdFileSystem, &MacAppInspector, &home, &sink);
            let blocks = uninstall_blocks(&MacAppInspector, &report.apps);
            Ok((report, blocks, ignore))
        })()
        .map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::AppsLoaded(res));
    });
}

pub(crate) fn spawn_app_plan(
    tx: Sender<BgEvent>,
    home: PathBuf,
    queries: Vec<String>,
    progress: Arc<AtomicU64>,
) {
    std::thread::spawn(move || {
        let res = (|| -> anyhow::Result<Vec<UninstallPlan>> {
            let ignore = ignore_list(&home)?;
            let sink = SharedProgress(progress);
            let mut ups = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for q in queries {
                let mut up = plan_uninstall(&StdFileSystem, &MacAppInspector, &home, &q, None, &sink)?;
                ignore.filter_uninstall(&mut up);
                if up.running {
                    anyhow::bail!("{} is running; quit it first", up.app.name);
                }
                up.plan.items.retain(|i| seen.insert(i.path.clone()));
                ups.push(up);
            }
            Ok(ups)
        })()
        .map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::AppPlanLoaded(res));
    });
}

pub(crate) fn spawn_tools(tx: Sender<BgEvent>, home: PathBuf) {
    std::thread::spawn(move || {
        let res = (|| -> anyhow::Result<(ToolsReport, Vec<Option<String>>, IgnoreList)> {
            let ignore = ignore_list(&home)?;
            let packages = MacPackages::in_home(&home);
            let search: Vec<_> = std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default();
            let report = list_tools(&StdFileSystem, &packages, &home, &search, &NoProgress);
            let refs: Vec<&Tool> = report.tools.iter().collect();
            let blocks = tool_blocks(&MacAppInspector, &refs);
            Ok((report, blocks, ignore))
        })()
        .map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::ToolsLoaded(res));
    });
}

pub(crate) fn spawn_tool_plan(
    tx: Sender<BgEvent>,
    home: PathBuf,
    report: ToolsReport,
    tools: Vec<Tool>,
) {
    std::thread::spawn(move || {
        let res = (|| -> anyhow::Result<Vec<(Tool, CleanPlan)>> {
            let ignore = ignore_list(&home)?;
            let mut plans = Vec::new();
            for tool in tools {
                let mut plan = plan_tool(&StdFileSystem, &MacAppInspector, &report.tools, &tool)?;
                ignore.filter(&mut plan);
                plans.push((tool, plan));
            }
            Ok(plans)
        })()
        .map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::ToolPlanLoaded(res));
    });
}

pub(crate) fn spawn_undo(tx: Sender<BgEvent>, home: PathBuf) {
    std::thread::spawn(move || {
        let log = FileHistory::in_home(&home);
        let res = plan_undo(
            &StdFileSystem,
            &log,
            &UndoOptions { runs: 5, ids: Vec::new() },
        )
        .map_err(|e| e.to_string());
        let _ = tx.send(BgEvent::UndoLoaded(res));
    });
}

pub(crate) fn spawn_apply(
    tx: Sender<BgEvent>,
    home: PathBuf,
    cli_projects: Vec<PathBuf>,
    config: Config,
    action: PendingAction,
) {
    std::thread::spawn(move || {
        let event = match action {
            PendingAction::Clean(mut plan) => {
                let message = match apply_with_guard(&home, |ignore| {
                    ignore.filter(&mut plan);
                    let (projects, _) = resolve_project_roots(&cli_projects, &config)?;
                    let report = apply_clean(
                        &StdFileSystem,
                        &MacAppInspector,
                        &Guarded::new(MacTrasher::new(), ignore),
                        &home,
                        &projects,
                        CATALOG,
                        &plan,
                        Disposal::Trash,
                    );
                    record("clean", &home, &report);
                    Ok(summarize_clean("Moved", &report))
                }) {
                    Ok(msg) => msg,
                    Err(e) => format!("Clean error: {e}"),
                };
                BgEvent::ActionFinished {
                    message,
                    stale: vec![Tab::Status, Tab::Clean, Tab::Scan, Tab::Undo],
                }
            }
            PendingAction::Explore { root, mut plan } => {
                let message = match apply_with_guard(&home, |ignore| {
                    ignore.filter(&mut plan);
                    let report = apply_explore(
                        &StdFileSystem,
                        &MacAppInspector,
                        &Guarded::new(MacTrasher::new(), ignore),
                        &home,
                        &root,
                        &plan,
                        Disposal::Trash,
                    );
                    record("scan", &home, &report);
                    Ok(summarize_clean("Moved", &report))
                }) {
                    Ok(msg) => msg,
                    Err(e) => format!("Scan apply error: {e}"),
                };
                BgEvent::ActionFinished {
                    message,
                    stale: vec![Tab::Status, Tab::Clean, Tab::Scan, Tab::Undo],
                }
            }
            PendingAction::Uninstall { mut ups } => {
                let message = match apply_with_guard(&home, |ignore| {
                    let trasher = Guarded::new(MacTrasher::new(), ignore);
                    let mut outcomes = Vec::new();
                    for up in &mut ups {
                        ignore.filter_uninstall(up);
                        outcomes.extend(
                            apply_uninstall(&StdFileSystem, &MacAppInspector, &trasher, &home, up, Disposal::Trash)
                                .outcomes,
                        );
                    }
                    let report = CleanReport { disposal: Disposal::Trash, outcomes };
                    record("uninstall", &home, &report);
                    Ok(summarize_clean("Uninstalled", &report))
                }) {
                    Ok(msg) => msg,
                    Err(e) => format!("Uninstall error: {e}"),
                };
                BgEvent::ActionFinished {
                    message,
                    stale: vec![Tab::Status, Tab::Clean, Tab::Apps, Tab::Undo],
                }
            }
            PendingAction::Tools { report, mut chosen } => {
                let message = match apply_with_guard(&home, |ignore| {
                    let packages = MacPackages::in_home(&home);
                    let trasher = Guarded::new(MacTrasher::new(), ignore);
                    let mut outcomes = Vec::new();
                    for (tool, plan) in &mut chosen {
                        ignore.filter(plan);
                        outcomes.extend(
                            apply_tool(
                                &StdFileSystem,
                                &MacAppInspector,
                                &packages,
                                &trasher,
                                &home,
                                ignore,
                                &report.tools,
                                tool,
                                plan,
                                Disposal::Trash,
                            )
                            .outcomes,
                        );
                    }
                    let clean_report = CleanReport { disposal: Disposal::Trash, outcomes };
                    record("tools", &home, &clean_report);
                    Ok(summarize_clean("Removed", &clean_report))
                }) {
                    Ok(msg) => msg,
                    Err(e) => format!("Tools error: {e}"),
                };
                BgEvent::ActionFinished {
                    message,
                    stale: vec![Tab::Status, Tab::Tools, Tab::Undo],
                }
            }
            PendingAction::Undo(plan) => {
                let outcomes = apply_undo(&StdFileSystem, &MacRestorer, &plan);
                let message = summarize_undo(&outcomes);
                BgEvent::ActionFinished {
                    message,
                    stale: vec![Tab::Status, Tab::Clean, Tab::Scan, Tab::Apps, Tab::Undo],
                }
            }
        };
        let _ = tx.send(event);
    });
}

fn apply_with_guard(home: &Path, f: impl FnOnce(&IgnoreList) -> anyhow::Result<String>) -> anyhow::Result<String> {
    let ignore = ignore_list(home)?;
    f(&ignore)
}

fn record(command: &str, home: &Path, report: &CleanReport) {
    let log = FileHistory::in_home(home);
    let now = SystemTime::now();
    if record_history(&log, command, report, now).is_ok()
        && let Ok(cfg) = load_config(home)
        && (cfg.history_max_days.is_some() || cfg.history_max_runs.is_some())
    {
        let _ = rotate_history(&log, cfg.history_max_days, cfg.history_max_runs, now);
    }
}

fn summarize_clean(verb: &str, report: &CleanReport) -> String {
    let done = report.count(Outcome::is_done);
    let skipped = report.count(|o| matches!(o, Outcome::Skipped(_)));
    let failed = report.count(|o| matches!(o, Outcome::Failed(_)));
    let bytes = cmac_core::domain::Size(report.done_bytes());
    let mut parts = vec![format!("✔ {verb} {done} item(s) ({bytes})")];
    if skipped > 0 {
        parts.push(format!("{skipped} skipped"));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    parts.join(" · ")
}

fn summarize_undo(outcomes: &[UndoOutcome]) -> String {
    let done = outcomes.iter().filter(|o| o.outcome.is_done()).count();
    let skipped = outcomes.iter().filter(|o| matches!(o.outcome, Outcome::Skipped(_))).count();
    let failed = outcomes.iter().filter(|o| matches!(o.outcome, Outcome::Failed(_))).count();
    let mut parts = vec![format!("✔ Restored {done} item(s)")];
    if skipped > 0 {
        parts.push(format!("{skipped} skipped"));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    parts.join(" · ")
}
