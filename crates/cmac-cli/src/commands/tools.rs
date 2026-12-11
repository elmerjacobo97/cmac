//! `cmac tools`: list them, or remove one.

use anyhow::{Result, bail};
use cmac_api::{CleanOutput, ToolsOutput};
use cmac_core::app::{Guarded, apply_tool, find_tool, list_tools, plan_tool, select_items};
use cmac_core::domain::{CleanPlan, CleanReport, Disposal, Tool, ToolsReport, Via};
use cmac_core::rules::tools::PACKAGE;
use cmac_infra_macos::{MacAppInspector, MacPackages, MacTrasher, StdFileSystem};

use crate::cli::{ToolSort, ToolVia, ToolsArgs};
use crate::render;

use super::*;

pub fn run_tools(args: ToolsArgs) -> Result<()> {
    let a = &args.run;
    if args.name.is_none() && !a.interactive && (a.apply || !a.ids.is_empty()) {
        bail!("name the tool to remove (`cmac tools <name> --apply`) or pick with -i");
    }
    let home = home()?;
    let report = read_tools(a.json, &home);
    if a.interactive {
        return pick_tools(&args, &report);
    }
    let Some(name) = &args.name else {
        return list(&args, &report);
    };
    let via = args.via.map(to_via);
    let tool = find_tool(&report.tools, name, via)?;
    let ignore = ignore_list(&home)?;
    let mut plan = plan_tool(&StdFileSystem, &MacAppInspector, &report.tools, tool)?;
    if a.apply || !a.ids.is_empty() {
        select_items(&mut plan, &a.ids)?;
    }
    ignore.filter(&mut plan);
    remove(a, &report, &[(tool, plan)])
}

pub(super) fn read_tools(json: bool, home: &std::path::Path) -> ToolsReport {
    let packages = MacPackages::in_home(home);
    let search: Vec<_> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    busy(json, "Asking package managers", || list_tools(&StdFileSystem, &packages, home, &search, &NoProgress))
}

fn list(args: &ToolsArgs, report: &ToolsReport) -> Result<()> {
    let mut tools: Vec<&Tool> = report.tools.iter().filter(|t| args.all || t.requested).collect();
    if let ToolSort::Name = args.sort {
        tools.sort_by_key(|t| t.name.to_lowercase());
    }
    if args.run.json {
        println!("{}", serde_json::to_string_pretty(&ToolsOutput::new(report, &tools))?);
    } else {
        render::tools_report(report, &tools);
    }
    Ok(())
}

/// Shows, confirms and applies the plans of the chosen tools as one run.
pub(super) fn remove(a: &ApplyArgs, report: &ToolsReport, chosen: &[(&Tool, CleanPlan)]) -> Result<()> {
    let home = home()?;
    let ignore = ignore_list(&home)?;
    let plan = CleanPlan {
        items: chosen.iter().flat_map(|(_, p)| p.items.clone()).collect(),
        skipped: chosen.iter().flat_map(|(_, p)| p.skipped.clone()).collect(),
    };
    let commands: Vec<String> = chosen
        .iter()
        .filter(|(_, p)| p.items.iter().any(|i| i.category.id == PACKAGE.id))
        .filter_map(|(t, _)| t.via.uninstall_command(&t.name, t.prefix.as_deref()))
        .map(|words| words.join(" "))
        .collect();
    let packages = MacPackages::in_home(&home);
    run_flow(
        "tools",
        a,
        &plan,
        &|verbose| {
            render::clean_plan(&plan, verbose);
            render::will_run(&commands);
        },
        &|r| {
            match r {
                None => CleanOutput::dry_run(&plan),
                Some(r) => CleanOutput::applied(&plan, r),
            }
            .tools(commands.clone())
        },
        &|disposal: Disposal| {
            let trasher = Guarded::new(MacTrasher::new(), &ignore);
            let outcomes = chosen
                .iter()
                .flat_map(|(tool, plan)| {
                    apply_tool(
                        &StdFileSystem, &MacAppInspector, &packages, &trasher, &home, &ignore,
                        &report.tools, tool, plan, disposal,
                    )
                    .outcomes
                })
                .collect();
            CleanReport { disposal, outcomes }
        },
    )?;
    Ok(())
}

pub(super) fn to_via(v: ToolVia) -> Via {
    match v {
        ToolVia::Brew => Via::Brew,
        ToolVia::Npm => Via::Npm,
        ToolVia::Uv => Via::Uv,
        ToolVia::Pipx => Via::Pipx,
        ToolVia::Cargo => Via::Cargo,
        ToolVia::Own => Via::Own,
    }
}
