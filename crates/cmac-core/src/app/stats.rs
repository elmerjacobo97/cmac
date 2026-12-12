use super::projects::find_artifacts;
use super::scan::{ScanOptions, scan_with_cutoff};
use crate::domain::{Category, CategoryStat, NodeKind, PathStat, ScanIssue, ScanReport, StatsReport};
use crate::ports::{FileSystem, ProgressSink};
use crate::rules::Rule;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone)]
pub struct StatsOptions {
    /// "Current time", injected so age-based results are testable.
    pub now: SystemTime,
    /// Folders to search for project artifacts (node_modules, target/, ...).
    pub projects: Vec<PathBuf>,
    /// Category ids omitted from results (e.g. from `config.toml`).
    pub exclude_categories: Vec<String>,
}

impl Default for StatsOptions {
    fn default() -> Self {
        Self {
            now: SystemTime::UNIX_EPOCH,
            projects: Vec::new(),
            exclude_categories: Vec::new(),
        }
    }
}

/// One existing, measured location of a rule.
struct Loc {
    rule: usize,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    files: u64,
    old_bytes: u64,
}

struct Target {
    rule: usize,
    path: PathBuf,
    is_dir: bool,
}

/// Accumulates directory progress monotonically across parallel `scan` calls.
struct TotalProgress<'a> {
    inner: &'a dyn ProgressSink,
    dirs: AtomicU64,
}

impl ProgressSink for TotalProgress<'_> {
    fn on_dir_scanned(&self, _: u64, current: &Path) {
        let n = self.dirs.fetch_add(1, Ordering::Relaxed) + 1;
        self.inner.on_dir_scanned(n, current);
    }
}

pub fn stats(
    fs: &dyn FileSystem,
    home: &Path,
    rules: &[Rule],
    opts: &StatsOptions,
    progress: &dyn ProgressSink,
) -> StatsReport {
    stats_matching(
        fs,
        home,
        rules,
        opts,
        |r| !opts.exclude_categories.iter().any(|e| e == r.category.id),
        progress,
    )
}

