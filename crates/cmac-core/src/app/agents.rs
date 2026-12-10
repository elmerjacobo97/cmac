//! Launch agents and daemons: what runs in the background, who installed it, and
//! whether it can still run. Only broken jobs in `~/Library/LaunchAgents` are removable.

use super::apps::{Installed, claims, discover, strip_decorations, valid_id, vendor};
use super::clean::item_id;
use super::guard::{check_live, dispose};
use crate::domain::{
    Agent, AgentScope, AgentStatus, AgentsReport, CleanPlan, CleanReport, Disposal, ItemOutcome, NodeKind, Outcome,
    PlanItem, Skipped,
};
use crate::ports::{AppInspector, FileSystem, LaunchInspector, LaunchJob, Trasher};
use crate::rules::files::{AGENT_DIRS, BROKEN_AGENT};
use crate::safety::{is_protected, is_within_allowed_roots};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

fn status(fs: &dyn FileSystem, job: &std::io::Result<LaunchJob>) -> AgentStatus {
    let job = match job {
        Ok(j) => j,
        Err(e) => return AgentStatus::Broken(format!("unreadable plist: {e}")),
    };
    let Some(program) = &job.program else {
        return AgentStatus::Broken(if job.label.is_none() { "empty plist".into() } else { "no program to run".into() });
    };
    if !program.is_absolute() {
        return AgentStatus::Unknown(format!("relative program path {}", program.display()));
    }
    // A program on an external drive that is not plugged in is not "missing".
    let mut comps = program.components();
    if let (Some(Component::RootDir), Some(Component::Normal(v)), Some(Component::Normal(vol))) =
        (comps.next(), comps.next(), comps.next())
        && v == "Volumes"
        && fs.stat(&Path::new("/Volumes").join(vol)).is_err()
    {
        return AgentStatus::Unknown("program is on a volume that is not mounted".into());
    }
    match fs.stat(program) {
        Ok(_) => AgentStatus::Ok,
        Err(e) if e.kind() == ErrorKind::NotFound => AgentStatus::Broken(format!("program not found: {}", program.display())),
        Err(e) => AgentStatus::Unknown(format!("cannot check the program: {e}")),
    }
}

/// The installed app (or package manager) a job belongs to.
fn owner(key: &str, apps: &[Installed]) -> Option<String> {
    let norm = strip_decorations(key).to_lowercase();
    if norm.starts_with("homebrew.") {
        return Some("Homebrew".into());
    }
    if let Some(a) =
        apps.iter().filter(|a| valid_id(&a.id_lower) && claims(&norm, &a.id_lower)).max_by_key(|a| a.id_lower.len())
    {
        return Some(a.name());
    }
    let v = vendor(&norm);
    apps.iter().find(|a| valid_id(&a.id_lower) && vendor(&a.id_lower) == v).map(|a| format!("{} (same vendor)", a.name()))
}

pub fn list_agents(fs: &dyn FileSystem, launch: &dyn LaunchInspector, apps: &dyn AppInspector, home: &Path) -> AgentsReport {
    let installed = discover(fs, apps, home, &mut Vec::new());
    let loaded = launch.loaded_labels().unwrap_or_default();
    let mut agents = Vec::new();
    let mut skipped = Vec::new();
    for (dir, user) in AGENT_DIRS {
        let dir = if *user { home.join(dir) } else { PathBuf::from(dir) };
        let listing = match fs.read_dir(&dir) {
            Ok(l) => l,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                skipped.push(Skipped { what: dir.display().to_string(), reason: e.to_string() });
                continue;
            }
        };
        for e in listing.entries {
            if !matches!(e.kind, NodeKind::File | NodeKind::Symlink) || e.path.extension().is_none_or(|x| x != "plist") {
                continue;
            }
            let job = launch.read_job(&e.path);
            let status = status(fs, &job);
            let job = job.unwrap_or_default();
            let file = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let key = job.label.clone().unwrap_or_else(|| file.clone());
            agents.push(Agent {
                loaded: job.label.as_ref().is_some_and(|l| loaded.contains(l)),
                owner: owner(&key, &installed),
                path: e.path,
                label: job.label,
                program: job.program,
                scope: if *user { AgentScope::User } else { AgentScope::System },
                run_at_load: job.run_at_load,
                keep_alive: job.keep_alive,
                status,
            });
        }
    }
    agents.sort_by(|a, b| (a.scope == AgentScope::System, &a.path).cmp(&(b.scope == AgentScope::System, &b.path)));

    let items = agents
        .iter()
        .filter(|a| a.scope == AgentScope::User && matches!(a.status, AgentStatus::Broken(_)))
        .map(|a| {
            let size = fs.stat(&a.path).map(|e| e.disk_size).unwrap_or(0);
            let kind = fs.stat(&a.path).map(|e| e.kind).unwrap_or(NodeKind::File);
            PlanItem { id: item_id(&a.path), category: BROKEN_AGENT, path: a.path.clone(), size, kind }
        })
        .collect();
    AgentsReport { agents, plan: CleanPlan { items, skipped } }
}

