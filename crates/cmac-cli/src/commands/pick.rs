//! `-i` for the commands whose plan is a flat list of items.

use anyhow::Result;
use cmac_core::domain::{CleanPlan, PlanItem, Risk};
use std::collections::HashSet;

use crate::{picker, render};

/// Lets the user tick what to remove and narrows the plan to it; `false` means they left.
/// Nothing starts ticked. An empty plan skips the screen, so the usual output explains why.
pub(super) fn pick_items(
    title: &str,
    plan: &mut CleanPlan,
    hint: Option<&str>,
    detail: impl Fn(&PlanItem) -> String,
) -> Result<bool> {
    if plan.items.is_empty() {
        return Ok(true);
    }
    let home = super::home()?;
    let rows = plan
        .items
        .iter()
        .map(|i| picker::Row {
            label: render::display_name(&i.path),
            path: Some(i.path.clone()),
            size: i.size,
            date: None,
            note: format!("{:<6}  {}", i.category.risk.as_str(), i.category.name),
            detail: detail(i),
            locked: None,
            safe: i.category.risk == Risk::Safe,
            selected: false,
        })
        .collect();
    let skipped = (!plan.skipped.is_empty()).then(|| format!("{} skipped (listed afterwards)", plan.skipped.len()));
    let notice = skipped.into_iter().chain(hint.map(str::to_string)).collect::<Vec<_>>().join(" · ");

    let picker::Exit::Accept(chosen) = picker::Picker::new(title, rows)
        .paths()
        .with_notice(notice)
        .with_actions(Box::new(picker::MacActions::new(home)))
        .run()?
    else {
        println!(" Cancelled. Nothing was changed.");
        return Ok(false);
    };
    let keep: HashSet<usize> = chosen.into_iter().collect();
    let mut index = 0;
    plan.items.retain(|_| {
        index += 1;
        keep.contains(&(index - 1))
    });
    Ok(true)
}
