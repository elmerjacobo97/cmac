mod cli;
mod confirm;
mod picker;
mod render;
mod skill;

use anyhow::{Context, Result, bail};
use clap::Parser;
use cli::{SkillAction, AgentsArgs, AppSort, AppsArgs, ApplyArgs, Cli, CleanArgs, Command, DupesArgs, LargeArgs, UninstallArgs, HistoryArgs, InstallerArgs};
use cmac_api::{AppsOutput, CleanOutput, VolumeDto, HistoryOutput, ScanOutput, StatsOutput};
use cmac_core::app::{
    LargeOptions, ScanOptions, Selection, StatsOptions, apply_agents, apply_clean, apply_dupes, apply_large, apply_orphans,
    apply_uninstall, uninstall_blocks, IGNORED_REASON, list_agents, list_apps, plan_clean, plan_dupes, plan_large, plan_orphans, plan_uninstall, scan, stats, history, record_history, Guarded, IgnoreList, apply_installers, plan_installers,
};
use cmac_core::domain::{App, CleanPlan, CleanReport, Disposal, Outcome, Risk, Size, UninstallPlan};
use cmac_core::ports::{NoProgress, ProgressSink};
use cmac_core::rules::CATALOG;
use cmac_core::rules::files::INSTALLER_DIRS;
use cmac_infra_macos::{Blake3Hasher, FileHistory, MacAppInspector, MacLaunchInspector, MacTrasher, StdFileSystem, ignore_path, read_ignore_file, volumes_of};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn main() -> Result<()> {
    let command = Cli::parse().command;
    if command.apply_args().is_some_and(|a| a.interactive)
        && !matches!(&command, Command::Uninstall(u) if !u.orphans)
    {
        bail!("-i is only available for `cmac uninstall` for now");
    }
    match command {
        Command::Scan(args) => {
            let root = std::fs::canonicalize(&args.path)
                .with_context(|| format!("invalid path: {}", args.path.display()))?;
            let opts = ScanOptions {
                depth: args.depth,
                top_files: args.top,
                same_device: args.one_file_system,
                skip_paths: cmac_infra_macos::FIRMLINK_DUPLICATES.iter().map(PathBuf::from).collect(),
            };

            let report = if !args.json && std::io::stderr().is_terminal() {
                let spinner = render::Spinner::new();
                let r = scan(&StdFileSystem, &root, &opts, &spinner)?;
                spinner.finish();
                r
            } else {
                scan(&StdFileSystem, &root, &opts, &NoProgress)?
            };

            if args.json {
                println!("{}", serde_json::to_string_pretty(&ScanOutput::from(&report))?);
            } else {
                render::scan_report(&report, args.top, args.all);
            }
        }
        Command::Stats(args) => {
            let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
            let mut projects = Vec::new();
            for p in &args.projects {
                projects.push(
                    std::fs::canonicalize(p).with_context(|| format!("invalid path: {}", p.display()))?,
                );
            }
            let opts = StatsOptions { now: SystemTime::now(), projects };

            let report = if !args.json && std::io::stderr().is_terminal() {
                let spinner = render::Spinner::new();
                let r = stats(&StdFileSystem, &home, CATALOG, &opts, &spinner);
                spinner.finish();
                r
            } else {
                stats(&StdFileSystem, &home, CATALOG, &opts, &NoProgress)
            };

            if args.json {
                println!("{}", serde_json::to_string_pretty(&StatsOutput::from(&report))?);
            } else {
                render::stats_report(&report, args.min_size.map_or(0, |s| s.bytes()), args.verbose);
            }
        }
        Command::Clean(args) => run_clean(args)?,
        Command::Apps(args) => run_apps(args)?,
        Command::Uninstall(args) => run_uninstall(args)?,
        Command::Dupes(args) => run_dupes(args)?,
        Command::Large(args) => run_large(args)?,
        Command::Agents(args) => run_agents(args)?,
        Command::Installer(args) => run_installer(args)?,
        Command::History(args) => run_history(args)?,
        Command::Skill { action } => run_skill(action)?,
    }
    Ok(())
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?))
}

