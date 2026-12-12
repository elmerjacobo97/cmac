//! The dry run / confirm / apply sequence shared by every command that removes things.

use anyhow::{Result, bail};
use cmac_api::{CleanOutput, VolumeDto};
use cmac_core::app::{record_history, rotate_history};
use cmac_core::domain::{CleanPlan, CleanReport, Disposal, Size};
use cmac_core::rules::prune::task_for;
use cmac_core::rules::tools::PACKAGE;
use cmac_infra_macos::{FileHistory, volumes_of};
use std::io::IsTerminal;
use std::time::SystemTime;

use crate::cli::ApplyArgs;
use crate::{confirm, render};

use super::*;

/// Dry run, or confirm and apply. Shared by every command that removes things.
/// Returns the report when something was applied.
pub(super) fn run_flow(
    command: &str,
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
    // What was picked on screen is meant to be removed: show all of it, then confirm.
    let applying = a.apply || a.interactive;
    let verbose = a.verbose || a.interactive;
    // `prune` tasks never use the Trash either.
    let tasks = plan.items.iter().filter(|i| task_for(i.category.id).is_some()).count();
    // Items a package manager uninstalls: not recoverable, and worth saying so.
    let packages = plan.items.iter().filter(|i| i.category.id == PACKAGE.id).count();

    if !applying {
        if a.json {
            print_json(output(None))?;
        } else {
            show_plan(a.verbose);
            if !plan.items.is_empty() {
                let then = match packages {
                    _ if tasks > 0 => "run the `safe` tasks (add --ids to choose)",
                    0 => "move these items to the Trash",
                    _ => "uninstall (data is kept unless you pass its id with --ids)",
                };
                println!("\n Dry run: nothing was changed. Re-run with --apply to {then}.");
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
        show_plan(verbose);
    }
    if !a.yes {
        let (n, size) = (plan.items.len(), Size(plan.total()));
        let ok = match disposal {
            _ if tasks > 0 => {
                let ask = format!("\n Run {tasks} prune task(s). What they remove does not go to the Trash.");
                confirm::typed(&ask, "prune")
            }
            _ if packages > 0 => {
                let rest = match (plan.items.len() - packages, disposal) {
                    (0, _) => String::new(),
                    (n, Disposal::Trash) => format!(" {n} other items go to the Trash."),
                    (n, Disposal::Permanent) => format!(" {n} other items are PERMANENTLY deleted."),
                };
                let ask = format!(
                    "\n Uninstall {packages} tool(s) with their package manager. They do not go to the Trash.{rest}"
                );
                confirm::typed(&ask, "uninstall")
            }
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

    let paths: Vec<&std::path::Path> = plan.items.iter().map(|i| i.path.as_path()).collect();
    let before = volumes_of(&paths);
    let report = apply(disposal);
    // The items are gone now, so measure again by mount point.
    let after = volumes_of(&before.iter().map(|v| v.mount.as_str()).collect::<Vec<_>>());
    let volumes: Vec<VolumeDto> = before
        .iter()
        .filter_map(|b| {
            let a = after.iter().find(|a| a.mount == b.mount)?;
            Some(VolumeDto { mount: b.mount.clone(), free_bytes_before: b.free_bytes, free_bytes_after: a.free_bytes })
        })
        .collect();
    // The items are already gone: a history that cannot be written is a warning, not a failure.
    let home = home()?;
    let log = FileHistory::in_home(&home);
    let now = SystemTime::now();
    if let Err(e) = record_history(&log, command, &report, now) {
        eprintln!("warning: could not write the history to {}: {e}", log.path().display());
    } else if let Ok(cfg) = load_config(&home)
        && (cfg.history_max_days.is_some() || cfg.history_max_runs.is_some())
        && let Err(e) = rotate_history(&log, cfg.history_max_days, cfg.history_max_runs, now)
    {
        eprintln!("warning: could not rotate the history at {}: {e}", log.path().display());
    }
    if a.json {
        let mut out = output(Some(&report));
        out.volumes = Some(volumes);
        print_json(out)?;
    } else {
        render::clean_report(&report);
        // A package manager frees space right away.
        let freed = if packages > 0 { Disposal::Permanent } else { report.disposal };
        render::free_space(&volumes, freed);
    }
    Ok(Some(report))
}
