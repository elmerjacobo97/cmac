//! Removing one tool. A program installed by a package manager is removed by that
//! manager; its own files and data go through the `Trasher` like everything else.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::app::guard::{check_live, dispose};
use crate::app::ignore::{IGNORED_REASON, IgnoreList};
use crate::app::item_id;
use crate::app::scan::{ScanOptions, scan};
use crate::domain::{
    Category, CleanPlan, CleanReport, Disposal, ItemOutcome, Outcome, PlanItem, Skipped, Tool, Via,
};
use crate::ports::{AppInspector, FileSystem, NoProgress, PackageRemover, Trasher};
use crate::rules::tools::{BASE_TOOLS, DATA, PACKAGE, PROGRAM};
use crate::safety::{is_protected, is_within_allowed_roots};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ToolError {
    #[error("no tool named {0:?}; `cmac tools --all` lists them")]
    NotFound(String),
    #[error("{name:?} is installed more than once: {found}. Choose with --via, or give the path instead of the name")]
    Ambiguous { name: String, found: String },
    #[error("cmac will not remove {name}: {reason}")]
    Blocked { name: String, reason: String },
    #[error("unknown item id(s): {0}. Run a dry run (without --apply) to list current ids")]
    UnknownIds(String),
}

/// By name, by the part after the scope (`forge-cli` for `@someone/forge-cli`), or by
/// the install path, which tells apart two copies of one package.
pub fn find_tool<'a>(tools: &'a [Tool], name: &str, via: Option<Via>) -> Result<&'a Tool, ToolError> {
    if let Some(tool) = tools.iter().find(|t| t.paths.first().is_some_and(|p| p == Path::new(name))) {
        return Ok(tool);
    }
    let pool: Vec<&Tool> = tools.iter().filter(|t| via.is_none_or(|v| t.via == v)).collect();
    let mut found: Vec<&Tool> = pool.iter().copied().filter(|t| t.name.eq_ignore_ascii_case(name)).collect();
    if found.is_empty() {
        let short = |t: &&Tool| t.name.rsplit('/').next().is_some_and(|s| s.eq_ignore_ascii_case(name));
        found = pool.into_iter().filter(short).collect();
    }
    match found[..] {
        [] => Err(ToolError::NotFound(name.into())),
        [one] => Ok(one),
        _ => {
            let found = found
                .iter()
                .map(|t| match t.paths.first() {
                    Some(p) => format!("{} via {} at {}", t.name, t.via.as_str(), p.display()),
                    None => format!("{} via {}", t.name, t.via.as_str()),
                })
                .collect::<Vec<_>>();
            Err(ToolError::Ambiguous { name: name.into(), found: found.join(", ") })
        }
    }
}

/// Why each tool must stay for now (`None`: it can go). Unknown counts as in use.
pub fn tool_blocks(inspector: &dyn AppInspector, tools: &[&Tool]) -> Vec<Option<String>> {
    let running = inspector.running_executables();
    let open = inspector.open_files();
    tools
        .iter()
        .map(|t| {
            if t.name == "cmac" || t.name == "cmac-cli" {
                return Some("this is cmac".into());
            }
            if is_base(t) {
                return Some("a base tool other things rely on".into());
            }
            if !t.needed_by.is_empty() {
                return Some(format!("needed by {}", t.needed_by.join(", ")));
            }
            let inside = |p: &Path| t.paths.iter().chain(&t.data).any(|root| p.starts_with(root));
            match (&running, &open) {
                (Ok(exes), Ok(files)) => {
                    let busy = exes.iter().any(|e| inside(e)) || files.iter().any(|f| inside(&f.path));
                    busy.then(|| "it is running; quit it first".into())
                }
                _ => Some("cannot check whether it is running".into()),
            }
        })
        .collect()
}

fn is_base(t: &Tool) -> bool {
    // `python@3.14` is python; `@scope/name` is not shortened.
    let name = match t.name.split_once('@') {
        Some((head, _)) if !head.is_empty() => head,
        _ => &t.name,
    };
    t.via != Via::Own && BASE_TOOLS.contains(&name)
}

/// Everything removing `tool` could take. `others` is every installed tool, to keep a
/// data folder that another install also uses.
pub fn plan_tool(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    others: &[Tool],
    tool: &Tool,
) -> Result<CleanPlan, ToolError> {
    if let Some(reason) = tool_blocks(inspector, &[tool]).remove(0) {
        return Err(ToolError::Blocked { name: tool.name.clone(), reason });
    }
    let mut plan = CleanPlan::default();
    let item = |category: Category, path: &Path, size: u64| {
        let kind = fs.stat(path).ok()?.kind;
        Some(PlanItem { id: item_id(path), category, path: path.to_path_buf(), size, kind })
    };
    if tool.via == Via::Own {
        plan.items.extend(tool.paths.iter().filter_map(|p| item(PROGRAM, p, size_of(fs, p, &[]))));
    } else {
        match tool.paths.first().and_then(|p| item(PACKAGE, p, tool.size)) {
            Some(program) => plan.items.push(program),
            // Without the program on disk nothing here can be judged, its data included.
            None => {
                let what = tool.paths.first().map_or_else(|| tool.name.clone(), |p| p.display().to_string());
                plan.skipped.push(Skipped { what, reason: "its install folder was not found".into() });
                return Ok(plan);
            }
        }
    }
    for dir in &tool.data {
        match shared_with(others, tool, dir) {
            Some(other) => plan.skipped.push(Skipped {
                what: dir.display().to_string(),
                reason: format!("also used by {other}"),
            }),
            None => plan.items.extend(item(DATA, dir, size_of(fs, dir, &tool.paths))),
        }
    }
    Ok(plan)
}

