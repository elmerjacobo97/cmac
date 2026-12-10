//! Commands over files in folders: `dupes`, `large` and `installer`.

use anyhow::{Result, bail};
use cmac_api::CleanOutput;
use cmac_core::app::{
    Guarded, LargeOptions, apply_dupes, apply_installers, apply_large, plan_dupes, plan_installers, plan_large,
};
use cmac_core::domain::PlanItem;
use cmac_core::rules::files::INSTALLER_DIRS;
use cmac_infra_macos::{Blake3Hasher, MacAppInspector, MacTrasher, StdFileSystem};
use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

use crate::cli::{DupesArgs, InstallerArgs, LargeArgs};
use crate::render;

use super::*;

pub fn run_dupes(args: DupesArgs) -> Result<()> {
    let home = home()?;
    let roots = canonical_dirs(&args.dirs)?;
    let a = &args.run;
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let ignore = ignore_list(&home)?;
    let mut dp = busy(a.json, "Looking for duplicates", || {
        plan_dupes(&StdFileSystem, &Blake3Hasher, &home, &roots, args.min_size.bytes(), ids)
    })?;
    ignore.filter(&mut dp.plan);
    if a.interactive {
        let kept: HashMap<&Path, &Path> =
            dp.groups.iter().flat_map(|g| g.copies.iter().map(move |c| (c.as_path(), g.keep.as_path()))).collect();
        let detail = |i: &PlanItem| match kept.get(i.path.as_path()) {
            Some(keep) => format!("Same content as {}, which is kept", render::display_name(keep)),
            None => i.category.hint.to_string(),
        };
        if !pick_items("Select duplicate copies to remove", &mut dp.plan, None, detail)? {
            return Ok(());
        }
    }
    run_flow(
        "dupes",
        a,
        &dp.plan,
        &|verbose| {
            // After picking, list exactly the chosen copies rather than whole groups.
            if a.interactive {
                render::clean_plan(&dp.plan, verbose);
            } else {
                render::dupes(&dp, verbose);
            }
            render::print_issues(&dp.issues);
        },
        &|report| match report {
            None => CleanOutput::dry_run(&dp.plan).dupes(&dp.groups),
            Some(r) => CleanOutput::applied(&dp.plan, r).dupes(&dp.groups),
        },
        &|d| apply_dupes(&StdFileSystem, &Blake3Hasher, &Guarded::new(MacTrasher::new(), &ignore), &home, &roots, &dp, d),
    )?;
    Ok(())
}

pub fn run_large(args: LargeArgs) -> Result<()> {
    let home = home()?;
    let roots = canonical_dirs(&args.dirs)?;
    let a = &args.run;
    if a.apply && a.ids.is_empty() && !a.interactive {
        bail!("large --apply needs --ids: these are your files, pick them from a dry run");
    }
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let opts =
        LargeOptions { min_size: args.min_size.bytes(), older_than_days: args.older_than_days, now: SystemTime::now(), top: args.top };
    let ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Looking for large files", || plan_large(&StdFileSystem, &home, &roots, &opts, ids))?;
    ignore.filter(&mut plan);
    if a.interactive && !pick_items("Select large files to remove", &mut plan, None, |i| i.category.hint.to_string())? {
        return Ok(());
    }
    run_flow(
        "large",
        a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan).command("large"),
            Some(r) => CleanOutput::applied(&plan, r).command("large"),
        },
        &|d| apply_large(&StdFileSystem, &Guarded::new(MacTrasher::new(), &ignore), &home, &roots, &plan, d),
    )?;
    Ok(())
}

pub fn run_installer(args: InstallerArgs) -> Result<()> {
    let home = home()?;
    let roots = if args.dirs.is_empty() {
        canonical_dirs(&INSTALLER_DIRS.iter().map(|d| home.join(d)).filter(|d| d.is_dir()).collect::<Vec<_>>())?
    } else {
        canonical_dirs(&args.dirs)?
    };
    let a = &args.run;
    if a.apply && a.ids.is_empty() && !a.interactive {
        bail!("installer --apply needs --ids: these are your files, pick them from a dry run");
    }
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Looking for installers", || {
        plan_installers(&StdFileSystem, &MacAppInspector, &home, &roots, ids)
    })?;
    ignore.filter(&mut plan);
    if a.interactive && !pick_items("Select installers to remove", &mut plan, None, |i| i.category.hint.to_string())? {
        return Ok(());
    }
    run_flow(
        "installer",
        a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan).command("installer"),
            Some(r) => CleanOutput::applied(&plan, r).command("installer"),
        },
        &|d| apply_installers(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &roots, &plan, d),
    )?;
    Ok(())
}
