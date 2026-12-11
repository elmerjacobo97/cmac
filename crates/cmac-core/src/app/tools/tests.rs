use std::path::Path;

use crate::app::ignore::IgnoreList;
use crate::domain::{CleanPlan, Disposal, Outcome, Tool, Via};
use crate::ports::{NoProgress, Package};
use crate::testing::{FakeAppInspector, FakeFileSystem, FakePackageInspector, FakePackageRemover, FakeTrasher};

use super::*;

const HOME: &str = "/Users/me";

fn pkg(name: &str, path: &str, needs: &[&str]) -> Package {
    Package {
        name: name.into(),
        version: Some("1.0".into()),
        paths: vec![path.into()],
        requested: true,
        needs: needs.iter().map(|s| s.to_string()).collect(),
        prefix: None,
    }
}

fn disk() -> FakeFileSystem {
    let mut fs = FakeFileSystem::new();
    fs.dir(HOME, 0);
    fs.dir("/cellar/node", 0);
    fs.file("/cellar/node/bin", 9_000);
    fs.dir("/cellar/qwen-code", 0);
    fs.file("/cellar/qwen-code/js", 2_000);
    fs.dir("/Users/me/.qwen", 0);
    fs.file("/Users/me/.qwen/history", 500);
    fs
}

#[test]
fn lists_size_data_and_who_needs_what() {
    let mut packages = FakePackageInspector::default();
    packages.has(Via::Brew, vec![
        pkg("node", "/cellar/node", &[]),
        pkg("qwen-code", "/cellar/qwen-code", &["node"]),
    ]);
    let r = list_tools(&disk(), &packages, Path::new(HOME), &[], &NoProgress);
    let names: Vec<_> = r.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["node", "qwen-code"]);
    assert_eq!(r.tools[0].needed_by, ["qwen-code"]);
    assert_eq!((r.tools[1].size, r.tools[1].data_size), (2_000, 500));
}

#[test]
fn a_failing_manager_is_reported_and_the_rest_listed() {
    let mut packages = FakePackageInspector::default();
    packages.has(Via::Brew, vec![pkg("node", "/cellar/node", &[])]);
    packages.fails(Via::Npm);
    let r = list_tools(&disk(), &packages, Path::new(HOME), &[], &NoProgress);
    assert_eq!(r.tools.len(), 1);
    assert_eq!(r.skipped[0].what, "npm");
}

#[test]
fn own_installs_need_their_program_and_do_not_count_it_as_data() {
    let mut fs = disk();
    fs.dir("/Users/me/.opencode", 0);
    fs.file("/Users/me/.opencode/config", 100);
    let packages = FakePackageInspector::default();
    // Only leftovers: not installed.
    assert!(list_tools(&fs, &packages, Path::new(HOME), &[], &NoProgress).tools.is_empty());

    fs.dir("/Users/me/.opencode/bin", 0);
    fs.file("/Users/me/.opencode/bin/opencode", 7_000);
    let r = list_tools(&fs, &packages, Path::new(HOME), &[], &NoProgress);
    assert_eq!(r.tools[0].via, Via::Own);
    assert_eq!((r.tools[0].size, r.tools[0].data_size), (7_000, 100));
}

// ---- removing

fn qwen() -> (FakeFileSystem, Vec<Tool>) {
    let mut fs = disk();
    fs.dir("/Users/me/.cellar", 0);
    fs.dir("/Users/me/.cellar/qwen-code", 0);
    let mut packages = FakePackageInspector::default();
    packages.has(Via::Brew, vec![
        pkg("node", "/cellar/node", &[]),
        pkg("qwen-code", "/cellar/qwen-code", &["node"]),
    ]);
    let tools = list_tools(&fs, &packages, Path::new(HOME), &[], &NoProgress).tools;
    (fs, tools)
}

fn apply(
    fs: &FakeFileSystem,
    inspector: &FakeAppInspector,
    remover: &FakePackageRemover,
    trasher: &FakeTrasher,
    ignore: &str,
    tools: &[Tool],
    plan: &CleanPlan,
) -> Vec<Outcome> {
    let tool = find_tool(tools, "qwen-code", None).unwrap();
    let ignore = IgnoreList::parse(ignore, Path::new(HOME)).unwrap();
    apply_tool(fs, inspector, remover, trasher, Path::new(HOME), &ignore, tools, tool, plan, Disposal::Trash)
        .outcomes
        .into_iter()
        .map(|o| o.outcome)
        .collect()
}

