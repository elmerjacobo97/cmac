//! `cmac clean`.

use anyhow::{Context, Result};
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
    let mut projects = Vec::new();
    for p in &args.projects {
        projects.push(std::fs::canonicalize(p).with_context(|| format!("invalid path: {}", p.display()))?);
    }
    let a = &args.run;
    let sel = Selection {
        categories: args.categories.clone(),
        every_risk: a.interactive,
        ids: (!a.ids.is_empty()).then(|| a.ids.clone()),
        projects: projects.clone(),
        older_than_days: args.older_than_days,
        disposal: disposal(a),
        now: SystemTime::now(),
    };
    let ignore = ignore_list(&home)?;
    let mut plan = with_progress(a.json, |p| plan_clean(&StdFileSystem, &MacAppInspector, &home, CATALOG, &sel, p))?;
    ignore.filter(&mut plan);
    let hint = projects.is_empty().then_some("--projects <DIR> adds node_modules, target/, ...");
    if a.interactive && !pick_items("Select what to clean", &mut plan, hint, |i| i.category.hint.to_string())? {
        return Ok(());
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
