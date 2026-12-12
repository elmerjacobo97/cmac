//! Full-screen tabbed TUI Dashboard (`cmac` / `cmac ui`).

mod modal;
mod tabs;
#[cfg(test)]
mod tests;
mod worker;

use anyhow::{Result, bail};
use cmac_core::app::Config;
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::cli::UiArgs;
use crate::commands::{home, load_config};
use crate::picker::{Done, Exit};

use modal::{ConfirmModal, ModalOutcome};
use tabs::*;
use worker::{BgEvent, LoadState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Status,
    Clean,
    Scan,
    Apps,
    Tools,
    Undo,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Status, Tab::Clean, Tab::Scan, Tab::Apps, Tab::Tools, Tab::Undo];

    fn label(self) -> &'static str {
        match self {
            Tab::Status => "1 Status",
            Tab::Clean => "2 Clean",
            Tab::Scan => "3 Scan",
            Tab::Apps => "4 Apps",
            Tab::Tools => "5 Tools",
            Tab::Undo => "6 Undo",
        }
    }

    fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

pub fn run_ui(args: UiArgs) -> Result<()> {
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        bail!("ui needs a terminal");
    }
    let home = home()?;
    let config = load_config(&home)?;
    let (tx, rx) = mpsc::channel();
    let mut dash = Dashboard::new(home, args.projects, config, tx);
    dash.ensure_loaded(Tab::Status);

    ratatui::run(|terminal| -> std::io::Result<()> {
        loop {
            dash.drain(&rx);
            terminal.draw(|frame| dash.draw(frame))?;
            if event::poll(Duration::from_millis(80))?
                && let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
                && dash.handle(key)
            {
                return Ok(());
            }
        }
    })?;
    Ok(())
}

pub(crate) struct Dashboard {
    home: PathBuf,
    cli_projects: Vec<PathBuf>,
    config: Config,
    tx: Sender<BgEvent>,
    tab: Tab,
    banner: Option<String>,
    modal: Option<ConfirmModal>,
    applying: Option<Instant>,
    status: LoadState<StatusTabState>,
    clean: LoadState<CleanTabState>,
    scan: LoadState<ScanTabState>,
    apps: LoadState<AppsTabState>,
    tools: LoadState<ToolsTabState>,
    undo: LoadState<UndoTabState>,
}

impl Dashboard {
    pub(crate) fn new(home: PathBuf, cli_projects: Vec<PathBuf>, config: Config, tx: Sender<BgEvent>) -> Self {
        Self {
            home,
            cli_projects,
            config,
            tx,
            tab: Tab::Status,
            banner: None,
            modal: None,
            applying: None,
            status: LoadState::Idle,
            clean: LoadState::Idle,
            scan: LoadState::Idle,
            apps: LoadState::Idle,
            tools: LoadState::Idle,
            undo: LoadState::Idle,
        }
    }

    fn is_searching(&self) -> bool {
        match self.tab {
            Tab::Status => false,
            Tab::Clean => matches!(&self.clean, LoadState::Ready(s) if s.picker.is_searching()),
            Tab::Scan => matches!(&self.scan, LoadState::Ready(s) if s.browser.is_searching()),
            Tab::Apps => match &self.apps {
                LoadState::Ready(AppsTabState { stage: AppsStage::PickingApps, apps_picker, .. }) => {
                    apps_picker.is_searching()
                }
                LoadState::Ready(AppsTabState { stage: AppsStage::PickingFiles(files), .. }) => {
                    files.picker.is_searching()
                }
                _ => false,
            },
            Tab::Tools => match &self.tools {
                LoadState::Ready(ToolsTabState { stage: ToolsStage::PickingTools, tools_picker, .. }) => {
                    tools_picker.is_searching()
                }
                LoadState::Ready(ToolsTabState { stage: ToolsStage::PickingItems(items), .. }) => {
                    items.picker.is_searching()
                }
                _ => false,
            },
            Tab::Undo => matches!(&self.undo, LoadState::Ready(s) if s.picker.is_searching()),
        }
    }

    fn ensure_loaded(&mut self, tab: Tab) {
        match tab {
            Tab::Status if matches!(self.status, LoadState::Idle) => self.reload_tab(Tab::Status),
            Tab::Clean if matches!(self.clean, LoadState::Idle) => self.reload_tab(Tab::Clean),
            Tab::Scan if matches!(self.scan, LoadState::Idle) => self.reload_tab(Tab::Scan),
            Tab::Apps if matches!(self.apps, LoadState::Idle) => self.reload_tab(Tab::Apps),
            Tab::Tools if matches!(self.tools, LoadState::Idle) => self.reload_tab(Tab::Tools),
            Tab::Undo if matches!(self.undo, LoadState::Idle) => self.reload_tab(Tab::Undo),
            _ => {}
        }
    }

