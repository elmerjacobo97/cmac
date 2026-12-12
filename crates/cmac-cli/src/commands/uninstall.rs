//! `cmac uninstall`, including `--orphans`.

use anyhow::{Context, Result, bail};
use cmac_api::CleanOutput;
use cmac_core::app::{Guarded, apply_orphans, apply_uninstall, plan_orphans, plan_uninstall};
use cmac_core::domain::{CleanReport, PlanItem};
use cmac_infra_macos::{MacAppInspector, MacTrasher, StdFileSystem};

use crate::cli::UninstallArgs;
use crate::render;

use super::*;

pub fn run_uninstall(args: UninstallArgs) -> Result<()> {
    if args.run.interactive && !args.orphans {
        return pick_uninstall(args);
    }
    let home = home()?;
    let a = &args.run;
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());

    if args.orphans {
        if a.apply && a.ids.is_empty() && !a.interactive {
            bail!("--orphans --apply needs --ids: pick the items to remove from a dry run (they are not guaranteed to be unused)");
        }
        let mut ignore = ignore_list(&home)?;
        let mut plan = with_progress(a.json, |p| plan_orphans(&StdFileSystem, &MacAppInspector, &home, ids, p))?;
        ignore.filter(&mut plan);
        let detail = |_: &PlanItem| "No installed app claims it. A tool or an app elsewhere may still use it.".to_string();
        if a.interactive {
            if !pick_items("Select orphaned data to remove", &mut plan, None, detail)? {
                return Ok(());
            }
            ignore = ignore_list(&home)?;
            ignore.filter(&mut plan);
        }
        run_flow(
            "orphans",
            a,
            &plan,
            &|verbose| {
                render::clean_plan(&plan, verbose);
                if !plan.items.is_empty() {
                    println!(" These belong to no app in /Applications or ~/Applications. Check each one: a command-line tool,");
                    println!(" a helper or an app installed elsewhere may still use it.");
                    if !a.interactive {
                        println!(" Pick them with --ids or -i.");
                    }
                }
            },
            &|report| match report {
                None => CleanOutput::dry_run(&plan).command("orphans"),
                Some(r) => CleanOutput::applied(&plan, r).command("orphans"),
            },
            &|d| apply_orphans(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &plan, d),
        )?;
        return Ok(());
    }

    let query = app_query(args.app.as_deref().unwrap_or_default())?;
    let ignore = ignore_list(&home)?;
    let mut up = with_progress(a.json, |p| plan_uninstall(&StdFileSystem, &MacAppInspector, &home, &query, ids, p))?;
    ignore.filter_uninstall(&mut up);
    if a.apply && up.running {
        bail!("{} is running; quit it first, then run the command again", up.app.name);
    }
    let report = run_flow(
        "uninstall",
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
        &|d| apply_uninstall(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &up, d),
    )?;
    if let Some(r) = report
        && !a.json
    {
        launch_agents_note(&r);
    }
    Ok(())
}

/// Paths are resolved so `./Foo.app` or a trailing slash still match the installed bundle.
pub(super) fn app_query(query: &str) -> Result<String> {
    if !query.contains('/') {
        return Ok(query.to_string());
    }
    let path = std::fs::canonicalize(query).with_context(|| format!("invalid path: {query}"))?;
    Ok(path.to_string_lossy().into_owned())
}

pub(super) fn launch_agents_note(r: &CleanReport) {
    if r.outcomes.iter().any(|o| o.outcome.is_done() && o.item.category.id == "app-launch-agents") {
        println!(" Removed launch agents stay loaded until you log out (or `launchctl bootout gui/$UID <plist>`).");
    }
}
