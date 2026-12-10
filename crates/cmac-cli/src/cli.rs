use clap::{Args, Parser, Subcommand, ValueEnum};
use cmac_core::domain::Size;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "cmac", version, about = "Analyze and clean up disk space on your Mac from the terminal")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Show what takes up the most space (read-only)
    Scan(ScanArgs),
    /// Summarize reclaimable space by known category, with a risk level (read-only)
    Stats(StatsArgs),
    /// Plan what to clean and, with --apply, move it to the Trash
    Clean(CleanArgs),
    /// List installed apps with their size and the data they keep in ~/Library (read-only)
    Apps(AppsArgs),
    /// Remove an app together with its files in ~/Library (dry run unless --apply)
    Uninstall(UninstallArgs),
}

#[derive(Args)]
pub struct ScanArgs {
    /// Folder to analyze
    #[arg(default_value = ".")]
    pub path: PathBuf,
    /// Levels of depth to show
    #[arg(short, long, default_value_t = 2)]
    pub depth: usize,
    /// Number of largest files to list
    #[arg(short, long, default_value_t = 10)]
    pub top: usize,
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
    /// Also show empty (0 B) entries
    #[arg(short, long)]
    pub all: bool,
    /// Do not cross into other volumes/mount points (like `du -x`)
    #[arg(short = 'x', long)]
    pub one_file_system: bool,
}

#[derive(Args)]
pub struct StatsArgs {
    /// Folder to search for project artifacts (node_modules, target/, ...). Repeatable.
    #[arg(long = "projects", value_name = "DIR")]
    pub projects: Vec<PathBuf>,
    /// Hide categories smaller than this (e.g. 100MB, 1.5GB)
    #[arg(long, value_name = "SIZE")]
    pub min_size: Option<Size>,
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
    /// Also list every path inside each category
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Args)]
pub struct CleanArgs {
    /// Category to clean (see `cmac stats` ids). Repeatable. Default: every `safe` category
    #[arg(short, long = "category", value_name = "ID")]
    pub categories: Vec<String>,
    /// Folder to search for project artifacts (node_modules, target/, ...). Repeatable
    #[arg(long = "projects", value_name = "DIR")]
    pub projects: Vec<PathBuf>,
    /// For age-based categories (Downloads): only items not modified for this many days
    #[arg(long, value_name = "DAYS")]
    pub older_than_days: Option<u64>,
    #[command(flatten)]
    pub run: ApplyArgs,
}

/// Flags shared by every command that can remove things.
#[derive(Args)]
pub struct ApplyArgs {
    /// Only these items, by id from a previous dry run (comma separated or repeated)
    #[arg(long, value_name = "ID", value_delimiter = ',')]
    pub ids: Vec<String>,
    /// Actually remove the items. Without it, nothing is touched (dry run)
    #[arg(long)]
    pub apply: bool,
    /// Delete for good instead of moving to the Trash (cannot be undone)
    #[arg(long, requires = "apply")]
    pub permanent: bool,
    /// Do not ask for confirmation (required when not running in a terminal)
    #[arg(short, long)]
    pub yes: bool,
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
    /// List every item instead of the top 15
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum AppSort {
    /// Biggest footprint (app + data) first
    Size,
    Name,
    /// Least recently active first
    LastUsed,
}

#[derive(Args)]
pub struct AppsArgs {
    #[arg(long, value_enum, default_value_t = AppSort::Size)]
    pub sort: AppSort,
    /// Only apps not active for at least this many days (Spotlight's last-opened date or the newest change to their data)
    #[arg(long, value_name = "DAYS")]
    pub unused_days: Option<u64>,
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct UninstallArgs {
    /// App name, bundle id, or path to the .app
    #[arg(required_unless_present = "orphans", conflicts_with = "orphans")]
    pub app: Option<String>,
    /// Instead of an app: data left by apps that are no longer installed (--apply needs --ids)
    #[arg(long)]
    pub orphans: bool,
    #[command(flatten)]
    pub run: ApplyArgs,
}
