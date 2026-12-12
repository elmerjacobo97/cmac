//! `cmac clean`.

use anyhow::Result;
use cmac_api::CleanOutput;
use cmac_core::app::{Guarded, Selection, apply_clean, plan_clean};
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{MacAppInspector, MacTrasher, StdFileSystem};
use std::time::SystemTime;

use crate::cli::CleanArgs;
use crate::render;

use super::*;

pub fn run_clean(args: CleanArgs) -> Result<()> {
    let home = home()?;
    let config = load_config(&home)?;
    let (projects, missing_projects) = resolve_project_roots(&args.projects, &config)?;
    let a = &args.run;
    let sel = Selection {
        categories: args.categories.clone(),
        exclude_categories: config.exclude_categories,
        every_risk: a.interactive,
        ids: (!a.ids.is_empty()).then(|| a.ids.clone()),
        projects: projects.clone(),
        older_than_days: args.older_than_days.or(config.older_than_days),
        disposal: disposal(a),
        now: SystemTime::now(),
    };
    let mut ignore = ignore_list(&home)?;
    let mut plan = with_progress(a.json, |p| plan_clean(&StdFileSystem, &MacAppInspector, &home, CATALOG, &sel, p))?;
    ignore.filter(&mut plan);
    if !a.json && !missing_projects.is_empty() {
        for p in &missing_projects {
            eprintln!("note: configured project folder not found (skipped): {}", p.display());
        }
    }
    let hint = projects.is_empty().then_some("--projects <DIR> adds node_modules, target/, ...");
    if a.interactive {
        if !pick_items("Select what to clean", &mut plan, hint, |i| i.category.hint.to_string())? {
            return Ok(());
        }
        ignore = ignore_list(&home)?;
        ignore.filter(&mut plan);
    }
    run_flow(
        "clean",
        a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan),
            Some(r) => CleanOutput::applied(&plan, r),
        },
        &|d| apply_clean(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &projects, CATALOG, &plan, d),
    )?;
    Ok(())
}
