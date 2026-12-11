use anyhow::{Result, bail};
use cmac_api::UndoOutput;
use cmac_core::app::{UndoOptions, apply_undo, plan_undo};
use cmac_infra_macos::{FileHistory, MacRestorer, StdFileSystem};
use std::io::IsTerminal;
use std::time::SystemTime;

use crate::cli::UndoArgs;
use crate::{confirm, render};

use super::*;

pub fn run_undo(a: UndoArgs) -> Result<()> {
    let fs = StdFileSystem;
    let log = FileHistory::in_home(&home()?);
    let plan = plan_undo(&fs, &log, &UndoOptions { runs: a.runs as usize, ids: a.ids.clone() })?;
    let print_json = |o: UndoOutput| -> Result<()> {
        println!("{}", serde_json::to_string_pretty(&o)?);
        Ok(())
    };

    if !a.apply || plan.items.is_empty() {
        if a.json {
            return print_json(UndoOutput::new(&plan, a.apply.then_some(&[][..])));
        }
        render::undo_plan(&plan, a.verbose, SystemTime::now());
        if !plan.items.is_empty() {
            println!("\n Dry run: nothing was changed. Re-run with --apply to put these items back.");
        }
        return Ok(());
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
        render::undo_plan(&plan, a.verbose, SystemTime::now());
    }
    if !a.yes && !confirm::yes_no(&format!("\n Put {} items back where they were?", plan.items.len())) {
        println!(" Cancelled. Nothing was changed.");
        return Ok(());
    }
    let results = apply_undo(&fs, &MacRestorer, &plan);
    if a.json {
        print_json(UndoOutput::new(&plan, Some(&results)))
    } else {
        render::undo_report(&results);
        Ok(())
    }
}
