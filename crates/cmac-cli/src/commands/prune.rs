//! `cmac prune`.

use anyhow::{Result, bail};
use cmac_api::CleanOutput;
use cmac_core::app::{apply_prune, plan_prune, select_tasks};
use cmac_core::domain::{CleanPlan, Disposal, Risk, Size};
use cmac_core::rules::prune::task_for;
use cmac_infra_macos::MacMaintenance;

use crate::cli::PruneArgs;
use crate::{picker, render};

use super::*;

pub fn run_prune(args: PruneArgs) -> Result<()> {
    let a = &args.run;
    if a.permanent {
        bail!("prune never uses the Trash, so --permanent does not apply");
    }
    let home = home()?;
    let mut ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Asking each program", || plan_prune(&MacMaintenance, &home, &ignore));
    if a.interactive {
        if !pick(&mut plan, &home)? {
            return Ok(());
        }
        ignore = ignore_list(&home)?;
        ignore.filter(&mut plan);
    } else if a.apply || !a.ids.is_empty() {
        select_tasks(&mut plan, &a.ids)?;
    }
    let commands: Vec<String> = plan.items.iter().filter_map(|i| command_of(&i.id)).collect();
    run_flow(
        "prune",
        a,
        &plan,
        &|_| render::prune_plan(&plan),
        &|r| {
            match r {
                None => CleanOutput::dry_run(&plan),
                Some(r) => CleanOutput::applied(&plan, r),
            }
            .prune(commands.clone())
        },
        &|_: Disposal| apply_prune(&MacMaintenance, &home, &ignore, &plan),
    )?;
    Ok(())
}

fn command_of(id: &str) -> Option<String> {
    task_for(id).map(|t| t.command.join(" "))
}

/// Narrows the plan on screen. `false` when cancelled or there is nothing to pick.
fn pick(plan: &mut CleanPlan, home: &std::path::Path) -> Result<bool> {
    if plan.items.is_empty() {
        render::prune_plan(plan);
        return Ok(false);
    }
    let rows = plan
        .items
        .iter()
        .map(|i| {
            let safe = i.category.risk == Risk::Safe;
            let size = match i.size {
                0 => "size unknown".to_string(),
                n => format!("up to {}", Size(n)),
            };
            picker::Row {
                label: i.category.name.into(),
                path: (i.path != std::path::Path::new("/")).then(|| i.path.clone()),
                size: i.size,
                date: None,
                note: i.category.risk.as_str().into(),
                detail: format!("{} · {size} · {}", command_of(&i.id).unwrap_or_default(), i.category.hint),
                locked: None,
                safe,
                selected: safe,
            }
        })
        .collect();
    let picker::Exit::Accept(chosen) = picker::Picker::new("Select what to prune", rows)
        .with_actions(Box::new(picker::MacActions::new(home.to_path_buf())))
        .run()?
    else {
        println!(" Cancelled. Nothing was changed.");
        return Ok(false);
    };
    let ids: Vec<String> = chosen.iter().map(|&i| plan.items[i].id.clone()).collect();
    plan.items.retain(|i| ids.contains(&i.id));
    Ok(true)
}
