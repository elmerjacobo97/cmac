//! `cmac agents`.

use anyhow::{Result, bail};
use cmac_api::CleanOutput;
use cmac_core::app::{Guarded, apply_agents, list_agents};
use cmac_core::domain::{Agent, AgentStatus, PlanItem};
use cmac_infra_macos::{MacAppInspector, MacLaunchInspector, MacTrasher, StdFileSystem};

use crate::cli::AgentsArgs;
use crate::render;

use super::*;

pub fn run_agents(args: AgentsArgs) -> Result<()> {
    let home = home()?;
    let a = &args.run;
    let mut report = list_agents(&StdFileSystem, &MacLaunchInspector, &MacAppInspector, &home);
    if !a.ids.is_empty() {
        let unknown: Vec<&String> = a.ids.iter().filter(|id| !report.plan.items.iter().any(|i| &i.id == *id)).collect();
        if !unknown.is_empty() {
            bail!("unknown item id(s): {}. Run `cmac agents` to list current ids", unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));
        }
        report.plan.items.retain(|i| a.ids.contains(&i.id));
    }
    let mut ignore = ignore_list(&home)?;
    ignore.filter(&mut report.plan);
    if a.interactive {
        let agents = &report.agents;
        let detail = |i: &PlanItem| match agents.iter().find(|g| g.path == i.path) {
            Some(Agent { status: AgentStatus::Broken(why), label, .. }) => {
                format!("{}{why}", label.as_deref().map(|l| format!("{l}: ")).unwrap_or_default())
            }
            _ => i.category.hint.to_string(),
        };
        if !pick_items("Select broken agents to remove", &mut report.plan, None, detail)? {
            return Ok(());
        }
        ignore = ignore_list(&home)?;
        ignore.filter(&mut report.plan);
    }
    let r = run_flow(
        "agents",
        a,
        &report.plan,
        &|verbose| {
            if !a.interactive {
                render::agents(&report.agents);
            }
            if !report.plan.items.is_empty() || !report.plan.skipped.is_empty() {
                render::clean_plan(&report.plan, verbose);
            }
        },
        &|rep| match rep {
            None => CleanOutput::dry_run(&report.plan).agents(&report.agents),
            Some(r) => CleanOutput::applied(&report.plan, r).agents(&report.agents),
        },
        &|d| apply_agents(&StdFileSystem, &MacLaunchInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &report.plan, d),
    )?;
    if r.is_some() && !a.json {
        println!(" Removed agents that are still loaded stay loaded until you log out.");
    }
    Ok(())
}
