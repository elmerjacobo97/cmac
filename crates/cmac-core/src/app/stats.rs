use super::projects::find_artifacts;
use super::scan::{ScanOptions, scan};
use crate::domain::{Category, CategoryStat, NodeKind, PathStat, ScanIssue, StatsReport};
use crate::ports::{FileSystem, ProgressSink};
use crate::rules::Rule;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone)]
pub struct StatsOptions {
    /// "Current time", injected so age-based results are testable.
    pub now: SystemTime,
    /// Folders to search for project artifacts (node_modules, target/, ...).
    pub projects: Vec<PathBuf>,
}

/// One existing, measured location of a rule.
struct Loc {
    rule: usize,
    path: PathBuf,
    size: u64,
    files: u64,
}

pub fn stats(
    fs: &dyn FileSystem,
    home: &Path,
    rules: &[Rule],
    opts: &StatsOptions,
    progress: &dyn ProgressSink,
) -> StatsReport {
    let mut issues: Vec<ScanIssue> = Vec::new();
    let leaf = ScanOptions { depth: 0, top_files: 0, ..Default::default() };

    // 1. Measure every known location that exists.
    let mut locs: Vec<Loc> = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        for rel in rule.locations {
            let path = home.join(rel);
            match fs.stat(&path) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    issues.push(ScanIssue::from_io(path, &e));
                    continue;
                }
            }
            if let Ok(r) = scan(fs, &path, &leaf, progress) {
                issues.extend(r.issues);
                locs.push(Loc { rule: i, path, size: r.total_size, files: r.files });
            }
        }
    }

    // 2. Nested locations (Caches/Homebrew inside Caches) must not be counted twice.
    subtract_nested(&mut locs);

    // 3. Group by rule.
    let mut stats: Vec<CategoryStat> = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let mine: Vec<&Loc> = locs.iter().filter(|l| l.rule == i && l.size > 0).collect();
        if mine.is_empty() {
            continue;
        }
        let old_bytes = rule.old_after_days.map(|days| {
            let cutoff = opts.now.checked_sub(Duration::from_secs(days * 86_400)).unwrap_or(SystemTime::UNIX_EPOCH);
            mine.iter().map(|l| old_bytes(fs, &l.path, cutoff)).sum()
        });
        stats.push(CategoryStat {
            category: rule.category,
            total: mine.iter().map(|l| l.size).sum(),
            files: mine.iter().map(|l| l.files).sum(),
            paths: mine.iter().map(|l| PathStat { path: l.path.clone(), size: l.size, files: l.files }).collect(),
            old_bytes,
            old_after_days: rule.old_after_days,
        });
    }

    // 4. Project artifacts, only when the caller asked for them.
    let mut by_cat: BTreeMap<&'static str, (Category, Vec<PathBuf>)> = BTreeMap::new();
    for root in &opts.projects {
        let search = find_artifacts(fs, root);
        issues.extend(search.issues);
        for f in search.found {
            by_cat.entry(f.category.id).or_insert_with(|| (f.category, Vec::new())).1.push(f.path);
        }
    }
    for (category, paths) in by_cat.into_values() {
        let measured: Vec<(PathBuf, Option<crate::domain::ScanReport>)> = paths
            .into_par_iter()
            .map(|p| {
                let r = scan(fs, &p, &leaf, progress).ok();
                (p, r)
            })
            .collect();
        let mut path_stats = Vec::new();
        for (path, r) in measured {
            if let Some(r) = r {
                issues.extend(r.issues);
                if r.total_size > 0 {
                    path_stats.push(PathStat { path, size: r.total_size, files: r.files });
                }
            }
        }
        if path_stats.is_empty() {
            continue;
        }
        path_stats.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        stats.push(CategoryStat {
            category,
            total: path_stats.iter().map(|p| p.size).sum(),
            files: path_stats.iter().map(|p| p.files).sum(),
            paths: path_stats,
            old_bytes: None,
            old_after_days: None,
        });
    }

    stats.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.category.id.cmp(b.category.id)));
    issues.sort_by(|a, b| a.path.cmp(&b.path));
    issues.dedup();
    StatsReport { categories: stats, issues }
}