/// Runs `f` with a spinner on an interactive terminal (never in JSON mode).
fn with_progress<T>(json: bool, f: impl FnOnce(&dyn ProgressSink) -> T) -> T {
    if !json && std::io::stderr().is_terminal() {
        let spinner = render::Spinner::new();
        let r = f(&spinner);
        spinner.finish();
        r
    } else {
        f(&NoProgress)
    }
}

/// The user's ignore list. Any problem with it stops the command: better to remove
/// nothing than to run without the protection the user asked for.
fn ignore_list(home: &std::path::Path) -> Result<IgnoreList> {
    let path = ignore_path(home);
    let context = || format!("stopping: cannot use the ignore list {}", path.display());
    match read_ignore_file(home).with_context(context)? {
        Some(text) => IgnoreList::parse(&text, home).with_context(context),
        None => Ok(IgnoreList::default()),
    }
}

fn run_clean(args: CleanArgs) -> Result<()> {
    let home = home()?;
    let mut projects = Vec::new();
    for p in &args.projects {
        projects.push(std::fs::canonicalize(p).with_context(|| format!("invalid path: {}", p.display()))?);
    }
    let a = &args.run;
    let sel = Selection {
        categories: args.categories.clone(),
        ids: (!a.ids.is_empty()).then(|| a.ids.clone()),
        projects: projects.clone(),
        older_than_days: args.older_than_days,
        disposal: disposal(a),
        now: SystemTime::now(),
    };
    let ignore = ignore_list(&home)?;
    let mut plan = with_progress(a.json, |p| plan_clean(&StdFileSystem, &MacAppInspector, &home, CATALOG, &sel, p))?;
    ignore.filter(&mut plan);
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

fn run_history(args: HistoryArgs) -> Result<()> {
    let log = FileHistory::in_home(&home()?);
    let h = history(&log, args.limit).with_context(|| format!("cannot read {}", log.path().display()))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&HistoryOutput::from(&h))?);
    } else {
        render::history(&h, args.verbose, SystemTime::now());
    }
    Ok(())
}

fn run_apps(args: AppsArgs) -> Result<()> {
    let home = home()?;
    let report = with_progress(args.json, |p| list_apps(&StdFileSystem, &MacAppInspector, &home, p));
    let now = SystemTime::now();
    let mut apps: Vec<&App> = report.apps.iter().collect();
    let mut unknown = 0;
    if let Some(days) = args.unused_days {
        let cutoff = now.checked_sub(Duration::from_secs(days * 86_400)).unwrap_or(SystemTime::UNIX_EPOCH);
        unknown = apps.iter().filter(|a| a.last_active.is_none()).count();
        apps.retain(|a| a.last_active.is_some_and(|t| t < cutoff));
    }
    match args.sort {
        AppSort::Size => {}
        AppSort::Name => apps.sort_by_key(|a| a.name.to_lowercase()),
        // Oldest first; never-seen apps last.
        AppSort::LastUsed => apps.sort_by_key(|a| (a.last_active.is_none(), a.last_active)),
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&AppsOutput::new(&report, &apps))?);
    } else {
        render::apps_report(&report, &apps, now);
        if let Some(days) = args.unused_days
            && unknown > 0
        {
            println!(" {unknown} apps have no known last use and are not shown as unused (> {days} days).");
        }
    }
    Ok(())
}

