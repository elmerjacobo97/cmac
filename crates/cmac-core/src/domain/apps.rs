use super::clean::CleanPlan;
use super::scan::ScanIssue;
use std::path::PathBuf;
use std::time::SystemTime;

/// An installed application and its footprint.
#[derive(Debug, Clone)]
pub struct App {
    pub path: PathBuf,
    /// Display name (`CFBundleDisplayName`/`CFBundleName`), else the file name without `.app`.
    pub name: String,
    pub bundle_id: String,
    pub version: Option<String>,
    /// Size of the `.app` bundle on disk.
    pub size: u64,
    /// Size of the files it keeps in `~/Library`.
    pub leftover_size: u64,
    /// Last opened, according to Spotlight (often unknown).
    pub last_used: Option<SystemTime>,
    /// Best estimate of when the app was last used: the later of `last_used` and the
    /// newest modification time of its data folders/files in `~/Library`.
    pub last_active: Option<SystemTime>,
}

#[derive(Debug, Clone, Default)]
pub struct AppsReport {
    /// Sorted by total footprint (app + leftovers), biggest first.
    pub apps: Vec<App>,
    pub issues: Vec<ScanIssue>,
}

/// What uninstalling one app would remove. The first item is the bundle itself
/// (unless excluded by `--ids`), followed by its leftovers.
#[derive(Debug, Clone)]
pub struct UninstallPlan {
    pub app: App,
    pub plan: CleanPlan,
    /// The app was running when the plan was made; apply refuses until it quits.
    pub running: bool,
}
