//! `cmac tools -i`.

use anyhow::Result;
use cmac_core::app::{IGNORED_REASON, find_tool, plan_tool, tool_blocks};
use cmac_core::domain::{CleanPlan, PlanItem, Size, Tool, ToolsReport};
use cmac_core::rules::tools::{DATA, PACKAGE};
use cmac_infra_macos::{MacAppInspector, StdFileSystem};

use crate::cli::ToolsArgs;
use crate::{picker, render};

use super::tools::remove;
use super::*;

/// Pick tools (unless one was named), then what to remove of each, then confirm once.
/// The screens only narrow the plans; `apply_tool` checks as always.
pub(super) fn pick_tools(args: &ToolsArgs, report: &ToolsReport) -> Result<()> {
    let home_dir = home()?;
    let mut ignore = ignore_list(&home_dir)?;
    let cancelled = || println!(" Cancelled. Nothing was changed.");
    let named: Option<&Tool> = match &args.name {
        Some(name) => Some(find_tool(&report.tools, name, args.via.map(super::tools::to_via))?),
        None => None,
    };

    let shown: Vec<&Tool> = report.tools.iter().filter(|t| args.all || t.requested).collect();
    let mut tool_list = None;
    if named.is_none() {
        if shown.is_empty() {
            println!(" No tools to show.");
            return Ok(());
        }
        let rows = shown
            .iter()
            .zip(tool_blocks(&MacAppInspector, &shown))
            .map(|(t, block)| picker::Row {
                label: t.name.clone(),
                path: t.paths.first().cloned(),
                size: t.size + t.data_size,
                date: None,
                note: match render::tool_place(t) {
                    Some(place) => format!("{} · {place}", t.via.as_str()),
                    None => t.via.as_str().into(),
                },
                detail: format!(
                    "{}{} · program {} + data {}",
                    t.paths.first().map(|p| render::display_name(p)).unwrap_or_default(),
                    t.version.as_deref().map(|v| format!(" · version {v}")).unwrap_or_default(),
                    Size(t.size),
                    Size(t.data_size)
                ),
                locked: if t.paths.iter().any(|p| ignore.protects(p)) { Some(IGNORED_REASON.into()) } else { block },
                safe: false,
                selected: false,
            })
            .collect();
        tool_list = Some(
            picker::Picker::new("Select tools to remove", rows)
                .with_actions(Box::new(picker::MacActions::new(home_dir.clone()))),
        );
    }

    let chosen: Vec<(&Tool, CleanPlan)> = loop {
        let tools: Vec<&Tool> = match tool_list.as_mut() {
            None => named.into_iter().collect(),
            Some(list) => match list.run()? {
                picker::Exit::Accept(rows) => rows.iter().map(|&i| shown[i]).collect(),
                picker::Exit::Back | picker::Exit::Quit => {
                    cancelled();
                    return Ok(());
                }
            },
        };
        let mut plans: Vec<(&Tool, CleanPlan)> = Vec::new();
        for tool in tools {
            ignore = ignore_list(&home_dir)?;
            let mut plan = plan_tool(&StdFileSystem, &MacAppInspector, &report.tools, tool)?;
            ignore.filter(&mut plan);
            plans.push((tool, plan));
        }
        let items: Vec<(&Tool, &PlanItem)> =
            plans.iter().flat_map(|(t, p)| p.items.iter().map(move |i| (*t, i))).collect();
        if items.is_empty() {
            for (_, plan) in &plans {
                render::clean_plan(plan, true);
            }
            return Ok(());
        }
        let rows = items
            .iter()
            .map(|(t, i)| {
                let how = match (i.category.id == PACKAGE.id).then(|| t.via.uninstall_command(&t.name, t.prefix.as_deref())).flatten() {
                    Some(words) => words.join(" "),
                    None => i.category.name.into(),
                };
                picker::Row {
                    label: render::display_name(&i.path),
                    path: Some(i.path.clone()),
                    size: i.size,
                    date: None,
                    note: i.category.risk.as_str().into(),
                    detail: format!("{} · {how} · {}", t.name, i.category.hint),
                    locked: None,
                    safe: i.category.id != DATA.id,
                    selected: i.category.id != DATA.id,
                }
            })
            .collect();
        let mut files = picker::Picker::new("Select what to remove", rows)
            .paths()
            .with_back(tool_list.is_some())
            .with_actions(Box::new(picker::MacActions::new(home_dir.clone())));
        match files.run()? {
            picker::Exit::Accept(rows) => {
                ignore = ignore_list(&home_dir)?;
                let ids: std::collections::HashSet<String> = rows.iter().map(|&i| items[i].1.id.clone()).collect();
                for (_, plan) in &mut plans {
                    plan.items.retain(|i| ids.contains(&i.id));
                    ignore.filter(plan);
                }
                plans.retain(|(_, p)| !p.items.is_empty());
                break plans;
            }
            picker::Exit::Back if tool_list.is_some() => continue,
            picker::Exit::Back | picker::Exit::Quit => {
                cancelled();
                return Ok(());
            }
        }
    };
    remove(&args.run, report, &chosen)
}