fn run_uninstall(args: UninstallArgs) -> Result<()> {
    if args.run.interactive {
        return pick_uninstall(args);
    }
    let home = home()?;
    let a = &args.run;
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());

    if args.orphans {
        if a.apply && a.ids.is_empty() {
            bail!("--orphans --apply needs --ids: pick the items to remove from a dry run (they are not guaranteed to be unused)");
        }
        let ignore = ignore_list(&home)?;
        let mut plan = with_progress(a.json, |p| plan_orphans(&StdFileSystem, &MacAppInspector, &home, ids, p))?;
        ignore.filter(&mut plan);
        run_flow(
            "orphans",
            a,
            &plan,
            &|verbose| {
                render::clean_plan(&plan, verbose);
                if !plan.items.is_empty() {
                    println!(" These belong to no app in /Applications or ~/Applications. Check each one: a command-line tool,");
                    println!(" a helper or an app installed elsewhere may still use it. Pick them with --ids.");
                }
            },
            &|report| match report {
                None => CleanOutput::dry_run(&plan).command("orphans"),
                Some(r) => CleanOutput::applied(&plan, r).command("orphans"),
            },
            &|d| apply_orphans(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &plan, d),
        )?;
        return Ok(());
    }

    let query = app_query(args.app.as_deref().unwrap_or_default())?;
    let ignore = ignore_list(&home)?;
    let mut up = with_progress(a.json, |p| plan_uninstall(&StdFileSystem, &MacAppInspector, &home, &query, ids, p))?;
    ignore.filter_uninstall(&mut up);
    if a.apply && up.running {
        bail!("{} is running; quit it first, then run the command again", up.app.name);
    }
    let report = run_flow(
        "uninstall",
        a,
        &up.plan,
        &|verbose| {
            render::app_header(&up.app, up.running);
            render::clean_plan(&up.plan, verbose);
        },
        &|report| match report {
            None => CleanOutput::dry_run(&up.plan).uninstall(&up),
            Some(r) => CleanOutput::applied(&up.plan, r).uninstall(&up),
        },
        &|d| apply_uninstall(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &up, d),
    )?;
    if let Some(r) = report
        && !a.json
    {
        launch_agents_note(&r);
    }
    Ok(())
}

/// Paths are resolved so `./Foo.app` or a trailing slash still match the installed bundle.
fn app_query(query: &str) -> Result<String> {
    if !query.contains('/') {
        return Ok(query.to_string());
    }
    let path = std::fs::canonicalize(query).with_context(|| format!("invalid path: {query}"))?;
    Ok(path.to_string_lossy().into_owned())
}

fn launch_agents_note(r: &CleanReport) {
    if r.outcomes.iter().any(|o| o.outcome == Outcome::Done && o.item.category.id == "app-launch-agents") {
        println!(" Removed launch agents stay loaded until you log out (or `launchctl bootout gui/$UID <plist>`).");
    }
}

