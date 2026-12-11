//! `cmac status`. Reads only.

use std::path::Path;

use crate::app::stats::{StatsOptions, stats};
use crate::domain::{CleanPolicy, Risk, StatusReport};
use crate::ports::{FileSystem, ProgressSink, SystemInspector};
use crate::rules::Rule;

const BUSIEST: usize = 3;

pub fn status(
    fs: &dyn FileSystem,
    system: &dyn SystemInspector,
    home: &Path,
    rules: &[Rule],
    opts: &StatsOptions,
    progress: &dyn ProgressSink,
) -> StatusReport {
    // Probed before the disk walk, which would show up as load.
    let load = system.load();
    let processes = system.processes(BUSIEST);
    let sizes = stats(fs, home, rules, opts, progress);
    let safe_bytes = sizes
        .categories
        .iter()
        .filter(|c| c.category.risk == Risk::Safe)
        .filter(|c| rules.iter().any(|r| r.category.id == c.category.id && r.clean != CleanPolicy::Never))
        .map(|c| c.total)
        .sum();
    let trash = home.join(".Trash");
    let unreadable = sizes.issues.iter().any(|i| i.permission_denied && i.path.starts_with(&trash));
    let trash_bytes = (!unreadable)
        .then(|| sizes.categories.iter().find(|c| c.category.id == "trash").map_or(0, |c| c.total));
    StatusReport {
        disk: system.disk(home),
        memory: system.memory(),
        load,
        processes,
        uptime: system.uptime(),
        battery: system.battery(),
        safe_bytes,
        trash_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::NoProgress;
    use crate::rules::CATALOG;
    use crate::testing::{FakeFileSystem, FakeSystemInspector};
    use std::time::SystemTime;

    #[test]
    fn adds_up_safe_caches_and_the_trash() {
        let mut fs = FakeFileSystem::new();
        for dir in ["/u", "/u/.npm", "/u/.npm/_cacache", "/u/Downloads", "/u/.Trash"] {
            fs.dir(dir, 0);
        }
        fs.file("/u/.npm/_cacache/a", 300);
        fs.file("/u/Downloads/mine", 5_000);
        fs.file("/u/.Trash/old", 40);
        let opts = StatsOptions { now: SystemTime::UNIX_EPOCH, projects: Vec::new() };
        let r = status(&fs, &FakeSystemInspector, Path::new("/u"), CATALOG, &opts, &NoProgress);
        assert_eq!((r.safe_bytes, r.trash_bytes), (300, Some(40)));
        assert!(r.disk.is_none() && r.battery.is_none());
    }
}
