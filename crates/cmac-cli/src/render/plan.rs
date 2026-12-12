//! Plans and results of the commands that remove things.

use cmac_api::VolumeDto;
use cmac_core::app::{IGNORED_REASON, in_use_by};
use cmac_core::rules::prune::task_for;
use cmac_core::rules::tools::PACKAGE;
use cmac_core::domain::{CleanPlan, CleanReport, Disposal, DupesPlan, Outcome, Size, Skipped};
use comfy_table::{Attribute, Cell, CellAlignment, Color};
use std::path::Path;

use super::*;

pub fn clean_plan(plan: &CleanPlan, verbose: bool) {
    println!();
    if plan.items.is_empty() {
        println!(" Nothing to clean with this selection.");
    } else {
        // One line per category...
        let mut per: Vec<(cmac_core::domain::Category, usize, u64)> = Vec::new();
        for i in &plan.items {
            match per.iter_mut().find(|p| p.0.id == i.category.id) {
                Some(p) => {
                    p.1 += 1;
                    p.2 += i.size;
                }
                None => per.push((i.category, 1, i.size)),
            }
        }
        per.sort_by_key(|a| std::cmp::Reverse(a.2));
        let mut t = table();
        t.set_header(vec![
            header("SIZE", CellAlignment::Right),
            header("ITEMS", CellAlignment::Right),
            header("RISK", CellAlignment::Left),
            header("CATEGORY", CellAlignment::Left),
        ]);
        for (c, n, size) in &per {
            let color = risk_color(c.risk);
            t.add_row(vec![
                size_cell(*size),
                Cell::new(n).set_alignment(CellAlignment::Right),
                Cell::new(format!("● {}", c.risk.as_str())).fg(color),
                Cell::new(c.name).add_attribute(Attribute::Bold),
            ]);
        }
        println!("{t}");

        // ...then the individual items, biggest first.
        let limit = if verbose { plan.items.len() } else { 15 };
        let mut t = table();
        t.set_header(vec![
            header("SIZE", CellAlignment::Right),
            header("ID", CellAlignment::Left),
            header("ITEM", CellAlignment::Left),
        ]);
        for i in plan.items.iter().take(limit) {
            t.add_row(vec![
                size_cell(i.size),
                Cell::new(&i.id).add_attribute(Attribute::Dim),
                Cell::new(display_name(&i.path)),
            ]);
        }
        println!("\n{t}");
        if plan.items.len() > limit {
            println!(" ... and {} more (use -v or --json to list them all)", plan.items.len() - limit);
        }
        println!("\n Total: {} in {} items", Size(plan.total()), plan.items.len());
    }
    for s in plan.skipped.iter().filter(|s| verbose || in_use_by(&s.reason).is_none()) {
        println!(" ⚠ skipped {}: {}", s.what, s.reason);
    }
    if !verbose && let Some(summary) = in_use_summary(&plan.skipped) {
        println!("{summary}");
    }
}

/// One short paragraph for everything left alone because it is in use.
fn in_use_summary(skipped: &[Skipped]) -> Option<String> {
    let mut owners: Vec<(&str, usize)> = Vec::new();
    for owner in skipped.iter().filter_map(|s| in_use_by(&s.reason)) {
        match owners.iter_mut().find(|o| o.0 == owner) {
            Some(o) => o.1 += 1,
            None => owners.push((owner, 1)),
        }
    }
    owners.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    let total: usize = owners.iter().map(|o| o.1).sum();
    let what = match total {
        0 => return None,
        1 => "1 item left alone because it is".to_string(),
        n => format!("{n} items left alone because they are"),
    };
    let more = owners.len().saturating_sub(6);
    let mut names: Vec<String> = owners
        .iter()
        .take(6)
        .map(|(name, n)| if *n > 1 { format!("{name} ({n})") } else { name.to_string() })
        .collect();
    if more > 0 {
        names.push(format!("and {more} more"));
    }
    Some(format!(" ⚠ {what} in use: {}.\n   Quit an app to free its items. Use -v to see each one.", names.join(", ")))
}

pub fn clean_report(r: &CleanReport) {
    let (packages, files): (Vec<_>, Vec<_>) =
        r.outcomes.iter().filter(|o| o.outcome.is_done()).partition(|o| o.item.category.id == PACKAGE.id);
    let size = |list: &[&cmac_core::domain::ItemOutcome]| Size(list.iter().map(|o| o.item.size).sum());
    let skipped: Vec<_> = r.outcomes.iter().filter(|o| matches!(o.outcome, Outcome::Skipped(_))).collect();
    let failed: Vec<_> = r.outcomes.iter().filter(|o| matches!(o.outcome, Outcome::Failed(_))).collect();

    // `prune` tasks are programs run, not items removed; their sizes are only estimates.
    let (tasks, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|o| task_for(o.item.category.id).is_some());
    let pruning = r.outcomes.iter().any(|o| task_for(o.item.category.id).is_some());

    println!();
    let mut lines = Vec::new();
    if pruning {
        lines.push(format!("✔ Ran {} prune task(s).", tasks.len()));
    }
    if !packages.is_empty() {
        lines.push(format!("✔ Uninstalled {} tool(s) ({}).", packages.len(), size(&packages)));
    }
    if !files.is_empty() || (packages.is_empty() && !pruning) {
        let (done, size) = (files.len(), size(&files));
        lines.push(match r.disposal {
            Disposal::Trash => {
                format!("✔ Moved {done} items ({size}) to the Trash. Empty the Trash to reclaim the space.")
            }
            Disposal::Permanent => format!("✔ Permanently deleted {done} items ({size})."),
        });
    }
    let mut ok = table();
    ok.add_row(vec![Cell::new(lines.join("\n")).add_attribute(Attribute::Bold).fg(Color::Green)]);
    println!("{ok}");

    for (label, list) in [("skipped", &skipped), ("failed", &failed)] {
        if list.is_empty() {
            continue;
        }
        let mut t = table();
        t.set_header(vec![Cell::new(format!("⚠ {} {label}", list.len())).fg(Color::Yellow).add_attribute(Attribute::Bold)]);
        for o in list.iter().take(10) {
            let why = match &o.outcome {
                Outcome::Skipped(m) | Outcome::Failed(m) => m,
                Outcome::Done(_) => continue,
            };
            let what = match task_for(o.item.category.id) {
                Some(_) => o.item.id.clone(),
                None => display_name(&o.item.path),
            };
            t.add_row(vec![format!("{what}: {why}")]);
        }
        println!("\n{t}");
    }
}

