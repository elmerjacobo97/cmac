mod cli;
mod render;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Cli, Command};
use cmac_api::{ScanOutput, StatsOutput};
use cmac_core::app::{ScanOptions, StatsOptions, scan, stats};
use cmac_core::rules::CATALOG;
use cmac_core::ports::NoProgress;
use cmac_infra_macos::StdFileSystem;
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
    }
    Ok(())
}
