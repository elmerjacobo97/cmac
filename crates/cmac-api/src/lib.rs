//! Versioned data contract shared by the CLI, MCP, GUI and the agent skill.
//! Domain types carry no serde; they are converted to stable DTOs here.

use cmac_core::domain::{Agent, AgentScope, AgentStatus, App, AppsReport, DupeGroup, CleanPlan, CleanReport, Disposal, Node, NodeKind, Outcome, Risk, ScanReport, StatsReport, UninstallPlan, History};
use std::time::{SystemTime, UNIX_EPOCH};
use serde::Serialize;

/// Bump when the JSON shape changes in an incompatible way.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct ScanOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub root: NodeDto,
    pub total_bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub largest_files: Vec<FileDto>,
    pub issues: Vec<IssueDto>,
}

#[derive(Debug, Serialize)]
pub struct NodeDto {
    pub path: String,
    pub kind: &'static str,
    pub bytes: u64,
    pub children: Vec<NodeDto>,
}

#[derive(Debug, Serialize)]
pub struct FileDto {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct IssueDto {
    pub path: String,
    pub message: String,
    pub permission_denied: bool,
}

fn kind_str(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Dir => "dir",
        NodeKind::File => "file",
        NodeKind::Symlink => "symlink",
        NodeKind::Other => "other",
    }
}

impl From<&Node> for NodeDto {
    fn from(n: &Node) -> Self {
        Self {
            path: n.path.to_string_lossy().into_owned(),
            kind: kind_str(n.kind),
            bytes: n.size,
            children: n.children.iter().map(NodeDto::from).collect(),
        }
    }
}

impl From<&ScanReport> for ScanOutput {
    fn from(r: &ScanReport) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "scan",
            root: (&r.root).into(),
            total_bytes: r.total_size,
            files: r.files,
            dirs: r.dirs,
            largest_files: r
                .largest_files
                .iter()
                .map(|f| FileDto { path: f.path.to_string_lossy().into_owned(), bytes: f.size })
                .collect(),
            issues: r
                .issues
                .iter()
                .map(|i| IssueDto {
                    path: i.path.to_string_lossy().into_owned(),
                    message: i.message.clone(),
                    permission_denied: i.permission_denied,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct StatsOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub categories: Vec<CategoryDto>,
    pub safe_bytes: u64,
    pub review_bytes: u64,
    pub issues: Vec<IssueDto>,
}

#[derive(Debug, Serialize)]
pub struct CategoryDto {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// "safe" | "review" | "dangerous"
    pub risk: &'static str,
    pub hint: &'static str,
    pub bytes: u64,
    pub files: u64,
    /// Bytes in files older than `old_after_days` (only for categories with an age rule).
    pub old_bytes: Option<u64>,
    pub old_after_days: Option<u64>,
    pub paths: Vec<FileDto>,
}

impl From<&StatsReport> for StatsOutput {
    fn from(r: &StatsReport) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "stats",
            categories: r
                .categories
                .iter()
                .map(|c| CategoryDto {
                    id: c.category.id,
                    name: c.category.name,
                    description: c.category.description,
                    risk: c.category.risk.as_str(),
                    hint: c.category.hint,
                    bytes: c.total,
                    files: c.files,
                    old_bytes: c.old_bytes,
                    old_after_days: c.old_after_days,
                    paths: c
                        .paths
                        .iter()
                        .map(|p| FileDto { path: p.path.to_string_lossy().into_owned(), bytes: p.size })
                        .collect(),
                })
                .collect(),
            safe_bytes: r.total_for(Risk::Safe),
            review_bytes: r.total_for(Risk::Review),
            issues: issues_dto(&r.issues),
        }
    }
}

fn issues_dto(issues: &[cmac_core::domain::ScanIssue]) -> Vec<IssueDto> {
    issues
        .iter()
        .map(|i| IssueDto {
            path: i.path.to_string_lossy().into_owned(),
            message: i.message.clone(),
            permission_denied: i.permission_denied,
        })
        .collect()
}

