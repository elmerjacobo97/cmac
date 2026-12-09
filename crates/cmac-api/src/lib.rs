//! Versioned data contract shared by the CLI, MCP, GUI and the agent skill.
//! Domain types carry no serde; they are converted to stable DTOs here.

use cmac_core::domain::{Node, NodeKind, ScanReport};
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
