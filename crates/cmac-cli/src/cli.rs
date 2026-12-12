use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};
use cmac_core::domain::Size;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "cmac", version, about = "Analyze and clean up disk space on your Mac from the terminal")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Open the interactive terminal dashboard (default when run with no subcommand in a terminal)
    Ui(UiArgs),
    /// Show what takes up the most space (read-only)
    Scan(ScanArgs),
    /// Summarize reclaimable space by known category, with a risk level (read-only)
    Stats(StatsArgs),
    /// Disk, memory, CPU and what can be freed, at a glance (read-only)
    Status(StatusArgs),
    /// Plan what to clean and, with --apply, move it to the Trash
    Clean(CleanArgs),
    /// Let Docker, language package managers, Homebrew and macOS clean up after themselves (dry run unless --apply)
    Prune(PruneArgs),
    /// List installed apps with their size and the data they keep in ~/Library (read-only)
    Apps(AppsArgs),
    /// List command-line tools and remove one (dry run unless --apply)
    Tools(ToolsArgs),
    /// Remove an app together with its files in ~/Library (dry run unless --apply)
    Uninstall(UninstallArgs),
    /// Show or prune what cmac has removed
    History(HistoryArgs),
    /// Put back what cmac moved to the Trash (dry run unless --apply)
    Undo(UndoArgs),
    /// Find leftover installers (.dmg, .pkg, .iso, .xip) in Downloads and Desktop (--apply needs --ids)
    Installer(InstallerArgs),
    /// Find identical files in folders you choose; one copy is always kept (dry run unless --apply)
    Dupes(DupesArgs),
    /// List the biggest (optionally oldest) files in folders you choose (--apply needs --ids)
    Large(LargeArgs),
    /// List background launch agents/daemons and remove broken ones (dry run unless --apply)
    Agents(AgentsArgs),
    /// Manage the never-remove list (~/.config/cmac/ignore)
    Ignore {
        #[command(subcommand)]
        action: IgnoreAction,
    },
    /// Diagnose macOS permissions (Full Disk Access), config files and tools (read-only)
    Doctor(DoctorArgs),
    /// Print a shell completion script (zsh, bash, fish, ...)
    Completion {
        shell: clap_complete::Shell,
    },
    /// Install or print the AI agent skill that teaches an agent to use cmac safely
    Skill {
        #[command(subcommand)]
        action: SkillAction,
    },
}