/// Like [`stats`], measuring only rules where `include` returns true while still
/// skipping any nested locations owned by other rules in `rules`.
pub(crate) fn stats_matching(
    fs: &dyn FileSystem,
    home: &Path,
    rules: &[Rule],
    opts: &StatsOptions,
    include: impl Fn(&Rule) -> bool + Sync,
    progress: &dyn ProgressSink,
) -> StatsReport {
    let mut issues: Vec<ScanIssue> = Vec::new();
    let total_progress = TotalProgress { inner: progress, dirs: AtomicU64::new(0) };

    // 1. Stat every rule location so nested locations (even excluded ones) can be skipped.
    let mut all_targets: Vec<Target> = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let wanted = include(rule);
        for rel in rule.locations {
            let path = home.join(rel);
            match fs.stat(&path) {
                Ok(entry) => all_targets.push(Target { rule: i, path, is_dir: entry.kind == NodeKind::Dir }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    if wanted {
                        issues.push(ScanIssue::from_io(path, &e));
                    }
                }
            }
        }
    }

    // 2. Measure included locations in parallel, skipping nested directories owned by other rules
    //    and accumulating `old_bytes` in the same pass.
    let nested_dirs: Vec<&Path> = all_targets.iter().filter(|t| t.is_dir).map(|t| t.path.as_path()).collect();
    let scan_jobs: Vec<(&Target, Vec<PathBuf>, Option<SystemTime>)> = all_targets
        .iter()
        .filter(|t| include(&rules[t.rule]))
        .map(|t| {
            let skip_paths = nested_dirs
                .iter()
                .filter(|p| **p != t.path && p.starts_with(&t.path))
                .map(|p| (*p).to_path_buf())
                .collect();
            let cutoff = rules[t.rule].old_after_days.map(|days| {
                opts.now.checked_sub(Duration::from_secs(days.saturating_mul(86_400))).unwrap_or(SystemTime::UNIX_EPOCH)
            });
            (t, skip_paths, cutoff)
        })
        .collect();

    let measured_locs: Vec<(Loc, Vec<ScanIssue>)> = scan_jobs
        .into_par_iter()
        .filter_map(|(t, skip_paths, cutoff)| {
            let loc_opts = ScanOptions { depth: 0, top_files: 0, skip_paths, ..Default::default() };
            let (r, old) = scan_with_cutoff(fs, &t.path, &loc_opts, cutoff, &total_progress).ok()?;
            Some((
                Loc {
                    rule: t.rule,
                    path: t.path.clone(),
                    is_dir: t.is_dir,
                    size: r.total_size,
                    files: r.files,
                    old_bytes: old,
                },
                r.issues,
            ))
        })
        .collect();

    let mut locs: Vec<Loc> = Vec::with_capacity(measured_locs.len());
    for (loc, loc_issues) in measured_locs {
        issues.extend(loc_issues);
        locs.push(loc);
    }

    // Nested directory targets were already excluded via `skip_paths`. Subtract any
    // non-directory nested location (e.g. a file or symlink rule inside a directory rule).
    subtract_nested_non_dirs(&mut locs);

    // 3. Group by rule.
    let mut stats: Vec<CategoryStat> = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let mine: Vec<&Loc> = locs.iter().filter(|l| l.rule == i && l.size > 0).collect();
        if mine.is_empty() {
            continue;
        }
        let old_bytes = rule.old_after_days.map(|_| mine.iter().map(|l| l.old_bytes).sum());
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
    let searches: Vec<_> = opts.projects.par_iter().map(|root| find_artifacts(fs, root)).collect();
    let mut by_cat: BTreeMap<&'static str, (Category, Vec<PathBuf>)> = BTreeMap::new();
    for search in searches {
        issues.extend(search.issues);
        for f in search.found {
            if opts.exclude_categories.iter().any(|e| e == f.category.id) {
                continue;
            }
            by_cat.entry(f.category.id).or_insert_with(|| (f.category, Vec::new())).1.push(f.path);
        }
    }
    let leaf = ScanOptions { depth: 0, top_files: 0, ..Default::default() };
    for (category, paths) in by_cat.into_values() {
        let measured: Vec<(PathBuf, Option<ScanReport>)> = paths
            .into_par_iter()
            .map(|p| {
                let r = scan_with_cutoff(fs, &p, &leaf, None, &total_progress).ok().map(|(r, _)| r);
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

/// Subtracts non-directory rule locations nested directly inside a parent location
/// (directories were already excluded during traversal via `skip_paths`).
fn subtract_nested_non_dirs(locs: &mut [Loc]) {
    let paths: Vec<PathBuf> = locs.iter().map(|l| l.path.clone()).collect();
    let meta: Vec<(bool, u64, u64)> = locs.iter().map(|l| (l.is_dir, l.size, l.files)).collect();
    for (p, loc) in locs.iter_mut().enumerate() {
        for (c, child) in paths.iter().enumerate() {
            if meta[c].0 || c == p || child == &paths[p] || !child.starts_with(&paths[p]) {
                continue;
            }
            let has_middle = paths
                .iter()
                .enumerate()
                .any(|(m, mid)| m != p && m != c && mid != child && mid != &paths[p] && child.starts_with(mid) && mid.starts_with(&paths[p]));
            if !has_middle {
                loc.size = loc.size.saturating_sub(meta[c].1);
                loc.files = loc.files.saturating_sub(meta[c].2);
            }
        }
    }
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
        StatsOptions {
            now: SystemTime::UNIX_EPOCH + Duration::from_secs(100 * 86_400),
            projects: vec![],
            exclude_categories: vec![],
        }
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

    #[test]
    fn downloads_old_bytes_counts_subdirs_and_hardlinks_once() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Downloads", 0);
        fs.dir("/Users/me/Downloads/archive", 0);
        let day = |n: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(n * 86_400);
        fs.file_modified("/Users/me/Downloads/archive/old.iso", 6_000, day(10));
        fs.file_modified("/Users/me/Downloads/archive/fresh.iso", 4_000, day(95));
        fs.hardlink("/Users/me/Downloads/dup_a", "/Users/me/Downloads/dup_b", 5_000, 1, 77);
        let r = run(&fs, &opts());
        let d = r.categories.iter().find(|c| c.category.id == "downloads").unwrap();
        assert_eq!(d.total, 15_000);
        assert_eq!(d.old_bytes, Some(6_000));
    }

    #[test]
    fn stats_matching_skips_excluded_nested_rules_and_reports_monotonic_progress() {
        use crate::domain::{Category, CleanPolicy};
        use std::sync::Mutex;

        struct RecordingProgress(Mutex<Vec<u64>>);
        impl ProgressSink for RecordingProgress {
            fn on_dir_scanned(&self, dirs_so_far: u64, _: &Path) {
                self.0.lock().unwrap().push(dirs_so_far);
            }
        }

        let rules = [
            Rule {
                category: Category { id: "safe-parent", name: "Safe", description: "", risk: Risk::Safe, hint: "" },
                locations: &["Caches"],
                old_after_days: None,
                clean: CleanPolicy::Contents,
            },
            Rule {
                category: Category { id: "review-child", name: "Review", description: "", risk: Risk::Review, hint: "" },
                locations: &["Caches/KeepMe"],
                old_after_days: None,
                clean: CleanPolicy::Never,
            },
        ];

        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Caches", 0);
        fs.dir("/Users/me/Caches/sub", 0);
        fs.file("/Users/me/Caches/sub/a.bin", 2_500);
        fs.dir("/Users/me/Caches/KeepMe", 0);
        fs.file("/Users/me/Caches/KeepMe/secret.bin", 9_000);

        let progress = RecordingProgress(Mutex::new(Vec::new()));
        let r = stats_matching(&fs, Path::new(HOME), &rules, &opts(), |r| r.category.risk == Risk::Safe, &progress);
        assert_eq!(total(&r, "safe-parent"), Some(2_500));
        assert_eq!(total(&r, "review-child"), None);

        let counts = progress.0.into_inner().unwrap();
        assert_eq!(counts, (1..=counts.len() as u64).collect::<Vec<_>>());
    }

    #[test]
    fn new_nested_categories_are_attributed_without_double_counting() {
        let mut fs = FakeFileSystem::new();
        for dir in [
            HOME,
            "/Users/me/Library",
            "/Users/me/Library/Caches",
            "/Users/me/Library/Caches/pip",
            "/Users/me/Library/Caches/org.swift.swiftpm",
            "/Users/me/Library/Caches/CocoaPods",
            "/Users/me/Library/Caches/ms-playwright",
            "/Users/me/Library/Caches/JetBrains",
            "/Users/me/Library/Logs",
            "/Users/me/Library/Logs/DiagnosticReports",
            "/Users/me/Library/Developer",
            "/Users/me/Library/Developer/Xcode",
            "/Users/me/Library/Developer/Xcode/watchOS DeviceSupport",
            "/Users/me/Library/Developer/Xcode/tvOS DeviceSupport",
            "/Users/me/Library/Developer/Xcode/visionOS DeviceSupport",
            "/Users/me/.cache",
            "/Users/me/.cache/mypy",
        ] {
            fs.dir(dir, 0);
        }
        fs.file("/Users/me/Library/Caches/app.bin", 1_000);
        fs.file("/Users/me/Library/Caches/pip/wheel", 2_000);
        fs.file("/Users/me/.cache/mypy/cache", 1_500);
        fs.file("/Users/me/.cache/other", 500);
        fs.file("/Users/me/Library/Caches/org.swift.swiftpm/pkg", 3_000);
        fs.file("/Users/me/Library/Caches/CocoaPods/spec", 4_000);
        fs.file("/Users/me/Library/Caches/ms-playwright/chromium", 5_000);
        fs.file("/Users/me/Library/Caches/JetBrains/idx", 6_000);
        fs.file("/Users/me/Library/Logs/app.log", 700);
        fs.file("/Users/me/Library/Logs/DiagnosticReports/app.crash", 800);
        fs.file("/Users/me/Library/Developer/Xcode/watchOS DeviceSupport/sym", 1_100);
        fs.file("/Users/me/Library/Developer/Xcode/tvOS DeviceSupport/sym", 1_200);
        fs.file("/Users/me/Library/Developer/Xcode/visionOS DeviceSupport/sym", 1_300);

        let r = run(&fs, &opts());
        assert_eq!(total(&r, "user-caches"), Some(1_000));
        assert_eq!(total(&r, "python-caches"), Some(3_500));
        assert_eq!(total(&r, "dot-cache"), Some(500));
        assert_eq!(total(&r, "swiftpm-cache"), Some(3_000));
        assert_eq!(total(&r, "cocoapods-cache"), Some(4_000));
        assert_eq!(total(&r, "playwright-cache"), Some(5_000));
        assert_eq!(total(&r, "jetbrains-cache"), Some(6_000));
        assert_eq!(total(&r, "user-logs"), Some(700));
        assert_eq!(total(&r, "diagnostic-reports"), Some(800));
        assert_eq!(total(&r, "xcode-device-support"), Some(3_600));
        let sum: u64 = r.categories.iter().map(|c| c.total).sum();
        assert_eq!(sum, 28_100);
    }

    #[test]
    fn excluded_categories_are_omitted_without_leaking_nested_bytes() {
        let mut fs = FakeFileSystem::new();
        fs.dir(HOME, 0);
        fs.dir("/Users/me/Library", 0);
        fs.dir("/Users/me/Library/Caches", 0);
        fs.file("/Users/me/Library/Caches/app.bin", 1_000);
        fs.dir("/Users/me/Library/Caches/JetBrains", 0);
        fs.file("/Users/me/Library/Caches/JetBrains/idx", 6_000);
        fs.dir("/proj", 0);
        fs.dir("/proj/app", 0);
        fs.dir("/proj/app/node_modules", 0);
        fs.file("/proj/app/node_modules/x.js", 5_000);

        let with = StatsOptions {
            projects: vec!["/proj".into()],
            exclude_categories: vec!["jetbrains-cache".into(), "project-node-modules".into()],
            ..opts()
        };
        let r = run(&fs, &with);
        assert_eq!(total(&r, "user-caches"), Some(1_000));
        assert_eq!(total(&r, "jetbrains-cache"), None);
        assert_eq!(total(&r, projects::NODE_MODULES.id), None);
    }
}
