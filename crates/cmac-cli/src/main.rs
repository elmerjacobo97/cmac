mod cli;
mod render;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Cli, Command};
use cmac_api::ScanOutput;
use cmac_core::app::{ScanOptions, scan};
use cmac_core::ports::NoProgress;
use cmac_infra_macos::StdFileSystem;
use std::io::IsTerminal;

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Scan(args) => {
            let root = std::fs::canonicalize(&args.path)
                .with_context(|| format!("invalid path: {}", args.path.display()))?;
            let opts = ScanOptions { depth: args.depth, top_files: args.top };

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
                render::scan_report(&report, args.top);
            }
        }
    }
    Ok(())
}
