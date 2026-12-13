//! `cmac status`. Reads only.

use std::path::Path;

use crate::app::stats::{StatsOptions, stats_matching};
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
    let sizes = stats_matching(
        fs,
        home,
        rules,
        opts,
        |r| {
            let excluded = opts.exclude_categories.iter().any(|e| e == r.category.id);
            (r.category.risk == Risk::Safe && r.clean != CleanPolicy::Never && !excluded)
                || r.category.id == "trash"
        },
        progress,
    );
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
        volumes: system.volumes(),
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
        let opts = StatsOptions { now: SystemTime::UNIX_EPOCH, ..Default::default() };
        let r = status(&fs, &FakeSystemInspector, Path::new("/u"), CATALOG, &opts, &NoProgress);
        assert_eq!((r.safe_bytes, r.trash_bytes), (300, Some(40)));
        assert!(r.disk.is_none() && r.battery.is_none());
    }

    #[test]
    fn skips_non_safe_categories_except_trash() {
        use std::path::PathBuf;
        use std::sync::Mutex;

        struct SeenDirs(Mutex<Vec<PathBuf>>);
        impl ProgressSink for SeenDirs {
            fn on_dir_scanned(&self, _: u64, current: &Path) {
                self.0.lock().unwrap().push(current.to_path_buf());
            }
        }

        let mut fs = FakeFileSystem::new();
        for dir in ["/u", "/u/.npm", "/u/Downloads", "/u/.ollama", "/u/.ollama/models", "/u/.Trash"] {
            fs.dir(dir, 0);
        }
        fs.file("/u/.npm/pkg.tgz", 500);
        fs.file("/u/Downloads/movie.mkv", 9_000);
        fs.file("/u/.ollama/models/weights.bin", 50_000);
        fs.file("/u/.Trash/old", 100);

        let seen = SeenDirs(Mutex::new(Vec::new()));
        let opts = StatsOptions { now: SystemTime::UNIX_EPOCH, ..Default::default() };
        let r = status(&fs, &FakeSystemInspector, Path::new("/u"), CATALOG, &opts, &seen);
        assert_eq!((r.safe_bytes, r.trash_bytes), (500, Some(100)));

        let visited = seen.0.into_inner().unwrap();
        assert!(visited.contains(&PathBuf::from("/u/.npm")));
        assert!(visited.contains(&PathBuf::from("/u/.Trash")));
        assert!(!visited.iter().any(|p| p.starts_with("/u/Downloads") || p.starts_with("/u/.ollama")));
    }

    #[test]
    fn excludes_review_subfolders_nested_under_safe_logs() {
        let mut fs = FakeFileSystem::new();
        for dir in [
            "/u",
            "/u/Library",
            "/u/Library/Logs",
            "/u/Library/Logs/DiagnosticReports",
        ] {
            fs.dir(dir, 0);
        }
        fs.file("/u/Library/Logs/app.log", 700);
        fs.file("/u/Library/Logs/DiagnosticReports/app.crash", 800);
        let opts = StatsOptions { now: SystemTime::UNIX_EPOCH, ..Default::default() };
        let r = status(&fs, &FakeSystemInspector, Path::new("/u"), CATALOG, &opts, &NoProgress);
        assert_eq!(r.safe_bytes, 700);

        let excluded = StatsOptions {
            exclude_categories: vec!["user-logs".into()],
            ..opts
        };
        let r2 = status(&fs, &FakeSystemInspector, Path::new("/u"), CATALOG, &excluded, &NoProgress);
        assert_eq!(r2.safe_bytes, 0);
    }
}
