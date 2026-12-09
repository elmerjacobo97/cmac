use clap::{Args, Parser, Subcommand};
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