#[derive(Debug, Serialize)]
pub struct CleanOutput {
    pub schema_version: u32,
    pub command: &'static str,
    /// "dry-run" | "trash" | "permanent"
    pub mode: &'static str,
    pub items: Vec<CleanItemDto>,
    pub skipped: Vec<SkippedDto>,
    pub total_bytes: u64,
    /// Only present after `--apply`.
    pub results: Vec<CleanResultDto>,
    /// Bytes actually moved/removed (0 for a dry run).
    pub done_bytes: u64,
    /// The app being uninstalled (`uninstall` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<AppDto>,
    /// The app was running when planned; apply refuses until it quits (`uninstall` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running: Option<bool>,
    /// Duplicate groups (`dupes` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<DupeGroupDto>>,
    /// Every launch job found (`agents` only); `items` holds the removable broken ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<AgentDto>>,
    /// Free space of the volumes touched (after `--apply` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volumes: Option<Vec<VolumeDto>>,
}

#[derive(Debug, Serialize)]
pub struct VolumeDto {
    pub mount: String,
    pub free_bytes_before: u64,
    pub free_bytes_after: u64,
}

#[derive(Debug, Serialize)]
pub struct CleanItemDto {
    pub id: String,
    pub category: &'static str,
    pub risk: &'static str,
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct SkippedDto {
    pub what: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct CleanResultDto {
    pub id: String,
    pub path: String,
    pub bytes: u64,
    /// "done" | "skipped" | "failed"
    pub status: &'static str,
    pub message: Option<String>,
}

impl CleanOutput {
    pub fn dry_run(plan: &CleanPlan) -> Self {
        Self::build(plan, "dry-run", &[], 0)
    }

    pub fn applied(plan: &CleanPlan, report: &CleanReport) -> Self {
        let mode = match report.disposal {
            Disposal::Trash => "trash",
            Disposal::Permanent => "permanent",
        };
        let results: Vec<CleanResultDto> = report
            .outcomes
            .iter()
            .map(|o| {
                let (status, message) = match &o.outcome {
                    Outcome::Done => ("done", None),
                    Outcome::Skipped(m) => ("skipped", Some(m.clone())),
                    Outcome::Failed(m) => ("failed", Some(m.clone())),
                };
                CleanResultDto {
                    id: o.item.id.clone(),
                    path: o.item.path.to_string_lossy().into_owned(),
                    bytes: o.item.size,
                    status,
                    message,
                }
            })
            .collect();
        Self::build(plan, mode, &results, report.done_bytes())
    }

    fn build(plan: &CleanPlan, mode: &'static str, results: &[CleanResultDto], done: u64) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "clean",
            mode,
            items: plan
                .items
                .iter()
                .map(|i| CleanItemDto {
                    id: i.id.clone(),
                    category: i.category.id,
                    risk: i.category.risk.as_str(),
                    path: i.path.to_string_lossy().into_owned(),
                    bytes: i.size,
                })
                .collect(),
            skipped: plan.skipped.iter().map(|s| SkippedDto { what: s.what.clone(), reason: s.reason.clone() }).collect(),
            total_bytes: plan.total(),
            results: results
                .iter()
                .map(|r| CleanResultDto {
                    id: r.id.clone(),
                    path: r.path.clone(),
                    bytes: r.bytes,
                    status: r.status,
                    message: r.message.clone(),
                })
                .collect(),
            done_bytes: done,
            app: None,
            running: None,
            groups: None,
            agents: None,
            volumes: None,
        }
    }

    /// Same shape for another command (`uninstall`, `orphans`).
    pub fn command(mut self, command: &'static str) -> Self {
        self.command = command;
        self
    }

    pub fn dupes(mut self, groups: &[DupeGroup]) -> Self {
        self.command = "dupes";
        self.groups = Some(groups.iter().map(DupeGroupDto::from).collect());
        self
    }

    pub fn agents(mut self, agents: &[Agent]) -> Self {
        self.command = "agents";
        self.agents = Some(agents.iter().map(AgentDto::from).collect());
        self
    }

    /// Marks the output as an uninstall of `up.app`.
    pub fn uninstall(mut self, up: &UninstallPlan) -> Self {
        self.command = "uninstall";
        self.app = Some(AppDto::from(&up.app));
        self.running = Some(up.running);
        self
    }
}

#[derive(Debug, Serialize)]
pub struct AppDto {
    pub name: String,
    pub bundle_id: String,
    pub version: Option<String>,
    pub path: String,
    /// Size of the .app bundle.
    pub bytes: u64,
    /// Size of its files in ~/Library.
    pub leftover_bytes: u64,
    /// Last opened (Spotlight), seconds since the Unix epoch; null when unknown.
    pub last_used_unix: Option<u64>,
    /// Best estimate of last use: the later of `last_used_unix` and the newest change to its data.
    pub last_active_unix: Option<u64>,
}

fn unix(t: SystemTime) -> Option<u64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

impl From<&App> for AppDto {
    fn from(a: &App) -> Self {
        Self {
            name: a.name.clone(),
            bundle_id: a.bundle_id.clone(),
            version: a.version.clone(),
            path: a.path.to_string_lossy().into_owned(),
            bytes: a.size,
            leftover_bytes: a.leftover_size,
            last_used_unix: a.last_used.and_then(unix),
            last_active_unix: a.last_active.and_then(unix),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AppsOutput {
    pub schema_version: u32,
    pub command: &'static str,
    /// Biggest total footprint first.
    pub apps: Vec<AppDto>,
    /// Apps + leftovers of the listed apps.
    pub total_bytes: u64,
    pub issues: Vec<IssueDto>,
}

impl AppsOutput {
    pub fn new(r: &AppsReport, apps: &[&App]) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "apps",
            apps: apps.iter().map(|a| AppDto::from(*a)).collect(),
            total_bytes: apps.iter().map(|a| a.size + a.leftover_size).sum(),
            issues: issues_dto(&r.issues),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DupeGroupDto {
    /// Size of one copy.
    pub bytes: u64,
    /// Space taken by the removable copies (upper bound: APFS clones share blocks).
    pub wasted_bytes: u64,
    pub keep: String,
    pub copies: Vec<String>,
}

impl From<&DupeGroup> for DupeGroupDto {
    fn from(g: &DupeGroup) -> Self {
        Self {
            bytes: g.size,
            wasted_bytes: g.wasted(),
            keep: g.keep.to_string_lossy().into_owned(),
            copies: g.copies.iter().map(|c| c.to_string_lossy().into_owned()).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AgentDto {
    pub path: String,
    pub label: Option<String>,
    pub program: Option<String>,
    /// "user" | "system"
    pub scope: &'static str,
    pub loaded: bool,
    pub run_at_load: bool,
    pub keep_alive: bool,
    /// "ok" | "broken" | "unknown"
    pub status: &'static str,
    pub reason: Option<String>,
    pub owner: Option<String>,
}

impl From<&Agent> for AgentDto {
    fn from(a: &Agent) -> Self {
        let (status, reason) = match &a.status {
            AgentStatus::Ok => ("ok", None),
            AgentStatus::Broken(r) => ("broken", Some(r.clone())),
            AgentStatus::Unknown(r) => ("unknown", Some(r.clone())),
        };
        Self {
            path: a.path.to_string_lossy().into_owned(),
            label: a.label.clone(),
            program: a.program.as_ref().map(|p| p.to_string_lossy().into_owned()),
            scope: match a.scope {
                AgentScope::User => "user",
                AgentScope::System => "system",
            },
            loaded: a.loaded,
            run_at_load: a.run_at_load,
            keep_alive: a.keep_alive,
            status,
            reason,
            owner: a.owner.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct HistoryOutput {
    pub schema_version: u32,
    pub command: &'static str,
    /// Newest first.
    pub runs: Vec<HistoryRunDto>,
    /// Records in the log that could not be read.
    pub unreadable: usize,
}

#[derive(Debug, Serialize)]
pub struct HistoryRunDto {
    pub at_unix: u64,
    pub command: String,
    pub mode: &'static str,
    pub done_bytes: u64,
    pub items: Vec<HistoryItemDto>,
}

#[derive(Debug, Serialize)]
pub struct HistoryItemDto {
    pub path: String,
    pub category: String,
    pub bytes: u64,
    pub status: &'static str,
    pub message: Option<String>,
}

impl From<&History> for HistoryOutput {
    fn from(h: &History) -> Self {
        let runs = h
            .runs
            .iter()
            .map(|r| HistoryRunDto {
                at_unix: unix(r.at).unwrap_or(0),
                command: r.command.clone(),
                mode: match r.disposal {
                    Disposal::Trash => "trash",
                    Disposal::Permanent => "permanent",
                },
                done_bytes: r.removed_bytes().0,
                items: r
                    .entries
                    .iter()
                    .map(|e| HistoryItemDto {
                        path: e.path.display().to_string(),
                        category: e.category.clone(),
                        bytes: e.size,
                        status: if e.error.is_none() { "done" } else { "failed" },
                        message: e.error.clone(),
                    })
                    .collect(),
            })
            .collect();
        HistoryOutput { schema_version: SCHEMA_VERSION, command: "history", runs, unreadable: h.unreadable }
    }
}
