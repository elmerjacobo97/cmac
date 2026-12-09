use clap::{Args, Parser, Subcommand};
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
}
