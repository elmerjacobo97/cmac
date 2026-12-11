//! `tools`.

use cmac_core::domain::{Tool, ToolsReport};
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct ToolsOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub tools: Vec<ToolDto>,
    /// Package managers that could not be asked.
    pub skipped: Vec<SkippedDto>,
}

#[derive(Debug, Serialize)]
pub struct ToolDto {
    pub name: String,
    /// "brew" | "npm" | "uv" | "pipx" | "cargo" | "own"
    pub via: &'static str,
    pub version: Option<String>,
    pub paths: Vec<String>,
    pub bytes: u64,
    pub data_paths: Vec<String>,
    pub data_bytes: u64,
    pub requested: bool,
    pub needed_by: Vec<String>,
    /// npm only: set for a copy outside the default folder.
    pub prefix: Option<String>,
    /// npm only: copies of this package installed.
    pub copies: usize,
    /// With several copies: whether its command runs this one. `null` when unknown.
    pub runs: Option<bool>,
}

impl ToolsOutput {
    /// `tools` is what the frontend chose to show, in its order.
    pub fn new(report: &ToolsReport, tools: &[&Tool]) -> Self {
        let text = |p: &[std::path::PathBuf]| p.iter().map(|p| p.display().to_string()).collect();
        ToolsOutput {
            schema_version: SCHEMA_VERSION,
            command: "tools",
            tools: tools
                .iter()
                .map(|t| ToolDto {
                    name: t.name.clone(),
                    via: t.via.as_str(),
                    version: t.version.clone(),
                    paths: text(&t.paths),
                    bytes: t.size,
                    data_paths: text(&t.data),
                    data_bytes: t.data_size,
                    requested: t.requested,
                    needed_by: t.needed_by.clone(),
                    prefix: t.prefix.as_ref().map(|p| p.display().to_string()),
                    copies: t.copies,
                    runs: t.runs,
                })
                .collect(),
            skipped: report
                .skipped
                .iter()
                .map(|s| SkippedDto { what: s.what.clone(), reason: s.reason.clone() })
                .collect(),
        }
    }
}