/// `uninstall -i`: pick apps (unless one was named), then the files to remove, then
/// confirm once. The screens only narrow the plans; `apply_uninstall` checks as always.
fn pick_uninstall(args: UninstallArgs) -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        bail!("-i needs a terminal");
    }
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
        app_list = Some(picker::Picker::new("Select apps to remove", rows));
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
                size: i.size,
                date: None,
                note: i.category.risk.as_str().to_string(),
                detail: format!("{} · {} · {}", ups[*n].app.name, i.category.name, i.category.hint),
                locked: None,
                safe: i.category.risk == Risk::Safe,
                selected: i.category.risk == Risk::Safe,
            })
            .collect();
        let mut files = picker::Picker::new("Select files to remove", rows).paths().with_back(app_list.is_some());
        match files.run()? {
            picker::Exit::Accept(chosen) => {
                let ids: std::collections::HashSet<String> = chosen.iter().map(|&i| items[i].1.id.clone()).collect();
                for up in &mut ups {
                    up.plan.items.retain(|i| ids.contains(&i.id));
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
    let a = ApplyArgs { apply: true, verbose: true, ..args.run.clone() };
    let report = run_flow(
        "uninstall",
        &a,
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

fn canonical_dirs(dirs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    dirs.iter()
        .map(|d| std::fs::canonicalize(d).with_context(|| format!("invalid path: {}", d.display())))
        .collect()
}

/// Spinner with a fixed message for steps that report no progress.
fn busy<T>(json: bool, msg: &str, f: impl FnOnce() -> T) -> T {
    if json || !std::io::stderr().is_terminal() {
        return f();
    }
    let b = render::Busy::new(msg);
    let r = f();
    b.finish();
    r
}

fn run_dupes(args: DupesArgs) -> Result<()> {
    let home = home()?;
    let roots = canonical_dirs(&args.dirs)?;
    let a = &args.run;
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let ignore = ignore_list(&home)?;
    let mut dp = busy(a.json, "Looking for duplicates", || {
        plan_dupes(&StdFileSystem, &Blake3Hasher, &home, &roots, args.min_size.bytes(), ids)
    })?;
    ignore.filter(&mut dp.plan);
    run_flow(
        "dupes",
        a,
        &dp.plan,
        &|verbose| {
            render::dupes(&dp, verbose);
            render::print_issues(&dp.issues);
        },
        &|report| match report {
            None => CleanOutput::dry_run(&dp.plan).dupes(&dp.groups),
            Some(r) => CleanOutput::applied(&dp.plan, r).dupes(&dp.groups),
        },
        &|d| apply_dupes(&StdFileSystem, &Blake3Hasher, &Guarded::new(MacTrasher::new(), &ignore), &home, &roots, &dp, d),
    )?;
    Ok(())
}

fn run_installer(args: InstallerArgs) -> Result<()> {
    let home = home()?;
    let roots = if args.dirs.is_empty() {
        canonical_dirs(&INSTALLER_DIRS.iter().map(|d| home.join(d)).filter(|d| d.is_dir()).collect::<Vec<_>>())?
    } else {
        canonical_dirs(&args.dirs)?
    };
    let a = &args.run;
    if a.apply && a.ids.is_empty() {
        bail!("installer --apply needs --ids: these are your files, pick them from a dry run");
    }
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Looking for installers", || {
        plan_installers(&StdFileSystem, &MacAppInspector, &home, &roots, ids)
    })?;
    ignore.filter(&mut plan);
    run_flow(
        "installer",
        a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan).command("installer"),
            Some(r) => CleanOutput::applied(&plan, r).command("installer"),
        },
        &|d| apply_installers(&StdFileSystem, &MacAppInspector, &Guarded::new(MacTrasher::new(), &ignore), &home, &roots, &plan, d),
    )?;
    Ok(())
}

fn run_large(args: LargeArgs) -> Result<()> {
    let home = home()?;
    let roots = canonical_dirs(&args.dirs)?;
    let a = &args.run;
    if a.apply && a.ids.is_empty() {
        bail!("large --apply needs --ids: these are your files, pick them from a dry run");
    }
    let ids = (!a.ids.is_empty()).then_some(a.ids.as_slice());
    let opts =
        LargeOptions { min_size: args.min_size.bytes(), older_than_days: args.older_than_days, now: SystemTime::now(), top: args.top };
    let ignore = ignore_list(&home)?;
    let mut plan = busy(a.json, "Looking for large files", || plan_large(&StdFileSystem, &home, &roots, &opts, ids))?;
    ignore.filter(&mut plan);
    run_flow(
        "large",
        a,
        &plan,
        &|verbose| render::clean_plan(&plan, verbose),
        &|report| match report {
            None => CleanOutput::dry_run(&plan).command("large"),
            Some(r) => CleanOutput::applied(&plan, r).command("large"),
        },
        &|d| apply_large(&StdFileSystem, &Guarded::new(MacTrasher::new(), &ignore), &home, &roots, &plan, d),
    )?;
    Ok(())
}

