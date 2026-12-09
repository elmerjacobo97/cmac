//! Versioned data contract shared by the CLI, MCP, GUI and the agent skill.
//! Domain types carry no serde; they are converted to stable DTOs here.

use cmac_core::domain::{CleanPlan, CleanReport, Disposal, Node, NodeKind, Outcome, Risk, ScanReport, StatsReport};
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
        }
    }
}
