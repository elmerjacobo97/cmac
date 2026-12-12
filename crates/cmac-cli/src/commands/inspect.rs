//! Commands that only read.

use anyhow::{Context, Result, bail};
use cmac_api::{AppsOutput, CleanOutput, HistoryOutput, HistoryPruneOutput, ScanOutput, StatsOutput};
use cmac_core::app::{
    Guarded, HistoryFilter, HistoryPruneOptions, ScanOptions, StatsOptions, apply_explore,
    apply_history_prune, history_filtered, list_apps, parse_since, plan_explore, plan_history_prune,
    removable, scan, stats,
};
use cmac_core::domain::App;
use cmac_core::ports::NoProgress;
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{FileHistory, MacAppInspector, MacTrasher, StdFileSystem};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::picker::{Browser, Done};
use crate::cli::{ApplyArgs, AppSort, AppsArgs, HistoryAction, HistoryArgs, HistoryPruneArgs};
use crate::cli::{ScanArgs, StatsArgs};
use crate::{confirm, render};

use super::*;

pub fn run_scan(args: ScanArgs) -> Result<()> {
    let root = std::fs::canonicalize(&args.path)
        .with_context(|| format!("invalid path: {}", args.path.display()))?;
    if args.interactive {
        return explore(root, args.one_file_system);
    }
    let opts = ScanOptions {
        depth: args.depth,
        top_files: args.top,
        same_device: args.one_file_system,
        skip_paths: skip_paths(),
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

fn skip_paths() -> Vec<PathBuf> {
    cmac_infra_macos::FIRMLINK_DUPLICATES.iter().map(PathBuf::from).collect()
}

/// `scan -i`: browse the whole tree, then remove what was marked like any other command.
fn explore(root: PathBuf, same_device: bool) -> Result<()> {
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        bail!("-i needs a terminal");
    }
    let home = home()?;
    // Before the scan: a broken ignore list should stop the command at once.
    let mut ignore = ignore_list(&home)?;
    let opts = ScanOptions { depth: usize::MAX, top_files: 0, same_device, skip_paths: skip_paths() };
    let report = with_progress(false, |p| scan(&StdFileSystem, &root, &opts, p))?;

    let root_for_block = root.clone();
    let home_for_block = home.clone();
    let ignore_for_block = ignore.clone();
    let blocked = move |path: &Path| {
        removable(path, &root_for_block, &home_for_block)
            .err()
            .or_else(|| ignore_for_block.protects(path).then_some("on your ignore list"))
    };
    let Done::Remove(marked) = Browser::new(report.root, blocked)
        .with_actions(Box::new(crate::picker::MacActions::new(home.clone())))
        .run()?
    else {
        println!(" Nothing was changed.");
        render::print_issues(&report.issues);
        return Ok(());
    };

    ignore = ignore_list(&home)?;
    let mut plan = plan_explore(&home, &root, &marked);
    ignore.filter(&mut plan);
    // Marked on screen: show it all and ask. Always to the Trash, so `cmac undo` works.
    let a = ApplyArgs {
        ids: Vec::new(),
        apply: false,
        interactive: true,
        permanent: false,
        yes: false,
        json: false,
        verbose: false,
    };
    run_flow(
        "scan",
        &a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan),
            Some(r) => CleanOutput::applied(&plan, r),
        },
        &|d| {
            let trasher = Guarded::new(MacTrasher::new(), &ignore);
            apply_explore(&StdFileSystem, &MacAppInspector, &trasher, &home, &root, &plan, d)
        },
    )?;
    Ok(())
}

pub fn run_stats(args: StatsArgs) -> Result<()> {
    let home = home()?;
    let config = load_config(&home)?;
    let (projects, missing_projects) = resolve_project_roots(&args.projects, &config)?;
    let opts = StatsOptions {
        now: SystemTime::now(),
        projects,
        exclude_categories: config.exclude_categories,
    };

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
        let min_bytes = args.min_size.or(config.min_size).map_or(0, |s| s.bytes());
        render::stats_report(&report, min_bytes, args.verbose);
        for p in &missing_projects {
            eprintln!("note: configured project folder not found (skipped): {}", p.display());
        }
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
    if let Some(HistoryAction::Prune(prune_args)) = args.action {
        return run_history_prune(prune_args);
    }
    let now = SystemTime::now();
    let since = match args.since.as_deref() {
        Some(spec) => Some(parse_since(spec, now).map_err(anyhow::Error::msg)?),
        None => None,
    };
    let filter = HistoryFilter { commands: args.commands, since };
    let log = FileHistory::in_home(&home()?);
    let h = history_filtered(&log, args.limit, &filter)
        .with_context(|| format!("cannot read {}", log.path().display()))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&HistoryOutput::from(&h))?);
    } else {
        render::history(&h, args.verbose, filter.is_active(), now);
    }
    Ok(())
}

fn run_history_prune(args: HistoryPruneArgs) -> Result<()> {
    let home = home()?;
    let config = load_config(&home)?;
    let older_than_days = args.older_than_days.or(config.history_max_days);
    let keep_runs = args.keep.map(|n| n as usize).or(config.history_max_runs);
    let has_policy = older_than_days.is_some() || keep_runs.is_some();

    let log = FileHistory::in_home(&home);
    let plan = plan_history_prune(
        &log,
        &HistoryPruneOptions { older_than_days, keep_runs, now: SystemTime::now() },
    )
    .with_context(|| format!("cannot read {}", log.path().display()))?;

    if !args.apply {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&HistoryPruneOutput::dry_run(&plan))?);
        } else {
            render::history_prune(&plan, false, has_policy);
        }
        return Ok(());
    }

    if !plan.has_changes() {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&HistoryPruneOutput::applied(&plan))?);
        } else {
            render::history_prune(&plan, true, has_policy);
        }
        return Ok(());
    }

    if !args.yes {
        if args.json {
            bail!("--json with --apply needs --yes (a prompt would corrupt the JSON output)");
        }
        if !std::io::stdin().is_terminal() {
            bail!("not running in a terminal: pass --yes to confirm non-interactively");
        }
        render::history_prune(&plan, false, has_policy);
        if !confirm::yes_no("\n Rewrite the history log with these changes?") {
            println!(" Cancelled. Nothing was changed.");
            return Ok(());
        }
    }

    apply_history_prune(&log, &plan)
        .with_context(|| format!("cannot write {}", log.path().display()))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&HistoryPruneOutput::applied(&plan))?);
    } else {
        render::history_prune(&plan, true, has_policy);
    }
    Ok(())
}
