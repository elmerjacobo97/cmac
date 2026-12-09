mod cli;
mod confirm;
mod render;

use anyhow::{Context, Result, bail};
use clap::Parser;
use cli::{Cli, CleanArgs, Command};
use cmac_api::{CleanOutput, ScanOutput, StatsOutput};
use cmac_core::app::{ScanOptions, Selection, StatsOptions, apply_clean, plan_clean, scan, stats};
use cmac_core::domain::Disposal;
use cmac_core::ports::NoProgress;
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{MacTrasher, StdFileSystem};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::SystemTime;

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
    }
    Ok(())
}

fn run_clean(args: CleanArgs) -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
    let mut projects = Vec::new();
    for p in &args.projects {
        projects.push(std::fs::canonicalize(p).with_context(|| format!("invalid path: {}", p.display()))?);
    }
    let disposal = if args.permanent { Disposal::Permanent } else { Disposal::Trash };
    let sel = Selection {
        categories: args.categories.clone(),
        ids: (!args.ids.is_empty()).then(|| args.ids.clone()),
        projects: projects.clone(),
        older_than_days: args.older_than_days,
        disposal,
        now: SystemTime::now(),
    };

    let plan = if !args.json && std::io::stderr().is_terminal() {
        let spinner = render::Spinner::new();
        let r = plan_clean(&StdFileSystem, &home, CATALOG, &sel, &spinner);
        spinner.finish();
        r
    } else {
        plan_clean(&StdFileSystem, &home, CATALOG, &sel, &NoProgress)
    }?;

    if !args.apply {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&CleanOutput::dry_run(&plan))?);
        } else {
            render::clean_plan(&plan, args.verbose);
            if !plan.items.is_empty() {
                println!("\n Dry run: nothing was changed. Re-run with --apply to move these items to the Trash.");
            }
        }
        return Ok(());
    }

    if plan.items.is_empty() {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&CleanOutput::applied(&plan, &empty_report(disposal)))?);
        } else {
            render::clean_plan(&plan, false);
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
    }
    if !args.json {
        render::clean_plan(&plan, args.verbose);
    }
    if !args.yes {
        let what = match disposal {
            Disposal::Trash => format!("Move {} items ({}) to the Trash?", plan.items.len(), cmac_core::domain::Size(plan.total())),
            Disposal::Permanent => format!(
                "PERMANENTLY delete {} items ({}). This cannot be undone.",
                plan.items.len(),
                cmac_core::domain::Size(plan.total())
            ),
        };
        let ok = match disposal {
            Disposal::Trash => confirm::yes_no(&format!("\n {what}")),
            Disposal::Permanent => confirm::typed(&format!("\n {what}"), "delete"),
        };
        if !ok {
            println!(" Cancelled. Nothing was changed.");
            return Ok(());
        }
    }

    let report = apply_clean(&StdFileSystem, &MacTrasher::new(), &home, &projects, CATALOG, &plan, disposal);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&CleanOutput::applied(&plan, &report))?);
    } else {
        render::clean_report(&report);
    }
    Ok(())
}

fn empty_report(disposal: Disposal) -> cmac_core::domain::CleanReport {
    cmac_core::domain::CleanReport { disposal, outcomes: Vec::new() }
}
