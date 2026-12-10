//! Commands that only read.

use anyhow::{Context, Result};
use cmac_api::{AppsOutput, HistoryOutput, ScanOutput, StatsOutput};
use cmac_core::app::{ScanOptions, StatsOptions, history, list_apps, scan, stats};
use cmac_core::domain::App;
use cmac_core::ports::NoProgress;
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{FileHistory, MacAppInspector, StdFileSystem};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::cli::{AppSort, AppsArgs, HistoryArgs};
use crate::cli::{ScanArgs, StatsArgs};
use crate::render;

use super::*;

pub fn run_scan(args: ScanArgs) -> Result<()> {
    let root = std::fs::canonicalize(&args.path)
        .with_context(|| format!("invalid path: {}", args.path.display()))?;
    let opts = ScanOptions {
        depth: args.depth,
        top_files: args.top,
        same_device: args.one_file_system,
        skip_paths: cmac_infra_macos::FIRMLINK_DUPLICATES.iter().map(PathBuf::from).collect(),
    };

    let report = if !args.json && std::io::stderr().is_terminal() {
        let spinner = render::Spinner::new();
        let r = scan(&StdFileSystem, &root, &opts, &spinner)?;
        spinner.finish();
        r
    } else {
        scan(&StdFileSystem, &root, &opts, &NoProgress)?
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&ScanOutput::from(&report))?);
    } else {
        render::scan_report(&report, args.top, args.all);
    }
    Ok(())
}

pub fn run_stats(args: StatsArgs) -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
    let mut projects = Vec::new();
    for p in &args.projects {
        projects.push(
            std::fs::canonicalize(p).with_context(|| format!("invalid path: {}", p.display()))?,
        );
    }
    let opts = StatsOptions { now: SystemTime::now(), projects };

    let report = if !args.json && std::io::stderr().is_terminal() {
        let spinner = render::Spinner::new();
        let r = stats(&StdFileSystem, &home, CATALOG, &opts, &spinner);
        spinner.finish();
        r
    } else {
        stats(&StdFileSystem, &home, CATALOG, &opts, &NoProgress)
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&StatsOutput::from(&report))?);
    } else {
        render::stats_report(&report, args.min_size.map_or(0, |s| s.bytes()), args.verbose);
    }
    Ok(())
}

pub fn run_apps(args: AppsArgs) -> Result<()> {
    let home = home()?;
    let report = with_progress(args.json, |p| list_apps(&StdFileSystem, &MacAppInspector, &home, p));
    let now = SystemTime::now();
    let mut apps: Vec<&App> = report.apps.iter().collect();
    let mut unknown = 0;
    if let Some(days) = args.unused_days {
        let cutoff = now.checked_sub(Duration::from_secs(days * 86_400)).unwrap_or(SystemTime::UNIX_EPOCH);
        unknown = apps.iter().filter(|a| a.last_active.is_none()).count();
        apps.retain(|a| a.last_active.is_some_and(|t| t < cutoff));
    }
    match args.sort {
        AppSort::Size => {}
        AppSort::Name => apps.sort_by_key(|a| a.name.to_lowercase()),
        // Oldest first; never-seen apps last.
        AppSort::LastUsed => apps.sort_by_key(|a| (a.last_active.is_none(), a.last_active)),
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&AppsOutput::new(&report, &apps))?);
    } else {
        render::apps_report(&report, &apps, now);
        if let Some(days) = args.unused_days
            && unknown > 0
        {
            println!(" {unknown} apps have no known last use and are not shown as unused (> {days} days).");
        }
    }
    Ok(())
}

pub fn run_history(args: HistoryArgs) -> Result<()> {
    let log = FileHistory::in_home(&home()?);
    let h = history(&log, args.limit).with_context(|| format!("cannot read {}", log.path().display()))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&HistoryOutput::from(&h))?);
    } else {
        render::history(&h, args.verbose, SystemTime::now());
    }
    Ok(())
}
