//! Commands over files in folders: `dupes`, `large` and `installer`.

use anyhow::{Result, bail};
use cmac_api::{CleanOutput, VolumeDto};
use cmac_core::app::{
    DupeKeep, DupeOptions, Guarded, LargeOptions, apply_dupe_clones, apply_dupes, apply_installers, apply_large,
    plan_dupes_with, plan_installers, plan_large,
};
use cmac_core::domain::{CleanReport, Disposal, PlanItem};
use cmac_core::rules::files::INSTALLER_DIRS;
use cmac_infra_macos::{Blake3Hasher, MacAppInspector, MacFileCloner, MacTrasher, StdFileSystem, volumes_of};
use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

use crate::cli::{DupesArgs, InstallerArgs, LargeArgs};
use crate::confirm;
use crate::render;

use super::*;

pub fn run_dupes(args: DupesArgs) -> Result<()> {
    let home = home()?;
    let roots = canonical_dirs(&args.dirs)?;
    let prefer = args.prefer.as_ref().map(|p| canonical_dirs(std::slice::from_ref(p))).transpose()?.map(|p| p[0].clone());
    if prefer.as_ref().is_some_and(|p| !p.is_dir()) { bail!("--prefer must be a folder"); }
    if prefer.as_ref().is_some_and(|p| !roots.iter().any(|root| p.starts_with(root))) {
        bail!("--prefer must be inside one of the searched folders");
    }
    let a = &args.run;
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let mut ignore = ignore_list(&home)?;
    let mut dp = busy(a.json, "Looking for duplicates", || {
        plan_dupes_with(&StdFileSystem, &Blake3Hasher, &home, &roots, args.min_size.bytes(), ids,
            DupeOptions { keep: args.keep.map(|k| match k {
                crate::cli::DupeKeep::Oldest => DupeKeep::Oldest,
                crate::cli::DupeKeep::Newest => DupeKeep::Newest,
                crate::cli::DupeKeep::Shortest => DupeKeep::Shortest,
            }).unwrap_or(DupeKeep::Balanced), prefer: prefer.as_deref() })
    })?;
    ignore.filter(&mut dp.plan);
    if a.interactive {
        let kept: HashMap<&Path, &Path> =
            dp.groups.iter().flat_map(|g| g.copies.iter().map(move |c| (c.as_path(), g.keep.as_path()))).collect();
        let detail = |i: &PlanItem| match kept.get(i.path.as_path()) {
            Some(keep) => format!("Same content as {}, which is kept", render::display_name(keep)),
            None => i.category.hint.to_string(),
        };
        let title = if args.clone { "Select duplicate copies to clone" } else { "Select duplicate copies to remove" };
        if !pick_items(title, &mut dp.plan, None, detail)? {
            return Ok(());
        }
        ignore = ignore_list(&home)?;
        ignore.filter(&mut dp.plan);
    }
    if args.clone {
        return run_dupe_clone_flow(a, &dp, &home, &roots, &ignore);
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

fn run_dupe_clone_flow(
    args: &crate::cli::ApplyArgs,
    dp: &cmac_core::domain::DupesPlan,
    home: &Path,
    roots: &[std::path::PathBuf],
    ignore: &cmac_core::app::IgnoreList,
) -> Result<()> {
    let output = |report: Option<&CleanReport>| {
        let mut out = match report {
            Some(r) => CleanOutput::applied(&dp.plan, r).dupes(&dp.groups),
            None => CleanOutput::dry_run(&dp.plan).dupes(&dp.groups),
        };
        out.mode = if report.is_some() {
            "clone"
        } else {
            "clone-dry-run"
        };
        if report.is_some() {
            for result in &mut out.results {
                if result.status == "done" {
                    result.message = Some("APFS clone created; both file paths remain.".into());
                }
            }
        }
        out
    };
    let show_plan = || {
        if args.interactive
            || (dp.plan.items.is_empty() && !(dp.groups.is_empty() && dp.plan.skipped.is_empty()))
        {
            render::clean_plan(&dp.plan, args.verbose || args.interactive);
        } else {
            render::dupes(dp, args.verbose);
        }
        render::print_issues(&dp.issues);
    };
    let applying = args.apply || args.interactive;
    if !applying {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&output(None))?);
        } else {
            show_plan();
            if !dp.plan.items.is_empty() {
                println!(
                    "\n APFS clone mode keeps both paths; re-run with --apply --clone to replace duplicates safely."
                );
            }
        }
        return Ok(());
    }
    if dp.plan.items.is_empty() {
        if args.json {
            let empty = CleanReport {
                disposal: Disposal::Permanent,
                outcomes: Vec::new(),
            };
            println!("{}", serde_json::to_string_pretty(&output(Some(&empty)))?);
        } else {
            show_plan();
        }
        return Ok(());
    }
    if args.json && !args.yes {
        bail!("--json with --apply needs --yes (a prompt would corrupt the JSON output)");
    }
    if !args.yes && !std::io::stdin().is_terminal() {
        bail!("not running in a terminal: pass --yes to confirm non-interactively");
    }
    if !args.json {
        show_plan();
        if !args.yes
            && !confirm::typed(
                &format!(
                    "\n Replace {} duplicate file(s) with APFS clones? Both paths remain, metadata matches the kept file, and cmac undo cannot reverse it.",
                    dp.plan.items.len()
                ),
                "clone",
            )
        {
            println!(" Cancelled. Nothing was changed.");
            return Ok(());
        }
    }

    let paths: Vec<&Path> = dp.plan.items.iter().map(|i| i.path.as_path()).collect();
    let before = volumes_of(&paths);
    let report = apply_dupe_clones(
        &StdFileSystem,
        &Blake3Hasher,
        &Guarded::new(MacFileCloner::default(), ignore),
        home,
        roots,
        dp,
    );
    let after = volumes_of(&before.iter().map(|v| v.mount.as_str()).collect::<Vec<_>>());
    let volumes: Vec<VolumeDto> = before
        .iter()
        .filter_map(|b| {
            let a = after.iter().find(|a| a.mount == b.mount)?;
            Some(VolumeDto {
                mount: b.mount.clone(),
                free_bytes_before: b.free_bytes,
                free_bytes_after: a.free_bytes,
            })
        })
        .collect();
    if args.json {
        let mut out = output(Some(&report));
        out.volumes = Some(volumes);
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        render::dupe_clone_report(dp, &report);
        render::free_space(&volumes, Disposal::Permanent);
    }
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
    let mut ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Looking for large files", || plan_large(&StdFileSystem, &home, &roots, &opts, ids))?;
    ignore.filter(&mut plan);
    if a.interactive {
        if !pick_items("Select large files to remove", &mut plan, None, |i| i.category.hint.to_string())? {
            return Ok(());
        }
        ignore = ignore_list(&home)?;
        ignore.filter(&mut plan);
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
    let mut ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Looking for installers", || {
        plan_installers(&StdFileSystem, &MacAppInspector, &home, &roots, ids)
    })?;
    ignore.filter(&mut plan);
    if a.interactive {
        if !pick_items("Select installers to remove", &mut plan, None, |i| i.category.hint.to_string())? {
            return Ok(());
        }
        ignore = ignore_list(&home)?;
        ignore.filter(&mut plan);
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