fn run_agents(args: AgentsArgs) -> Result<()> {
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
    let ignore = ignore_list(&home)?;
    ignore.filter(&mut report.plan);
    let r = run_flow(
        "agents",
        a,
        &report.plan,
        &|verbose| {
            render::agents(&report.agents);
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

fn run_skill(action: SkillAction) -> Result<()> {
    match action {
        SkillAction::Print => print!("{}", skill::SKILL_MD),
        SkillAction::Install { dir, force } => {
            let dir = match dir {
                Some(d) => d,
                None => home()?.join(".claude/skills"),
            };
            for w in skill::install(&dir, force)? {
                match w {
                    skill::Written::Created(p) => println!(" created   {}", p.display()),
                    skill::Written::Updated(p) => println!(" updated   {}", p.display()),
                    skill::Written::Unchanged(p) => println!(" unchanged {}", p.display()),
                }
            }
            println!(" Skill installed. Ask your agent something like \"free up space on my Mac\".");
        }
    }
    Ok(())
}

fn disposal(a: &ApplyArgs) -> Disposal {
    if a.permanent { Disposal::Permanent } else { Disposal::Trash }
}

/// Dry run, or confirm and apply. Shared by every command that removes things.
/// Returns the report when something was applied.
fn run_flow(
    command: &str,
    a: &ApplyArgs,
    plan: &CleanPlan,
    show_plan: &dyn Fn(bool),
    output: &dyn Fn(Option<&CleanReport>) -> CleanOutput,
    apply: &dyn Fn(Disposal) -> CleanReport,
) -> Result<Option<CleanReport>> {
    let print_json = |o: CleanOutput| -> Result<()> {
        println!("{}", serde_json::to_string_pretty(&o)?);
        Ok(())
    };
    let disposal = disposal(a);

    if !a.apply {
        if a.json {
            print_json(output(None))?;
        } else {
            show_plan(a.verbose);
            if !plan.items.is_empty() {
                println!("\n Dry run: nothing was changed. Re-run with --apply to move these items to the Trash.");
            }
        }
        return Ok(None);
    }

    if plan.items.is_empty() {
        if a.json {
            print_json(output(Some(&CleanReport { disposal, outcomes: Vec::new() })))?;
        } else {
            show_plan(false);
        }
        return Ok(None);
    }

    if !a.yes {
        if a.json {
            bail!("--json with --apply needs --yes (a prompt would corrupt the JSON output)");
        }
        if !std::io::stdin().is_terminal() {
            bail!("not running in a terminal: pass --yes to confirm non-interactively");
        }
    }
    if !a.json {
        show_plan(a.verbose);
    }
    if !a.yes {
        let (n, size) = (plan.items.len(), Size(plan.total()));
        let ok = match disposal {
            Disposal::Trash => confirm::yes_no(&format!("\n Move {n} items ({size}) to the Trash?")),
            Disposal::Permanent => {
                confirm::typed(&format!("\n PERMANENTLY delete {n} items ({size}). This cannot be undone."), "delete")
            }
        };
        if !ok {
            println!(" Cancelled. Nothing was changed.");
            return Ok(None);
        }
    }

    let paths: Vec<&std::path::Path> = plan.items.iter().map(|i| i.path.as_path()).collect();
    let before = volumes_of(&paths);
    let report = apply(disposal);
    // The items are gone now, so measure again by mount point.
    let after = volumes_of(&before.iter().map(|v| v.mount.as_str()).collect::<Vec<_>>());
    let volumes: Vec<VolumeDto> = before
        .iter()
        .filter_map(|b| {
            let a = after.iter().find(|a| a.mount == b.mount)?;
            Some(VolumeDto { mount: b.mount.clone(), free_bytes_before: b.free_bytes, free_bytes_after: a.free_bytes })
        })
        .collect();
    // The items are already gone: a history that cannot be written is a warning, not a failure.
    let log = FileHistory::in_home(&home()?);
    if let Err(e) = record_history(&log, command, &report, SystemTime::now()) {
        eprintln!("warning: could not write the history to {}: {e}", log.path().display());
    }
    if a.json {
        let mut out = output(Some(&report));
        out.volumes = Some(volumes);
        print_json(out)?;
    } else {
        render::clean_report(&report);
        render::free_space(&volumes, report.disposal);
    }
    Ok(Some(report))
}
