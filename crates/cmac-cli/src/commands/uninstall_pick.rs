//! `cmac uninstall -i`.

use anyhow::{Result, bail};
use cmac_api::CleanOutput;
use cmac_core::app::{Guarded, IGNORED_REASON, apply_uninstall, list_apps, plan_uninstall, uninstall_blocks};
use cmac_core::domain::{CleanPlan, CleanReport, Risk, Size, UninstallPlan};
use cmac_infra_macos::{MacAppInspector, MacTrasher, StdFileSystem};
use std::time::SystemTime;

use crate::cli::UninstallArgs;
use crate::{picker, render};

use super::*;

/// `uninstall -i`: pick apps (unless one was named), then the files to remove, then
/// confirm once. The screens only narrow the plans; `apply_uninstall` checks as always.
pub(super) fn pick_uninstall(args: UninstallArgs) -> Result<()> {
    let home = home()?;
    let ignore = ignore_list(&home)?;
    let named = args.app.as_deref().map(app_query).transpose()?;
    let cancelled = || println!(" Cancelled. Nothing was changed.");

    let mut apps = Vec::new();
    let mut app_list = None;
    if named.is_none() {
        let report = with_progress(false, |p| list_apps(&StdFileSystem, &MacAppInspector, &home, p));
        apps = report.apps;
        if apps.is_empty() {
            println!(" No apps to show.");
            return Ok(());
        }
        let now = SystemTime::now();
        let rows = apps
            .iter()
            .zip(uninstall_blocks(&MacAppInspector, &apps))
            .map(|(a, block)| picker::Row {
                label: a.name.clone(),
                path: Some(a.path.clone()),
                size: a.size + a.leftover_size,
                date: a.last_active,
                note: render::ago(a.last_active, now),
                detail: format!(
                    "{}{} · app {} + data {}",
                    render::display_name(&a.path),
                    a.version.as_deref().map(|v| format!(" · version {v}")).unwrap_or_default(),
                    Size(a.size),
                    Size(a.leftover_size)
                ),
                locked: ignore.protects(&a.path).then_some(IGNORED_REASON).or(block).map(str::to_string),
                safe: false,
                selected: false,
            })
            .collect();
        app_list = Some(
            picker::Picker::new("Select apps to remove", rows)
                .with_actions(Box::new(picker::MacActions::new(home.clone()))),
        );
    }

    let (ups, plan) = loop {
        let queries: Vec<String> = match app_list.as_mut() {
            None => named.clone().into_iter().collect(),
            Some(list) => match list.run()? {
                picker::Exit::Accept(chosen) => {
                    chosen.iter().map(|&i| apps[i].path.to_string_lossy().into_owned()).collect()
                }
                picker::Exit::Back | picker::Exit::Quit => {
                    cancelled();
                    return Ok(());
                }
            },
        };

        let mut ignore = ignore_list(&home)?;
        let mut ups: Vec<UninstallPlan> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for query in &queries {
            let mut up = with_progress(false, |p| plan_uninstall(&StdFileSystem, &MacAppInspector, &home, query, None, p))?;
            ignore.filter_uninstall(&mut up);
            if up.running {
                bail!("{} is running; quit it first, then run the command again", up.app.name);
            }
            // Two chosen apps must not list the same path twice.
            up.plan.items.retain(|i| seen.insert(i.path.clone()));
            ups.push(up);
        }

        let items: Vec<(usize, &cmac_core::domain::PlanItem)> =
            ups.iter().enumerate().flat_map(|(n, u)| u.plan.items.iter().map(move |i| (n, i))).collect();
        if items.is_empty() {
            for up in &ups {
                render::clean_plan(&up.plan, true);
            }
            return Ok(());
        }
        let rows = items
            .iter()
            .map(|(n, i)| picker::Row {
                label: render::display_name(&i.path),
                path: Some(i.path.clone()),
                size: i.size,
                date: None,
                note: i.category.risk.as_str().to_string(),
                detail: format!("{} · {} · {}", ups[*n].app.name, i.category.name, i.category.hint),
                locked: None,
                safe: i.category.risk == Risk::Safe,
                selected: i.category.risk == Risk::Safe,
            })
            .collect();
        let mut files = picker::Picker::new("Select files to remove", rows)
            .paths()
            .with_back(app_list.is_some())
            .with_actions(Box::new(picker::MacActions::new(home.clone())));
        match files.run()? {
            picker::Exit::Accept(chosen) => {
                ignore = ignore_list(&home)?;
                let ids: std::collections::HashSet<String> = chosen.iter().map(|&i| items[i].1.id.clone()).collect();
                for up in &mut ups {
                    up.plan.items.retain(|i| ids.contains(&i.id));
                    ignore.filter_uninstall(up);
                }
                ups.retain(|u| !u.plan.items.is_empty());
                let plan = CleanPlan {
                    items: ups.iter().flat_map(|u| u.plan.items.clone()).collect(),
                    skipped: ups.iter().flat_map(|u| u.plan.skipped.clone()).collect(),
                };
                break (ups, plan);
            }
            picker::Exit::Back if app_list.is_some() => continue,
            picker::Exit::Back | picker::Exit::Quit => {
                cancelled();
                return Ok(());
            }
        }
    };

    // The choice was made on screen: apply it, after showing all of it and asking once.
    let report = run_flow(
        "uninstall",
        &args.run,
        &plan,
        &|verbose| {
            for up in &ups {
                render::app_header(&up.app, false);
            }
            render::clean_plan(&plan, verbose);
        },
        &|report| match report {
            None => CleanOutput::dry_run(&plan),
            Some(r) => CleanOutput::applied(&plan, r),
        },
        &|d| {
            let trasher = Guarded::new(MacTrasher::new(), &ignore);
            let outcomes = ups
                .iter()
                .flat_map(|up| apply_uninstall(&StdFileSystem, &MacAppInspector, &trasher, &home, up, d).outcomes)
                .collect();
            CleanReport { disposal: d, outcomes }
        },
    )?;
    if let Some(r) = report {
        launch_agents_note(&r);
    }
    Ok(())
}