fn full_plan(fs: &FakeFileSystem, tools: &[Tool]) -> CleanPlan {
    let tool = find_tool(tools, "qwen-code", None).unwrap();
    plan_tool(fs, &FakeAppInspector::default(), tools, tool).unwrap()
}

#[test]
fn program_goes_through_its_manager_and_data_only_when_picked() {
    let (fs, tools) = qwen();
    let mut plan = full_plan(&fs, &tools);
    assert_eq!(plan.items.len(), 2);
    let all: Vec<String> = plan.items.iter().map(|i| i.id.clone()).collect();

    let mut without_ids = plan.clone();
    select_items(&mut without_ids, &[]).unwrap();
    assert_eq!(without_ids.items.len(), 1);
    assert!(without_ids.skipped[0].reason.contains("--ids"));
    assert!(matches!(select_items(&mut plan.clone(), &["c-nope".into()]), Err(ToolError::UnknownIds(_))));

    select_items(&mut plan, &all).unwrap();
    let (r, t) = (FakePackageRemover::default(), FakeTrasher::default());
    let out = apply(&fs, &FakeAppInspector::default(), &r, &t, "", &tools, &plan);
    assert_eq!(out, [Outcome::Done(None), Outcome::Done(None)]);
    assert_eq!(r.removed(), ["brew qwen-code"]);
    assert_eq!(t.trashed(), [std::path::PathBuf::from("/Users/me/.qwen")]);
}

#[test]
fn failed_ignored_or_running_tools_keep_their_data() {
    let (fs, tools) = qwen();
    let plan = full_plan(&fs, &tools);
    let idle = FakeAppInspector::default();

    let (r, t) = (FakePackageRemover::default(), FakeTrasher::default());
    r.fail_on("qwen-code");
    let out = apply(&fs, &idle, &r, &t, "", &tools, &plan);
    assert!(matches!(out[0], Outcome::Failed(_)) && matches!(out[1], Outcome::Skipped(_)));
    assert!(t.trashed().is_empty());

    let (r, t) = (FakePackageRemover::default(), FakeTrasher::default());
    apply(&fs, &idle, &r, &t, "/cellar/qwen-code", &tools, &plan);
    assert!(r.removed().is_empty() && t.trashed().is_empty());

    let busy = FakeAppInspector::default();
    busy.run("/cellar/qwen-code/bin/qwen");
    apply(&fs, &busy, &r, &t, "", &tools, &plan);
    assert!(r.removed().is_empty() && t.trashed().is_empty());
}

#[test]
fn base_tools_and_dependencies_are_blocked() {
    let (_, tools) = qwen();
    let refs: Vec<&Tool> = tools.iter().collect();
    let blocks = tool_blocks(&FakeAppInspector::default(), &refs);
    assert_eq!(blocks[0].as_deref(), Some("a base tool other things rely on"));
    assert_eq!(blocks[1], None);
}

#[test]
fn names_can_be_shortened_but_not_ambiguous() {
    let mut packages = FakePackageInspector::default();
    packages.has(Via::Npm, vec![pkg("@me/forge", "/cellar/node", &[])]);
    packages.has(Via::Brew, vec![pkg("forge", "/cellar/qwen-code", &[])]);
    let tools = list_tools(&disk(), &packages, Path::new(HOME), &[], &NoProgress).tools;
    assert_eq!(find_tool(&tools, "forge", None).unwrap().via, Via::Brew);
    assert_eq!(find_tool(&tools, "forge", Some(Via::Npm)).unwrap().name, "@me/forge");
    assert!(matches!(find_tool(&tools, "nope", None), Err(ToolError::NotFound(_))));
}

