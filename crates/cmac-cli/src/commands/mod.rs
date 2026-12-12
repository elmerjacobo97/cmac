//! One file per command; here, what they share.

mod flow;
mod pick;
mod prune;
mod inspect;
mod clean;
mod completion;
mod doctor;
mod uninstall;
mod uninstall_pick;
mod files;
mod agents;
mod skill_cmd;
mod status;
mod tools;
mod tools_pick;
mod undo;
mod ignore;

pub use agents::run_agents;
pub use clean::run_clean;
pub use completion::run_completion;
pub(crate) use doctor::run_doctor_report;
pub use doctor::run_doctor;
pub use files::{run_dupes, run_installer, run_large};
pub(crate) use ignore::add_path_to_ignore;
pub use ignore::run_ignore;
pub use inspect::{run_apps, run_history, run_scan, run_stats};
pub use prune::run_prune;
pub use skill_cmd::run_skill;
pub use status::run_status;
pub use tools::run_tools;
pub use undo::run_undo;
pub use uninstall::run_uninstall;

use anyhow::{Context, Result};
use cmac_core::app::{Config, IgnoreList, all_category_ids};
use cmac_core::domain::Disposal;
use cmac_core::ports::{NoProgress, ProgressSink};
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{config_path, ignore_path, read_config_file, read_ignore_file};
use flow::run_flow;
use pick::pick_items;
use std::io::IsTerminal;
use std::path::PathBuf;
use uninstall::{app_query, launch_agents_note};
use uninstall_pick::pick_uninstall;
use tools_pick::pick_tools;

use crate::cli::ApplyArgs;
use crate::render;

pub(crate) fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?))
}

/// Runs `f` with a spinner on an interactive terminal (never in JSON mode).
pub(super) fn with_progress<T>(json: bool, f: impl FnOnce(&dyn ProgressSink) -> T) -> T {
    if !json && std::io::stderr().is_terminal() {
        let spinner = render::Spinner::new();
        let r = f(&spinner);
        spinner.finish();
        r
    } else {
        f(&NoProgress)
    }
}

/// Spinner with a fixed message for steps that report no progress.
pub(super) fn busy<T>(json: bool, msg: &str, f: impl FnOnce() -> T) -> T {
    if json || !std::io::stderr().is_terminal() {
        return f();
    }
    let b = render::Busy::new(msg);
    let r = f();
    b.finish();
    r
}

pub(super) fn canonical_dirs(dirs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    dirs.iter()
        .map(|d| std::fs::canonicalize(d).with_context(|| format!("invalid path: {}", d.display())))
        .collect()
}

/// The user's ignore list. Any problem with it stops the command: better to remove
/// nothing than to run without the protection the user asked for.
pub(crate) fn ignore_list(home: &std::path::Path) -> Result<IgnoreList> {
    let path = ignore_path(home);
    let context = || format!("stopping: cannot use the ignore list {}", path.display());
    match read_ignore_file(home).with_context(context)? {
        Some(text) => IgnoreList::parse(&text, home).with_context(context),
        None => Ok(IgnoreList::default()),
    }
}

/// The user's persistent configuration (`~/.config/cmac/config.toml`).
/// Any parse or I/O error stops the command rather than silently dropping settings.
pub(crate) fn load_config(home: &std::path::Path) -> Result<Config> {
    let path = config_path(home);
    let context = || format!("stopping: cannot use config {}", path.display());
    match read_config_file(home).with_context(context)? {
        Some(text) => Config::parse(&text, home, &all_category_ids(CATALOG)).with_context(context),
        None => Ok(Config::default()),
    }
}

/// Uses explicit `--projects` strictly, else falls back to `config.projects` (separating unmounted/missing paths).
pub(crate) fn resolve_project_roots(
    cli_projects: &[PathBuf],
    config: &Config,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    if !cli_projects.is_empty() {
        return Ok((canonical_dirs(cli_projects)?, Vec::new()));
    }
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for p in &config.projects {
        match std::fs::canonicalize(p) {
            Ok(canon) => {
                if !found.contains(&canon) {
                    found.push(canon);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(p.clone()),
            Err(e) => {
                return Err(e).with_context(|| format!("invalid configured project path: {}", p.display()));
            }
        }
    }
    Ok((found, missing))
}

pub(super) fn disposal(a: &ApplyArgs) -> Disposal {
    if a.permanent { Disposal::Permanent } else { Disposal::Trash }
}