    fn reload_tab(&mut self, tab: Tab) {
        let progress = Arc::new(AtomicU64::new(0));
        let started = Instant::now();
        match tab {
            Tab::Status => {
                self.status = LoadState::Loading { started, progress: progress.clone() };
                worker::spawn_status(self.tx.clone(), self.home.clone(), self.config.clone(), progress);
            }
            Tab::Clean => {
                self.clean = LoadState::Loading { started, progress: progress.clone() };
                worker::spawn_clean(
                    self.tx.clone(),
                    self.home.clone(),
                    self.cli_projects.clone(),
                    self.config.clone(),
                    progress,
                );
            }
            Tab::Scan => {
                self.scan = LoadState::Loading { started, progress: progress.clone() };
                worker::spawn_scan(self.tx.clone(), self.home.clone(), progress);
            }
            Tab::Apps => {
                self.apps = LoadState::Loading { started, progress: progress.clone() };
                worker::spawn_apps(self.tx.clone(), self.home.clone(), progress);
            }
            Tab::Tools => {
                self.tools = LoadState::Loading { started, progress };
                worker::spawn_tools(self.tx.clone(), self.home.clone());
            }
            Tab::Undo => {
                self.undo = LoadState::Loading { started, progress };
                worker::spawn_undo(self.tx.clone(), self.home.clone());
            }
        }
    }

    fn mark_stale(&mut self, tab: Tab) {
        match tab {
            Tab::Status => self.status = LoadState::Idle,
            Tab::Clean => self.clean = LoadState::Idle,
            Tab::Scan => self.scan = LoadState::Idle,
            Tab::Apps => self.apps = LoadState::Idle,
            Tab::Tools => self.tools = LoadState::Idle,
            Tab::Undo => self.undo = LoadState::Idle,
        }
    }

    fn drain(&mut self, rx: &Receiver<BgEvent>) {
        while let Ok(ev) = rx.try_recv() {
            match ev {
                BgEvent::StatusLoaded { report, doctor } => {
                    self.status = LoadState::Ready(StatusTabState {
                        report,
                        doctor,
                        show_doctor: false,
                    });
                }
                BgEvent::CleanLoaded(Ok((plan, missing_projects))) => {
                    self.clean = LoadState::Ready(build_clean_tab(
                        plan,
                        missing_projects,
                        actions_for(&self.home),
                    ));
                }
                BgEvent::CleanLoaded(Err(e)) => self.clean = LoadState::Error(e),
                BgEvent::ScanLoaded { root, report: Ok(report), ignore: Ok(ignore) } => {
                    if !report.issues.is_empty() {
                        self.banner = Some(format!(
                            "⚠ {} path(s) skipped while scanning (see Status / `cmac doctor`).",
                            report.issues.len()
                        ));
                    }
                    self.scan = LoadState::Ready(build_scan_tab(
                        root,
                        report,
                        ignore,
                        self.home.clone(),
                        actions_for(&self.home),
                    ));
                }
                BgEvent::ScanLoaded { report: Err(e), .. } | BgEvent::ScanLoaded { ignore: Err(e), .. } => {
                    self.scan = LoadState::Error(e);
                }
                BgEvent::AppsLoaded(Ok((report, blocks, ignore))) => {
                    let apps_picker = build_apps_picker(&report.apps, &blocks, &ignore, actions_for(&self.home));
                    self.apps = LoadState::Ready(AppsTabState {
                        apps: report.apps,
                        apps_picker,
                        stage: AppsStage::PickingApps,
                    });
                }
                BgEvent::AppsLoaded(Err(e)) => self.apps = LoadState::Error(e),
                BgEvent::AppPlanLoaded(res) => {
                    if let LoadState::Ready(state) = &mut self.apps
                        && matches!(state.stage, AppsStage::LoadingPlan { .. })
                    {
                        match res {
                            Ok(ups) => {
                                let (items, picker) = build_app_files_picker(&ups, actions_for(&self.home));
                                if items.is_empty() {
                                    self.banner = Some("No removable files found for the selected app(s).".into());
                                    state.stage = AppsStage::PickingApps;
                                } else {
                                    state.stage = AppsStage::PickingFiles(Box::new(AppFilesState {
                                        ups,
                                        items,
                                        picker,
                                    }));
                                }
                            }
                            Err(e) => {
                                self.banner = Some(e);
                                state.stage = AppsStage::PickingApps;
                            }
                        }
                    }
                }
                BgEvent::ToolsLoaded(Ok((report, blocks, ignore))) => {
                    let show_all = false;
                    let (shown, tools_picker) =
                        build_tools_picker(&report, &blocks, &ignore, show_all, actions_for(&self.home));
                    self.tools = LoadState::Ready(ToolsTabState {
                        show_all,
                        report,
                        blocks,
                        ignore,
                        shown,
                        tools_picker,
                        stage: ToolsStage::PickingTools,
                    });
                }
                BgEvent::ToolsLoaded(Err(e)) => self.tools = LoadState::Error(e),
                BgEvent::ToolPlanLoaded(res) => {
                    if let LoadState::Ready(state) = &mut self.tools
                        && matches!(state.stage, ToolsStage::LoadingPlan { .. })
                    {
                        match res {
                            Ok(plans) => {
                                let (items, picker) = build_tool_items_picker(&plans, actions_for(&self.home));
                                if items.is_empty() {
                                    self.banner = Some("No removable items found for the selected tool(s).".into());
                                    state.stage = ToolsStage::PickingTools;
                                } else {
                                    state.stage = ToolsStage::PickingItems(Box::new(ToolItemsState {
                                        plans,
                                        items,
                                        picker,
                                    }));
                                }
                            }
                            Err(e) => {
                                self.banner = Some(e);
                                state.stage = ToolsStage::PickingTools;
                            }
                        }
                    }
                }
                BgEvent::UndoLoaded(Ok(plan)) => {
                    self.undo = LoadState::Ready(build_undo_tab(plan, actions_for(&self.home)));
                }
                BgEvent::UndoLoaded(Err(e)) => self.undo = LoadState::Error(e),
                BgEvent::ActionFinished { message, stale } => {
                    self.applying = None;
                    self.banner = Some(message);
                    for s in stale {
                        self.mark_stale(s);
                    }
                    self.ensure_loaded(self.tab);
                }
            }
        }
    }