#[test]
fn own_tools_take_every_command_that_points_into_them() {
    let mut fs = disk();
    for dir in [".local", ".local/bin", ".local/share", ".local/share/cursor-agent"] {
        fs.dir(&format!("{HOME}/{dir}"), 0);
    }
    fs.link("/Users/me/.local/bin/cursor-agent", "/Users/me/.local/share/cursor-agent/v1/cursor-agent");
    fs.link("/Users/me/.local/bin/agent", "../share/cursor-agent/v1/cursor-agent");
    fs.link("/Users/me/.local/bin/other", "/Users/me/.local/share/cursor-agent-other/bin");
    let r = list_tools(&fs, &FakePackageInspector::default(), Path::new(HOME), &[], &NoProgress);
    let names: Vec<_> = r.tools[0].paths.iter().map(|p| p.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["cursor-agent", "cursor-agent", "agent"]);
}

#[test]
fn two_copies_of_a_package_are_told_apart_and_removed_where_they_are() {
    let mut packages = FakePackageInspector::default();
    let second = Package { prefix: Some("/Users/me/.local".into()), ..pkg("cc", "/cellar/qwen-code", &[]) };
    packages.has(Via::Npm, vec![pkg("cc", "/cellar/node", &[]), second]);
    let fs = disk();
    let tools = list_tools(&fs, &packages, Path::new(HOME), &[], &NoProgress).tools;
    assert!(matches!(find_tool(&tools, "cc", None), Err(ToolError::Ambiguous { .. })));
    let tool = find_tool(&tools, "/cellar/qwen-code", None).unwrap();
    assert_eq!(
        tool.via.uninstall_command(&tool.name, tool.prefix.as_deref()).unwrap().join(" "),
        "npm uninstall -g --prefix /Users/me/.local cc"
    );
    let plan = plan_tool(&fs, &FakeAppInspector::default(), &tools, tool).unwrap();
    let r = FakePackageRemover::default();
    let ignore = IgnoreList::default();
    apply_tool(&fs, &FakeAppInspector::default(), &r, &FakeTrasher::default(), Path::new(HOME), &ignore, &tools, tool, &plan, Disposal::Trash);
    assert_eq!(r.removed(), ["npm cc in /Users/me/.local"]);
}

// ---- several copies

fn two_copies() -> (FakeFileSystem, FakePackageInspector) {
    let mut fs = disk();
    let fnm = "/Users/me/.local/share/fnm/node-versions/v24.1.0/installation";
    for prefix in ["/brew", "/Users/me/.local", fnm] {
        fs.dir(&format!("{prefix}/bin"), 0);
        fs.dir(&format!("{prefix}/lib/node_modules/pw"), 0);
        fs.file(&format!("{prefix}/lib/node_modules/pw/cli.js"), 10);
        fs.link(&format!("{prefix}/bin/playwright"), "../lib/node_modules/pw/cli.js");
    }
    // fnm puts a link to the active version on the PATH.
    fs.link("/Users/me/shell", fnm);
    let at = |prefix: &str| Package {
        prefix: (prefix != "/brew").then(|| prefix.into()),
        ..pkg("pw", &format!("{prefix}/lib/node_modules/pw"), &[])
    };
    let mut packages = FakePackageInspector::default();
    packages.has(Via::Npm, vec![at("/brew"), at("/Users/me/.local"), at(fnm)]);
    (fs, packages)
}

fn running(search: &[&str]) -> Vec<(Option<String>, usize, Option<bool>)> {
    let (fs, packages) = two_copies();
    let search: Vec<_> = search.iter().map(Into::into).collect();
    let mut tools = list_tools(&fs, &packages, Path::new(HOME), &search, &NoProgress).tools;
    tools.sort_by_key(|t| t.prefix.clone());
    tools.iter().map(|t| (t.node_version().map(String::from), t.copies, t.runs)).collect()
}

#[test]
fn the_copy_first_on_the_path_is_the_one_that_runs() {
    let node = Some("v24.1.0".to_string());
    assert_eq!(
        running(&["/Users/me/.local/bin", "/brew/bin"]),
        [(None, 3, Some(false)), (None, 3, Some(true)), (node.clone(), 3, Some(false))]
    );
    assert_eq!(running(&["/Users/me/shell/bin", "/brew/bin"])[2], (node, 3, Some(true)));
}

#[test]
fn nothing_is_claimed_when_no_copy_is_on_the_path() {
    assert!(running(&["/usr/bin"]).iter().all(|(_, copies, runs)| *copies == 3 && runs.is_none()));
}