/// The package manager commands a `tools` plan stands for.
pub fn will_run(commands: &[String]) {
    for c in commands {
        println!(" Runs: {c}   (not recoverable from the Trash)");
    }
}

pub fn dupes(dp: &DupesPlan, verbose: bool) {
    println!();
    for s in dp.plan.skipped.iter().filter(|s| s.reason == IGNORED_REASON) {
        println!(" ⚠ skipped {}: {}", s.what, s.reason);
    }
    if dp.groups.is_empty() {
        println!(" No duplicates found.");
        return;
    }
    let limit = if verbose { dp.groups.len() } else { 15 };
    let mut t = table();
    t.set_header(vec![
        header("WASTED", CellAlignment::Right),
        header("ID", CellAlignment::Left),
        header("FILES", CellAlignment::Left),
    ]);
    for g in dp.groups.iter().take(limit) {
        t.add_row(vec![
            size_cell(g.wasted()),
            Cell::new(format!("{} × {}", g.copies.len() + 1, Size(g.size))).add_attribute(Attribute::Dim),
            Cell::new(format!("✔ keep  {}", display_name(&g.keep))).fg(Color::Green),
        ]);
        let ids: std::collections::HashMap<&Path, &str> =
            dp.plan.items.iter().map(|i| (i.path.as_path(), i.id.as_str())).collect();
        for c in &g.copies {
            t.add_row(vec![
                Cell::new(""),
                Cell::new(ids.get(c.as_path()).copied().unwrap_or("")).add_attribute(Attribute::Dim),
                Cell::new(format!("✗ copy  {}", display_name(c))),
            ]);
        }
    }
    println!("{t}");
    if dp.groups.len() > limit {
        println!(" ... and {} more groups (use -v or --json to list them all)", dp.groups.len() - limit);
    }
    println!(
        "\n Total: {} in {} extra copies ({} groups). One copy of each file is always kept.",
        Size(dp.plan.total()),
        dp.plan.items.len(),
        dp.groups.len()
    );
    println!(" APFS copies made with Finder may share space, so the real gain can be smaller.");
}

pub fn dupe_clone_report(dp: &DupesPlan, report: &cmac_core::domain::CleanReport) {
    let keep_for: std::collections::HashMap<&Path, &Path> = dp
        .groups
        .iter()
        .flat_map(|g| {
            g.copies
                .iter()
                .map(move |c| (c.as_path(), g.keep.as_path()))
        })
        .collect();
    println!();
    for item in &report.outcomes {
        match &item.outcome {
            Outcome::Done(_) => println!(
                " ✔ clone  {}  ← {}",
                display_name(&item.item.path),
                display_name(
                    keep_for
                        .get(item.item.path.as_path())
                        .copied()
                        .unwrap_or(Path::new("?"))
                ),
            ),
            Outcome::Skipped(why) | Outcome::Failed(why) => {
                println!(" ⚠ {}: {why}", display_name(&item.item.path));
            }
        }
    }
    let done = report.count(Outcome::is_done);
    println!(
        "\n Created {done} APFS clone(s); both file paths remain. Any metadata now matches the kept file."
    );
}

/// "Free space on /: 12.6 GB (+1.2 GB)". Moving to the Trash frees nothing, so no gain is shown then.
pub fn free_space(volumes: &[VolumeDto], disposal: Disposal) {
    for v in volumes {
        let name = if v.mount == "/System/Volumes/Data" { "this Mac" } else { &v.mount };
        let gain = v.free_bytes_after.saturating_sub(v.free_bytes_before);
        let change = match disposal {
            Disposal::Permanent if gain > 0 => format!(" (+{})", Size(gain)),
            Disposal::Permanent => String::new(),
            Disposal::Trash => " (unchanged until you empty the Trash)".into(),
        };
        println!(" Free space on {name}: {}{change}", Size(v.free_bytes_after));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_only_what_is_in_use() {
        let skip = |reason: &str| Skipped { what: "/x".into(), reason: reason.into() };
        let skipped = [
            skip("in use: Raycast has a.log open"),
            skip("in use by akd"),
            skip("in use by passd"),
            skip("protected by your ignore list"),
        ];
        let text = in_use_summary(&skipped).unwrap();
        assert!(text.starts_with(" ⚠ 3 items left alone because they are in use: macOS (2), Raycast."), "{text}");
        assert!(in_use_summary(&skipped[3..]).is_none());
    }
}