/// For every location P, subtract the locations directly nested inside it.
/// "Directly" matters: with A > B > C, B already includes C, so A only loses B.
fn subtract_nested(locs: &mut [Loc]) {
    let paths: Vec<PathBuf> = locs.iter().map(|l| l.path.clone()).collect();
    let sizes: Vec<(u64, u64)> = locs.iter().map(|l| (l.size, l.files)).collect();
    for (p, loc) in locs.iter_mut().enumerate() {
        for (c, child) in paths.iter().enumerate() {
            if c == p || child == &paths[p] || !child.starts_with(&paths[p]) {
                continue;
            }
            let has_middle = paths
                .iter()
                .enumerate()
                .any(|(m, mid)| m != p && m != c && mid != child && mid != &paths[p] && child.starts_with(mid) && mid.starts_with(&paths[p]));
            if !has_middle {
                loc.size = loc.size.saturating_sub(sizes[c].0);
                loc.files = loc.files.saturating_sub(sizes[c].1);
            }
        }
    }
}

/// Bytes in regular files last modified before `cutoff`. Does not follow symlinks.
fn old_bytes(fs: &dyn FileSystem, dir: &Path, cutoff: SystemTime) -> u64 {
    let Ok(listing) = fs.read_dir(dir) else { return 0 };
    listing
        .entries
        .iter()
        .map(|e| match e.kind {
            NodeKind::Dir => old_bytes(fs, &e.path, cutoff),
            NodeKind::File if e.modified.is_some_and(|m| m < cutoff) => e.disk_size,
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Risk;
    use crate::ports::NoProgress;
    use crate::rules::{CATALOG, projects};
    use crate::testing::FakeFileSystem;

    const HOME: &str = "/Users/me";

    fn opts() -> StatsOptions {
        StatsOptions { now: SystemTime::UNIX_EPOCH + Duration::from_secs(100 * 86_400), projects: vec![] }
    }

    fn run(fs: &FakeFileSystem, opts: &StatsOptions) -> StatsReport {
        stats(fs, Path::new(HOME), CATALOG, opts, &NoProgress)
    }

    fn total(r: &StatsReport, id: &str) -> Option<u64> {
        r.categories.iter().find(|c| c.category.id == id).map(|c| c.total)
    }

    #[test]
    fn missing_locations_are_skipped_silently() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        let r = run(&fs, &opts());
        assert!(r.categories.is_empty());
        assert!(r.issues.is_empty());
    }

    #[test]
    fn nested_locations_are_not_double_counted() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Library", 0);
        fs.dir("/Users/me/Library/Caches", 0);
        fs.file("/Users/me/Library/Caches/app.bin", 3_000);
        fs.dir("/Users/me/Library/Caches/Homebrew", 0);
        fs.file("/Users/me/Library/Caches/Homebrew/bottle.tar", 7_000);
        let r = run(&fs, &opts());
        assert_eq!(total(&r, "user-caches"), Some(3_000));
        assert_eq!(total(&r, "homebrew-cache"), Some(7_000));
        let sum: u64 = r.categories.iter().map(|c| c.total).sum();
        assert_eq!(sum, 10_000);
    }

    #[test]
    fn downloads_report_old_bytes() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Downloads", 0);
        let day = |n: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(n * 86_400);
        fs.file_modified("/Users/me/Downloads/old.zip", 8_000, day(10)); // 90 days old
        fs.file_modified("/Users/me/Downloads/new.zip", 2_000, day(95)); // 5 days old
        let r = run(&fs, &opts());
        let d = r.categories.iter().find(|c| c.category.id == "downloads").unwrap();
        assert_eq!(d.total, 10_000);
        assert_eq!(d.old_bytes, Some(8_000));
        assert_eq!(d.category.risk, Risk::Review);
    }

    #[test]
    fn project_artifacts_only_with_projects_option() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/proj", 0);
        fs.dir("/proj/app", 0);
        fs.dir("/proj/app/node_modules", 0);
        fs.file("/proj/app/node_modules/x.js", 5_000);

        assert!(run(&fs, &opts()).categories.is_empty());

        let with = StatsOptions { projects: vec!["/proj".into()], ..opts() };
        let r = run(&fs, &with);
        assert_eq!(total(&r, projects::NODE_MODULES.id), Some(5_000));
        assert_eq!(r.total_for(Risk::Safe), 5_000);
    }

    #[test]
    fn categories_sorted_by_size_desc() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/.npm", 0);
        fs.file("/Users/me/.npm/a", 1_000);
        fs.dir("/Users/me/.cache", 0);
        fs.file("/Users/me/.cache/b", 9_000);
        let r = run(&fs, &opts());
        let ids: Vec<_> = r.categories.iter().map(|c| c.category.id).collect();
        assert_eq!(ids, vec!["dot-cache", "npm-cache"]);
    }
}
