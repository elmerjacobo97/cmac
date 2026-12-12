//! `cmac status`.

use anyhow::Result;
use cmac_api::StatusOutput;
use cmac_core::app::{StatsOptions, status};
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{MacSystem, StdFileSystem};
use std::time::SystemTime;

use crate::cli::StatusArgs;
use crate::render;

use super::*;

pub fn run_status(args: StatusArgs) -> Result<()> {
    let home = home()?;
    let config = load_config(&home)?;
    let opts = StatsOptions {
        now: SystemTime::now(),
        projects: Vec::new(),
        exclude_categories: config.exclude_categories,
    };
    let report = with_progress(args.json, |progress| {
        status(&StdFileSystem, &MacSystem, &home, CATALOG, &opts, progress)
    });
    if args.json {
        println!("{}", serde_json::to_string_pretty(&StatusOutput::new(&report))?);
    } else {
        render::status_report(&report);
    }
    Ok(())
}
