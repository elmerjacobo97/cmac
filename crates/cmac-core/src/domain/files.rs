use super::clean::CleanPlan;
use super::scan::ScanIssue;
use std::path::PathBuf;

/// Identical files. `keep` stays; `copies` are the removable ones.
#[derive(Debug, Clone)]
pub struct DupeGroup {
    /// Size of one copy (bytes on disk).
    pub size: u64,
    pub keep: PathBuf,
    pub copies: Vec<PathBuf>,
}

impl DupeGroup {
    /// Space the extra copies take (an upper bound: APFS clones share blocks).
    pub fn wasted(&self) -> u64 {
        self.size * self.copies.len() as u64
    }
}

#[derive(Debug, Clone, Default)]
pub struct DupesPlan {
    /// Biggest waste first.
    pub groups: Vec<DupeGroup>,
    /// One item per removable copy.
    pub plan: CleanPlan,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentScope {
    /// `~/Library/LaunchAgents`: belongs to the user, cmac may remove broken ones.
    User,
    /// `/Library/Launch{Agents,Daemons}`: needs admin, report only.
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentStatus {
    Ok,
    /// Cannot run: the reason says why (missing program, empty plist, ...).
    Broken(String),
    /// Cannot tell (program on an unmounted volume, relative path, ...).
    Unknown(String),
}

/// A launchd job (background agent or daemon).
#[derive(Debug, Clone)]
pub struct Agent {
    pub path: PathBuf,
    pub label: Option<String>,
    pub program: Option<PathBuf>,
    pub scope: AgentScope,
    pub loaded: bool,
    pub run_at_load: bool,
    pub keep_alive: bool,
    pub status: AgentStatus,
    /// Installed app it belongs to, or "Homebrew".
    pub owner: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AgentsReport {
    pub agents: Vec<Agent>,
    /// Broken user agents (the only ones cmac may remove).
    pub plan: CleanPlan,
}
