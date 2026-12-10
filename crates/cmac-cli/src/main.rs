mod cli;
mod confirm;
mod render;

use anyhow::{Context, Result, bail};
use clap::Parser;
use cli::{AppSort, AppsArgs, ApplyArgs, Cli, CleanArgs, Command, UninstallArgs};
use cmac_api::{AppsOutput, CleanOutput, ScanOutput, StatsOutput};
use cmac_core::app::{
    ScanOptions, Selection, StatsOptions, apply_clean, apply_orphans, apply_uninstall, list_apps, plan_clean, plan_orphans,
    plan_uninstall, scan, stats,
};
use cmac_core::domain::{App, CleanPlan, CleanReport, Disposal, Outcome, Size};
use cmac_core::ports::{NoProgress, ProgressSink};
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{MacAppInspector, MacTrasher, StdFileSystem};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Scan(args) => {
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
        }
        Command::Stats(args) => {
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
        }
        Command::Clean(args) => run_clean(args)?,
        Command::Apps(args) => run_apps(args)?,
        Command::Uninstall(args) => run_uninstall(args)?,
    }
    Ok(())
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?))
}

/// Runs `f` with a spinner on an interactive terminal (never in JSON mode).
fn with_progress<T>(json: bool, f: impl FnOnce(&dyn ProgressSink) -> T) -> T {
    if !json && std::io::stderr().is_terminal() {
        let spinner = render::Spinner::new();
        let r = f(&spinner);
        spinner.finish();
        r
    } else {
        f(&NoProgress)
    }
}

fn run_clean(args: CleanArgs) -> Result<()> {
    let home = home()?;
    let mut projects = Vec::new();
    for p in &args.projects {
        projects.push(std::fs::canonicalize(p).with_context(|| format!("invalid path: {}", p.display()))?);
    }
    let a = &args.run;
    let sel = Selection {
        categories: args.categories.clone(),
        ids: (!a.ids.is_empty()).then(|| a.ids.clone()),
        projects: projects.clone(),
        older_than_days: args.older_than_days,
        disposal: disposal(a),
        now: SystemTime::now(),
    };
    let plan = with_progress(a.json, |p| plan_clean(&StdFileSystem, &home, CATALOG, &sel, p))?;
    run_flow(
        a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan),
            Some(r) => CleanOutput::applied(&plan, r),
        },
        &|d| apply_clean(&StdFileSystem, &MacTrasher::new(), &home, &projects, CATALOG, &plan, d),
    )?;
    Ok(())
}

fn run_apps(args: AppsArgs) -> Result<()> {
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

fn run_uninstall(args: UninstallArgs) -> Result<()> {
    let home = home()?;
    let a = &args.run;
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());

    if args.orphans {
        if a.apply && a.ids.is_empty() {
            bail!("--orphans --apply needs --ids: pick the items to remove from a dry run (they are not guaranteed to be unused)");
        }
        let plan = with_progress(a.json, |p| plan_orphans(&StdFileSystem, &MacAppInspector, &home, ids, p))?;
        run_flow(
            a,
            &plan,
            &|verbose| {
                render::clean_plan(&plan, verbose);
                if !plan.items.is_empty() {
                    println!(" These belong to no app in /Applications or ~/Applications. Check each one: a command-line tool,");
                    println!(" a helper or an app installed elsewhere may still use it. Pick them with --ids.");
                }
            },
            &|report| match report {
                None => CleanOutput::dry_run(&plan).command("orphans"),
                Some(r) => CleanOutput::applied(&plan, r).command("orphans"),
            },
            &|d| apply_orphans(&StdFileSystem, &MacAppInspector, &MacTrasher::new(), &home, &plan, d),
        )?;
        return Ok(());
    }

    let query = args.app.as_deref().unwrap_or_default();
    // Paths are resolved so `./Foo.app` or a trailing slash still match the installed bundle.
    let query = if query.contains('/') {
        std::fs::canonicalize(query).with_context(|| format!("invalid path: {query}"))?.to_string_lossy().into_owned()
    } else {
        query.to_string()
    };
    let up = with_progress(a.json, |p| plan_uninstall(&StdFileSystem, &MacAppInspector, &home, &query, ids, p))?;
    if a.apply && up.running {
        bail!("{} is running; quit it first, then run the command again", up.app.name);
    }
    let report = run_flow(
        a,
        &up.plan,
        &|verbose| {
            render::app_header(&up.app, up.running);
            render::clean_plan(&up.plan, verbose);
        },
        &|report| match report {
            None => CleanOutput::dry_run(&up.plan).uninstall(&up),
            Some(r) => CleanOutput::applied(&up.plan, r).uninstall(&up),
        },
        &|d| apply_uninstall(&StdFileSystem, &MacAppInspector, &MacTrasher::new(), &home, &up, d),
    )?;
    if let Some(r) = report
        && !a.json
        && r.outcomes.iter().any(|o| o.outcome == Outcome::Done && o.item.category.id == "app-launch-agents")
    {
        println!(" Removed launch agents stay loaded until you log out (or `launchctl bootout gui/$UID <plist>`).");
    }
    Ok(())
}

fn disposal(a: &ApplyArgs) -> Disposal {
    if a.permanent { Disposal::Permanent } else { Disposal::Trash }
}

/// Dry run, or confirm and apply. Shared by every command that removes things.
/// Returns the report when something was applied.
fn run_flow(
    a: &ApplyArgs,
    plan: &CleanPlan,
    show_plan: &dyn Fn(bool),
    output: &dyn Fn(Option<&CleanReport>) -> CleanOutput,
    apply: &dyn Fn(Disposal) -> CleanReport,
) -> Result<Option<CleanReport>> {
    let print_json = |o: CleanOutput| -> Result<()> {
        println!("{}", serde_json::to_string_pretty(&o)?);
        Ok(())
    };
    let disposal = disposal(a);

    if !a.apply {
        if a.json {
            print_json(output(None))?;
        } else {
            show_plan(a.verbose);
            if !plan.items.is_empty() {
                println!("\n Dry run: nothing was changed. Re-run with --apply to move these items to the Trash.");
            }
        }
        return Ok(None);
    }

    if plan.items.is_empty() {
        if a.json {
            print_json(output(Some(&CleanReport { disposal, outcomes: Vec::new() })))?;
        } else {
            show_plan(false);
        }
        return Ok(None);
    }

    if !a.yes {
        if a.json {
            bail!("--json with --apply needs --yes (a prompt would corrupt the JSON output)");
        }
        if !std::io::stdin().is_terminal() {
            bail!("not running in a terminal: pass --yes to confirm non-interactively");
        }
    }
    if !a.json {
        show_plan(a.verbose);
    }
    if !a.yes {
        let (n, size) = (plan.items.len(), Size(plan.total()));
        let ok = match disposal {
            Disposal::Trash => confirm::yes_no(&format!("\n Move {n} items ({size}) to the Trash?")),
            Disposal::Permanent => {
                confirm::typed(&format!("\n PERMANENTLY delete {n} items ({size}). This cannot be undone."), "delete")
            }
        };
        if !ok {
            println!(" Cancelled. Nothing was changed.");
            return Ok(None);
        }
    }

    let report = apply(disposal);
    if a.json {
        print_json(output(Some(&report)))?;
    } else {
        render::clean_report(&report);
    }
    Ok(Some(report))
}