    fn switch_to(&mut self, next: Tab) {
        self.tab = next;
        self.ensure_loaded(next);
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return true;
        }
        if let Some(modal) = self.modal.as_mut() {
            match modal.handle(key) {
                ModalOutcome::Continue => return false,
                ModalOutcome::Cancel => {
                    self.modal = None;
                    self.banner = Some("Cancelled. Nothing was changed.".into());
                    return false;
                }
                ModalOutcome::Confirm(action) => {
                    self.modal = None;
                    self.applying = Some(Instant::now());
                    worker::spawn_apply(
                        self.tx.clone(),
                        self.home.clone(),
                        self.cli_projects.clone(),
                        self.config.clone(),
                        action,
                    );
                    return false;
                }
            }
        }
        if self.applying.is_some() {
            return key.code == KeyCode::Char('q');
        }

        if !self.is_searching() {
            match key.code {
                KeyCode::Tab => {
                    self.switch_to(self.tab.next());
                    return false;
                }
                KeyCode::BackTab => {
                    self.switch_to(self.tab.prev());
                    return false;
                }
                KeyCode::Char('1') => {
                    self.switch_to(Tab::Status);
                    return false;
                }
                KeyCode::Char('2') => {
                    self.switch_to(Tab::Clean);
                    return false;
                }
                KeyCode::Char('3') => {
                    self.switch_to(Tab::Scan);
                    return false;
                }
                KeyCode::Char('4') => {
                    self.switch_to(Tab::Apps);
                    return false;
                }
                KeyCode::Char('5') => {
                    self.switch_to(Tab::Tools);
                    return false;
                }
                KeyCode::Char('6') => {
                    self.switch_to(Tab::Undo);
                    return false;
                }
                KeyCode::Char('r') => {
                    self.banner = None;
                    self.reload_tab(self.tab);
                    return false;
                }
                _ => {}
            }
        }