#[derive(Subcommand)]
pub enum IgnoreAction {
    /// List protected paths in ~/.config/cmac/ignore
    List {
        /// JSON output (for scripts, agents and MCP)
        #[arg(long)]
        json: bool,
    },
    /// Add a path to ~/.config/cmac/ignore
    Add {
        /// Path to protect (absolute, relative to cwd, or ~/...)
        path: PathBuf,
        /// JSON output (for scripts, agents and MCP)
        #[arg(long)]
        json: bool,
    },
    /// Remove matching entries from ~/.config/cmac/ignore
    Remove {
        /// Path to unprotect
        path: PathBuf,
        /// JSON output (for scripts, agents and MCP)
        #[arg(long)]
        json: bool,
    },
    /// Check whether a path is protected by ~/.config/cmac/ignore
    Check {
        /// Path to test
        path: PathBuf,
        /// JSON output (for scripts, agents and MCP)
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum SkillAction {
    /// Write the skill to <DIR>/cmac (default: ~/.claude/skills/cmac)
    Install {
        /// Skills folder of your agent (e.g. ~/.claude/skills, ~/.codex/skills)
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Replace existing files that differ (local edits are lost)
        #[arg(long)]
        force: bool,
    },
    /// Print SKILL.md to stdout
    Print,
}

#[derive(Args)]
pub struct PruneArgs {
    #[command(flatten)]
    pub run: ApplyArgs,
}

#[derive(Args)]
pub struct DoctorArgs {
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct StatusArgs {
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct HistoryArgs {
    #[command(subcommand)]
    pub action: Option<HistoryAction>,
    /// Number of runs to show, newest first
    #[arg(short = 'n', long, default_value_t = 10)]
    pub limit: usize,
    /// Only show runs from this command (e.g. clean, dupes, uninstall). Repeatable
    #[arg(long = "command", value_name = "CMD")]
    pub commands: Vec<String>,
    /// Only show runs since this time (e.g. 7d, 24h, 2w, or YYYY-MM-DD)
    #[arg(long, value_name = "WHEN")]
    pub since: Option<String>,
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
    /// List every item of each run instead of the first 5
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Subcommand)]
pub enum HistoryAction {
    /// Remove old runs or unreadable lines from the history log (dry run unless --apply)
    Prune(HistoryPruneArgs),
}

#[derive(Args)]
pub struct HistoryPruneArgs {
    /// Drop runs older than this many days
    #[arg(long, value_name = "DAYS")]
    pub older_than_days: Option<u64>,
    /// Keep at most this many recent runs
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub keep: Option<u32>,
    /// Actually rewrite history.jsonl. Without it, nothing is touched (dry run)
    #[arg(long)]
    pub apply: bool,
    /// Do not ask for confirmation (required when not running in a terminal or with --json)
    #[arg(short, long)]
    pub yes: bool,
    /// JSON output (for scripts, agents and MCP)
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct UndoArgs {
    /// How many of the latest cleanups to put back
    #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    pub runs: u32,
    /// Only these items, by id from a previous dry run, whichever cleanup they came from
    #[arg(long, value_name = "ID", value_delimiter = ',', conflicts_with = "runs")]
    pub ids: Vec<String>,
    /// Actually put the items back. Without it, nothing is touched (dry run)
    #[arg(long)]
    pub apply: bool,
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

#[derive(Args)]
pub struct ScanArgs {
    /// Folder to analyze
    #[arg(default_value = ".")]
    pub path: PathBuf,
    /// Explore the folders on screen and mark what to move to the Trash
    #[arg(short, long, conflicts_with_all = ["json", "depth", "top"])]
    pub interactive: bool,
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
    /// Only items not modified for this many days (applies to every category and project folder; Downloads defaults to 30)
    #[arg(long, value_name = "DAYS")]
    pub older_than_days: Option<u64>,
    #[command(flatten)]
    pub run: ApplyArgs,
}

/// Flags shared by every command that can remove things.
#[derive(Args)]
#[command(group(ArgGroup::new("removing").args(["apply", "interactive"]).multiple(true)))]
pub struct ApplyArgs {
    /// Only these items, by id from a previous dry run (comma separated or repeated)
    #[arg(long, value_name = "ID", value_delimiter = ',')]
    pub ids: Vec<String>,
    /// Actually remove the items. Without it, nothing is touched (dry run)
    #[arg(long)]
    pub apply: bool,
    /// Pick what to remove on screen, then confirm
    #[arg(short, long, conflicts_with_all = ["ids", "json", "yes"])]
    pub interactive: bool,
    /// Delete for good instead of moving to the Trash (cannot be undone)
    #[arg(long, requires = "removing")]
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

#[derive(Clone, Copy, ValueEnum)]
pub enum ToolSort {
    /// Biggest (program plus data) first
    Size,
    Name,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ToolVia {
    Brew,
    Npm,
    Uv,
    Pipx,
    Cargo,
    /// The tool's own installer
    Own,
}

#[derive(Args)]
pub struct ToolsArgs {
    /// Tool to remove. Without it (and without -i), list them all
    pub name: Option<String>,
    /// Which install, when a name is there more than once
    #[arg(long, value_enum, requires = "name")]
    pub via: Option<ToolVia>,
    /// List order
    #[arg(long, value_enum, default_value_t = ToolSort::Size)]
    pub sort: ToolSort,
    /// Also show what was installed only because something else needed it
    #[arg(long)]
    pub all: bool,
    #[command(flatten)]
    pub run: ApplyArgs,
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
    /// App name, bundle id, or path to the .app. With -i it can be left out to pick from a list
    #[arg(required_unless_present_any = ["orphans", "interactive"], conflicts_with = "orphans")]
    pub app: Option<String>,
    /// Instead of an app: data left by apps that are no longer installed (--apply needs --ids)
    #[arg(long)]
    pub orphans: bool,
    #[command(flatten)]
    pub run: ApplyArgs,
}

#[derive(Args)]
pub struct DupesArgs {
    /// Folders to search (hidden folders, node_modules, ~/Library and app/photo libraries are skipped)
    #[arg(required = true, value_name = "DIR")]
    pub dirs: Vec<PathBuf>,
    /// Ignore files smaller than this
    #[arg(long, value_name = "SIZE", default_value = "1MB")]
    pub min_size: Size,
    /// Which duplicate to keep (default: outside Downloads/Trash, then oldest)
    #[arg(long, value_enum)]
    pub keep: Option<DupeKeep>,
    /// Prefer a duplicate inside this searched folder
    #[arg(long, value_name = "DIR")]
    pub prefer: Option<PathBuf>,
    /// Replace duplicate files with APFS clones while keeping both paths (use with --apply)
    #[arg(long, conflicts_with = "permanent")]
    pub clone: bool,
    #[command(flatten)]
    pub run: ApplyArgs,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum DupeKeep {
    Oldest,
    Newest,
    Shortest,
}

#[derive(Args)]
pub struct InstallerArgs {
    /// Folders to search [default: ~/Downloads ~/Desktop]
    #[arg(value_name = "DIR")]
    pub dirs: Vec<PathBuf>,
    #[command(flatten)]
    pub run: ApplyArgs,
}

#[derive(Args)]
pub struct LargeArgs {
    /// Folders to search (same skip rules as `dupes`)
    #[arg(required = true, value_name = "DIR")]
    pub dirs: Vec<PathBuf>,
    /// Only files at least this big
    #[arg(long, value_name = "SIZE", default_value = "500MB")]
    pub min_size: Size,
    /// Only files not modified for this many days
    #[arg(long, value_name = "DAYS")]
    pub older_than_days: Option<u64>,
    /// Show at most this many files
    #[arg(long, default_value_t = 50)]
    pub top: usize,
    #[command(flatten)]
    pub run: ApplyArgs,
}

#[derive(Args, Default)]
pub struct UiArgs {
    /// Folder to search for project artifacts (node_modules, target/, ...). Repeatable.
    #[arg(long = "projects", value_name = "DIR")]
    pub projects: Vec<PathBuf>,
}

#[derive(Args)]
pub struct AgentsArgs {
    #[command(flatten)]
    pub run: ApplyArgs,
}

impl Command {
    /// The removal flags, for the commands that have them.
    pub fn apply_args(&self) -> Option<&ApplyArgs> {
        match self {
            Command::Clean(a) => Some(&a.run),
            Command::Uninstall(a) => Some(&a.run),
            Command::Installer(a) => Some(&a.run),
            Command::Dupes(a) => Some(&a.run),
            Command::Large(a) => Some(&a.run),
            Command::Agents(a) => Some(&a.run),
            Command::Tools(a) => Some(&a.run),
            Command::Prune(a) => Some(&a.run),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parses(args: &str) -> bool {
        Cli::try_parse_from(args.split(' ')).is_ok()
    }

    #[test]
    fn definitions_are_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn interactive_picks_instead_of_ids_json_or_yes() {
        assert!(parses("cmac uninstall -i"));
        assert!(parses("cmac uninstall slack -i --permanent"));
        assert!(!parses("cmac uninstall -i --json"));
        assert!(!parses("cmac uninstall -i --yes"));
        assert!(!parses("cmac uninstall slack -i --ids c-1"));
        assert!(!parses("cmac uninstall"));
        assert!(!parses("cmac uninstall slack --permanent"));
    }

    #[test]
    fn tools_lists_or_removes_one() {
        assert!(parses("cmac tools"));
        assert!(parses("cmac tools qwen-code --via brew --apply"));
        assert!(parses("cmac tools -i"));
        assert!(!parses("cmac tools --via brew"));
        assert!(!parses("cmac tools -i --yes"));
    }

    #[test]
    fn completion_takes_a_known_shell() {
        assert!(parses("cmac completion zsh"));
        assert!(!parses("cmac completion tcsh"));
        assert!(!parses("cmac completion"));
    }

    #[test]
    fn dupes_flags_parse_and_clone_conflicts_with_permanent() {
        assert!(parses("cmac dupes . --keep oldest"));
        assert!(parses("cmac dupes . --keep newest"));
        assert!(parses("cmac dupes . --keep shortest"));
        assert!(parses("cmac dupes . --prefer ./sub"));
        assert!(parses("cmac dupes . --clone"));
        assert!(parses("cmac dupes . --clone --apply"));
        assert!(parses("cmac dupes . --clone -i"));
        assert!(!parses("cmac dupes . --clone --permanent --apply"));
    }

    #[test]
    fn ignore_subcommands_parse() {
        assert!(parses("cmac ignore list"));
        assert!(parses("cmac ignore list --json"));
        assert!(parses("cmac ignore add ~/Downloads/keep"));
        assert!(parses("cmac ignore remove ~/Downloads/keep --json"));
        assert!(parses("cmac ignore check /tmp/foo"));
        assert!(!parses("cmac ignore add"));
        assert!(parses("cmac doctor"));
        assert!(parses("cmac doctor --json"));
        assert!(Cli::try_parse_from(["cmac"]).unwrap().command.is_none());
        assert!(parses("cmac ui"));
        assert!(parses("cmac ui --projects ."));
    }

    #[test]
    fn history_filters_and_prune_subcommand_parse() {
        assert!(parses("cmac history"));
        assert!(parses("cmac history --command clean --command dupes --since 7d -n 5 --json"));
        assert!(parses("cmac history --since 2026-01-01 -v"));
        assert!(parses("cmac history prune"));
        assert!(parses("cmac history prune --older-than-days 90 --keep 50"));
        assert!(parses("cmac history prune --older-than-days 30 --apply --yes --json"));
        assert!(!parses("cmac history prune --keep 0"));
    }
}
