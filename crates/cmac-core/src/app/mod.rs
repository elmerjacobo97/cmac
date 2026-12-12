//! Use cases. They return data; they never print.

mod agents;
mod apps;
mod clean;
mod config;
mod doctor;
mod dupes;
mod explore;
mod guard;
mod history;
mod ignore;
mod installer;
mod large;
mod live;
mod projects;
mod prune;
mod scan;
mod stats;
mod status;
mod tools;
mod undo;
mod walk;

pub use apps::{UninstallError, apply_orphans, apply_uninstall, list_apps, plan_orphans, plan_uninstall, uninstall_blocks};
pub use agents::{apply_agents, list_agents};
pub use dupes::{DupeKeep, DupeOptions, apply_dupe_clones, apply_dupes, plan_dupes, plan_dupes_with};
pub use explore::{Marked, apply_explore, plan_explore, removable};
pub use large::{LargeOptions, apply_large, plan_large};
pub use walk::FindError;
pub use live::in_use_by;
pub use scan::{ScanError, ScanOptions, scan};
pub use clean::{CleanError, Selection, apply_clean, plan_clean};
pub use config::{Config, ConfigError, all_category_ids};
pub use doctor::doctor;
pub(crate) use clean::item_id;
pub use stats::{StatsOptions, stats};
pub use status::status;
pub use prune::{PruneError, apply_prune, plan_prune, select_tasks};
pub use tools::{ToolError, apply_tool, find_tool, list_tools, plan_tool, select_items, tool_blocks};
pub use history::{
    HistoryFilter, HistoryPruneOptions, HistoryPrunePlan, apply_history_prune, history,
    history_filtered, parse_since, plan_history_prune, record_history, rotate_history,
};
pub use undo::{UndoError, UndoOptions, apply_undo, plan_undo};
pub use installer::{apply_installers, plan_installers};
pub use ignore::{
    Guarded, IGNORED_REASON, IgnoreEntry, IgnoreError, IgnoreList, IgnoreMatchKind,
    add_ignore_entry, format_ignore_line, parse_ignore_path, remove_ignore_entry,
};