/// What an `--apply` takes: the ids asked for, or without ids the program but not its data.
pub fn select_items(plan: &mut CleanPlan, ids: &[String]) -> Result<(), ToolError> {
    if ids.is_empty() {
        let (data, rest): (Vec<_>, Vec<_>) = plan.items.drain(..).partition(|i| i.category.id == DATA.id);
        plan.items = rest;
        plan.skipped.extend(data.into_iter().map(|i| Skipped {
            what: i.path.display().to_string(),
            reason: format!("data is kept; to remove it add its id {} with --ids", i.id),
        }));
        return Ok(());
    }
    let have: BTreeSet<&str> = plan.items.iter().map(|i| i.id.as_str()).collect();
    let missing: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !have.contains(i)).collect();
    if !missing.is_empty() {
        return Err(ToolError::UnknownIds(missing.join(", ")));
    }
    plan.items.retain(|i| ids.contains(&i.id));
    Ok(())
}

#[allow(clippy::too_many_arguments)] // the ports plus the plan inputs, as in `apply_clean`
pub fn apply_tool(
    fs: &dyn FileSystem,
    inspector: &dyn AppInspector,
    remover: &dyn PackageRemover,
    trasher: &dyn Trasher,
    home: &Path,
    ignore: &IgnoreList,
    others: &[Tool],
    tool: &Tool,
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    // Asked again right before acting.
    let blocked = tool_blocks(inspector, &[tool]).remove(0);
    // A protected program keeps its data too: removing that would break it.
    let protected = tool.paths.iter().any(|p| ignore.protects(p));

    let mut order: Vec<&PlanItem> = plan.items.iter().collect();
    order.sort_by_key(|i| i.category.id == DATA.id);
    let mut gone: Vec<PathBuf> = Vec::new();
    let mut program_stayed = false;
    let outcomes = order
        .into_iter()
        .map(|item| {
            let data = item.category.id == DATA.id;
            let refused = if let Some(why) = &blocked {
                Some(why.clone())
            } else if protected {
                Some(IGNORED_REASON.into())
            } else if data && program_stayed {
                Some("the program was not removed, so its data is kept".into())
            } else if data {
                check_data(others, tool, item, &gone).err()
            } else {
                None
            };
            let outcome = match refused.map_or_else(|| check_path(fs, home, item), Err) {
                Err(why) => Outcome::Skipped(why),
                Ok(()) if item.category.id == PACKAGE.id => match remover.uninstall(tool.via, &tool.name, tool.prefix.as_deref()) {
                    Ok(()) => Outcome::Done,
                    Err(e) => Outcome::Failed(e.to_string()),
                },
                Ok(()) => dispose(trasher, item, disposal),
            };
            if outcome == Outcome::Done {
                // The manager removes every path of its package.
                match item.category.id == PACKAGE.id {
                    true => gone.extend(tool.paths.iter().cloned()),
                    false => gone.push(item.path.clone()),
                }
            } else if !data {
                program_stayed = true;
            }
            ItemOutcome { item: item.clone(), outcome }
        })
        .collect();
    CleanReport { disposal, outcomes }
}

fn check_path(fs: &dyn FileSystem, home: &Path, item: &PlanItem) -> Result<(), String> {
    // A package may live outside home (the Homebrew cellar); files cmac moves may not.
    if item.category.id != PACKAGE.id {
        if is_protected(&item.path, home) {
            return Err("protected path".into());
        }
        if !is_within_allowed_roots(&item.path, &[home.to_path_buf()]) {
            return Err("outside your home folder".into());
        }
    }
    check_live(fs, item)
}

fn check_data(others: &[Tool], tool: &Tool, item: &PlanItem, gone: &[PathBuf]) -> Result<(), String> {
    if let Some(other) = shared_with(others, tool, &item.path) {
        return Err(format!("also used by {other}"));
    }
    if tool.paths.iter().any(|p| p.starts_with(&item.path) && !gone.contains(p)) {
        return Err("holds the program, which is staying".into());
    }
    Ok(())
}

fn shared_with(others: &[Tool], tool: &Tool, dir: &Path) -> Option<String> {
    others
        .iter()
        // Another copy of the same package counts too: it is told apart by where it is.
        .find(|o| (o.name != tool.name || o.via != tool.via || o.paths != tool.paths) && o.data.iter().any(|d| d == dir))
        .map(|o| format!("{} via {}", o.name, o.via.as_str()))
}

fn size_of(fs: &dyn FileSystem, path: &Path, skip: &[PathBuf]) -> u64 {
    let opts = ScanOptions { depth: 0, top_files: 0, skip_paths: skip.to_vec(), ..Default::default() };
    scan(fs, path, &opts, &NoProgress).map_or(0, |r| r.total_size)
}