/// Moves broken user agents away. Each one is re-read: if it can run again, it stays.
pub fn apply_agents(
    fs: &dyn FileSystem,
    launch: &dyn LaunchInspector,
    trasher: &dyn Trasher,
    home: &Path,
    plan: &CleanPlan,
    disposal: Disposal,
) -> CleanReport {
    let agents_dir = home.join("Library/LaunchAgents");
    let outcomes = plan
        .items
        .iter()
        .map(|item| {
            let check = || -> Result<(), String> {
                if item.category.id != BROKEN_AGENT.id
                    || item.path.parent() != Some(agents_dir.as_path())
                    || is_protected(&item.path, home)
                    || !is_within_allowed_roots(&item.path, &[home.to_path_buf()])
                {
                    return Err("not a launch agent in ~/Library/LaunchAgents".into());
                }
                check_live(fs, item)?;
                match status(fs, &launch.read_job(&item.path)) {
                    AgentStatus::Broken(_) => Ok(()),
                    _ => Err("no longer broken".into()),
                }
            };
            let outcome = match check() {
                Ok(()) => dispose(trasher, item, disposal),
                Err(why) => Outcome::Skipped(why),
            };
            ItemOutcome { item: item.clone(), outcome }
        })
        .collect();
    CleanReport { disposal, outcomes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeAppInspector, FakeFileSystem, FakeLaunchInspector, FakeTrasher};

    const HOME: &str = "/Users/me";
    const UA: &str = "/Users/me/Library/LaunchAgents";

    fn job(label: &str, program: &str) -> LaunchJob {
        LaunchJob { label: Some(label.into()), program: Some(program.into()), run_at_load: true, keep_alive: false }
    }

    fn setup() -> (FakeFileSystem, FakeLaunchInspector, FakeAppInspector) {
        let mut fs = FakeFileSystem::new();
        let mut l = FakeLaunchInspector::default();
        let mut apps = FakeAppInspector::default();
        for d in [HOME, "/Users/me/Library", UA, "/Library", "/Library/LaunchDaemons", "/Applications", "/opt", "/Volumes"] {
            fs.dir(d, 0);
        }
        fs.dir("/Applications/zoom.us.app", 0);
        apps.app("/Applications/zoom.us.app", "us.zoom.xos", Some("zoom.us"));
        fs.file("/opt/watchman", 1);
        let agents = [
            ("homebrew.mxcl.watchman.plist", Some(job("homebrew.mxcl.watchman", "/opt/watchman"))),
            ("com.google.keystone.agent.plist", Some(LaunchJob::default())),
            ("com.gone.helper.plist", Some(job("com.gone.helper", "/Applications/Gone.app/helper"))),
            ("com.ext.tool.plist", Some(job("com.ext.tool", "/Volumes/Ext/tool"))),
            ("garbage.plist", None),
        ];
        for (name, j) in agents {
            let p = format!("{UA}/{name}");
            fs.file(&p, 4_096);
            if let Some(j) = j {
                l.job(&p, j);
            }
        }
        fs.file("/Library/LaunchDaemons/us.zoom.ZoomDaemon.plist", 4_096);
        l.job("/Library/LaunchDaemons/us.zoom.ZoomDaemon.plist", job("us.zoom.ZoomDaemon", "/Applications/zoom.us.app/d"));
        l.loaded("homebrew.mxcl.watchman");
        (fs, l, apps)
    }

    fn by_file<'a>(r: &'a AgentsReport, name: &str) -> &'a Agent {
        r.agents.iter().find(|a| a.path.file_name().unwrap() == name).unwrap()
    }

    #[test]
    fn classifies_agents() {
        let (fs, l, apps) = setup();
        let r = list_agents(&fs, &l, &apps, Path::new(HOME));
        let w = by_file(&r, "homebrew.mxcl.watchman.plist");
        assert_eq!(w.status, AgentStatus::Ok);
        assert!(w.loaded);
        assert_eq!(w.owner.as_deref(), Some("Homebrew"));
        assert!(matches!(by_file(&r, "com.google.keystone.agent.plist").status, AgentStatus::Broken(ref m) if m == "empty plist"));
        assert!(matches!(by_file(&r, "com.gone.helper.plist").status, AgentStatus::Broken(ref m) if m.contains("not found")));
        assert!(matches!(by_file(&r, "com.ext.tool.plist").status, AgentStatus::Unknown(_)));
        assert!(matches!(by_file(&r, "garbage.plist").status, AgentStatus::Broken(_)));
        let z = by_file(&r, "us.zoom.ZoomDaemon.plist");
        assert_eq!(z.scope, AgentScope::System);
        assert_eq!(z.owner.as_deref(), Some("zoom.us (same vendor)"));
    }

    #[test]
    fn only_broken_user_agents_are_items() {
        let (mut fs, mut l, apps) = setup();
        // A broken system daemon is reported but never planned.
        fs.file("/Library/LaunchDaemons/com.dead.plist", 4_096);
        l.job("/Library/LaunchDaemons/com.dead.plist", job("com.dead", "/nope"));
        let r = list_agents(&fs, &l, &apps, Path::new(HOME));
        let mut names: Vec<_> = r.plan.items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, vec!["com.gone.helper.plist", "com.google.keystone.agent.plist", "garbage.plist"]);
    }

    #[test]
    fn apply_rechecks_brokenness_and_location() {
        let (mut fs, mut l, apps) = setup();
        let mut r = list_agents(&fs, &l, &apps, Path::new(HOME));
        // The app came back: its helper exists again.
        fs.dir("/Applications/Gone.app", 0);
        fs.file("/Applications/Gone.app/helper", 1);
        // A forged item pointing at a system daemon.
        r.plan.items.push(PlanItem {
            id: "x".into(),
            category: BROKEN_AGENT,
            path: "/Library/LaunchDaemons/us.zoom.ZoomDaemon.plist".into(),
            size: 1,
            kind: NodeKind::File,
        });
        l.job(&format!("{UA}/garbage.plist"), LaunchJob::default());
        let t = FakeTrasher::default();
        let rep = apply_agents(&fs, &l, &t, Path::new(HOME), &r.plan, Disposal::Trash);
        let mut trashed: Vec<_> = t.trashed().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        trashed.sort();
        assert_eq!(trashed, vec!["com.google.keystone.agent.plist", "garbage.plist"]);
        assert_eq!(rep.count(|o| matches!(o, Outcome::Skipped(_))), 2);
    }
}