        match self.tab {
            Tab::Status => match key.code {
                KeyCode::Char('q') => return true,
                KeyCode::Char('d') => {
                    if let LoadState::Ready(s) = &mut self.status {
                        s.show_doctor = !s.show_doctor;
                    }
                }
                _ => {}
            },
            Tab::Clean => match &mut self.clean {
                LoadState::Ready(s) if !s.plan.items.is_empty() => match s.picker.handle(key) {
                    Some(Exit::Quit) => return true,
                    Some(Exit::Accept(chosen)) => {
                        self.modal = Some(modal_for_clean(&s.plan, &chosen));
                    }
                    Some(Exit::Back) | None => {}
                },
                _ => {
                    if key.code == KeyCode::Char('q') {
                        return true;
                    }
                }
            },
            Tab::Scan => match &mut self.scan {
                LoadState::Ready(s) => match s.browser.handle(key) {
                    Some(Done::Quit) => return true,
                    Some(Done::Remove(marked)) => match modal_for_explore(&self.home, &s.root, &marked) {
                        Ok(modal) => self.modal = Some(modal),
                        Err(why) => self.banner = Some(why),
                    },
                    None => {}
                },
                _ => {
                    if key.code == KeyCode::Char('q') {
                        return true;
                    }
                }
            },
            Tab::Apps => return self.handle_apps(key),
            Tab::Tools => return self.handle_tools(key),
            Tab::Undo => match &mut self.undo {
                LoadState::Ready(s) if !s.plan.items.is_empty() => match s.picker.handle(key) {
                    Some(Exit::Quit) => return true,
                    Some(Exit::Accept(chosen)) => {
                        self.modal = Some(modal_for_undo(&s.plan, &chosen));
                    }
                    Some(Exit::Back) | None => {}
                },
                _ => {
                    if key.code == KeyCode::Char('q') {
                        return true;
                    }
                }
            },
        }
        false
    }

    fn handle_apps(&mut self, key: KeyEvent) -> bool {
        let LoadState::Ready(state) = &mut self.apps else {
            return key.code == KeyCode::Char('q');
        };
        match &mut state.stage {
            AppsStage::PickingApps => match state.apps_picker.handle(key) {
                Some(Exit::Quit) => return true,
                Some(Exit::Accept(chosen)) => {
                    let queries: Vec<String> = chosen
                        .iter()
                        .map(|&i| state.apps[i].path.to_string_lossy().into_owned())
                        .collect();
                    let progress = Arc::new(AtomicU64::new(0));
                    state.stage = AppsStage::LoadingPlan {
                        started: Instant::now(),
                        progress: progress.clone(),
                    };
                    worker::spawn_app_plan(self.tx.clone(), self.home.clone(), queries, progress);
                }
                Some(Exit::Back) | None => {}
            },
            AppsStage::LoadingPlan { .. } => {
                if key.code == KeyCode::Char('q') {
                    return true;
                }
            }
            AppsStage::PickingFiles(files) => match files.picker.handle(key) {
                Some(Exit::Quit) => return true,
                Some(Exit::Back) => {
                    state.stage = AppsStage::PickingApps;
                }
                Some(Exit::Accept(chosen)) => {
                    self.modal = Some(modal_for_uninstall(&files.ups, &files.items, &chosen));
                }
                None => {}
            },
        }
        false
    }

    fn handle_tools(&mut self, key: KeyEvent) -> bool {
        let LoadState::Ready(state) = &mut self.tools else {
            return key.code == KeyCode::Char('q');
        };
        match &mut state.stage {
            ToolsStage::PickingTools => {
                if !state.tools_picker.is_searching() && key.code == KeyCode::Char('t') {
                    state.show_all = !state.show_all;
                    let (new_shown, new_picker) = build_tools_picker(
                        &state.report,
                        &state.blocks,
                        &state.ignore,
                        state.show_all,
                        actions_for(&self.home),
                    );
                    state.shown = new_shown;
                    state.tools_picker = new_picker;
                    return false;
                }
                match state.tools_picker.handle(key) {
                    Some(Exit::Quit) => return true,
                    Some(Exit::Accept(rows)) => {
                        let tools: Vec<_> =
                            rows.iter().map(|&r| state.report.tools[state.shown[r]].clone()).collect();
                        let report_clone = state.report.clone();
                        state.stage = ToolsStage::LoadingPlan { started: Instant::now() };
                        worker::spawn_tool_plan(self.tx.clone(), self.home.clone(), report_clone, tools);
                    }
                    Some(Exit::Back) | None => {}
                }
            }
            ToolsStage::LoadingPlan { .. } => {
                if key.code == KeyCode::Char('q') {
                    return true;
                }
            }
            ToolsStage::PickingItems(items_state) => match items_state.picker.handle(key) {
                Some(Exit::Quit) => return true,
                Some(Exit::Back) => {
                    state.stage = ToolsStage::PickingTools;
                }
                Some(Exit::Accept(chosen)) => {
                    self.modal = Some(modal_for_tools(
                        &state.report,
                        &items_state.plans,
                        &items_state.items,
                        &chosen,
                    ));
                }
                None => {}
            },
        }
        false
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame) {
        let [nav, banner_row, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(frame.area());

        let mut spans = vec![Span::styled(" cmac ", Style::new().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)), Span::raw(" ")];
        for tab in Tab::ALL {
            let style = if tab == self.tab {
                Style::new().fg(Color::Black).bg(Color::Magenta).add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(Color::Gray)
            };
            spans.push(Span::styled(format!(" {} ", tab.label()), style));
            spans.push(Span::raw(" "));
        }
        frame.render_widget(Line::from(spans), nav);

        let banner_text = if let Some(started) = self.applying {
            let frames = ["|", "/", "-", "\\"];
            let f = frames[(started.elapsed().as_millis() / 120) as usize % frames.len()];
            Line::from(format!(" {f} Applying changes...")).fg(Color::Cyan)
        } else if let Some(msg) = &self.banner {
            Line::from(format!(" {msg}")).fg(Color::Yellow)
        } else {
            Line::from(" Tab / 1-6 switch tabs · r refresh · q quit").fg(Color::DarkGray)
        };
        frame.render_widget(banner_text, banner_row);

        match self.tab {
            Tab::Status => draw_status_tab(frame, body, &self.status),
            Tab::Clean => match &mut self.clean {
                LoadState::Idle => {}
                LoadState::Loading { started, progress } => {
                    draw_loading(frame, body, "Scanning cleanable categories", *started, Some(progress));
                }
                LoadState::Error(e) => draw_error(frame, body, e),
                LoadState::Ready(s) if s.plan.items.is_empty() => {
                    let mut notes: Vec<String> = s
                        .plan
                        .skipped
                        .iter()
                        .map(|sk| format!("skipped {}: {}", sk.what, sk.reason))
                        .collect();
                    for p in &s.missing_projects {
                        notes.push(format!("configured project folder not found: {}", p.display()));
                    }
                    draw_empty_notice(frame, body, "Nothing to clean right now.", &notes);
                }
                LoadState::Ready(s) => s.picker.draw_in(frame, body),
            },
            Tab::Scan => match &mut self.scan {
                LoadState::Idle => {}
                LoadState::Loading { started, progress } => {
                    draw_loading(frame, body, "Scanning home folder", *started, Some(progress));
                }
                LoadState::Error(e) => draw_error(frame, body, e),
                LoadState::Ready(s) => s.browser.draw_in(frame, body),
            },
            Tab::Apps => match &mut self.apps {
                LoadState::Idle => {}
                LoadState::Loading { started, progress } => {
                    draw_loading(frame, body, "Inspecting installed apps", *started, Some(progress));
                }
                LoadState::Error(e) => draw_error(frame, body, e),
                LoadState::Ready(state) => match &mut state.stage {
                    AppsStage::PickingApps if state.apps.is_empty() => {
                        draw_empty_notice(frame, body, "No installed apps found.", &[]);
                    }
                    AppsStage::PickingApps => state.apps_picker.draw_in(frame, body),
                    AppsStage::LoadingPlan { started, progress } => {
                        draw_loading(frame, body, "Collecting app files", *started, Some(progress));
                    }
                    AppsStage::PickingFiles(files) => files.picker.draw_in(frame, body),
                },
            },
            Tab::Tools => match &mut self.tools {
                LoadState::Idle => {}
                LoadState::Loading { started, .. } => {
                    draw_loading(frame, body, "Asking package managers", *started, None);
                }
                LoadState::Error(e) => draw_error(frame, body, e),
                LoadState::Ready(state) => match &mut state.stage {
                    ToolsStage::PickingTools if state.report.tools.is_empty() => {
                        draw_empty_notice(frame, body, "No command-line tools found.", &[]);
                    }
                    ToolsStage::PickingTools => state.tools_picker.draw_in(frame, body),
                    ToolsStage::LoadingPlan { started } => {
                        draw_loading(frame, body, "Inspecting tool files", *started, None);
                    }
                    ToolsStage::PickingItems(items_state) => items_state.picker.draw_in(frame, body),
                },
            },
            Tab::Undo => match &mut self.undo {
                LoadState::Idle => {}
                LoadState::Loading { started, .. } => {
                    draw_loading(frame, body, "Reading history and Trash", *started, None);
                }
                LoadState::Error(e) => draw_error(frame, body, e),
                LoadState::Ready(s) if s.plan.items.is_empty() => {
                    let skipped: Vec<String> = s.plan.skipped.iter().map(|sk| format!("skipped {}: {}", sk.what, sk.reason)).collect();
                    draw_empty_notice(frame, body, "Nothing in the Trash from recent cmac runs.", &skipped);
                }
                LoadState::Ready(s) => s.picker.draw_in(frame, body),
            },
        }

        if let Some(modal) = &self.modal {
            modal::draw_modal(frame, frame.area(), modal);
        }
    }
}
