//! The shape shared by every command that removes things.

use cmac_core::domain::{Agent, CleanPlan, CleanReport, Disposal, DupeGroup, Outcome, UninstallPlan};
use serde::Serialize;

use super::*;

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
    /// Bytes moved/removed; an upper-bound estimate for completed APFS clones.
    pub done_bytes: u64,
    /// `tools` only: the commands package managers will run (or ran).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uninstall_commands: Vec<String>,
    /// `prune` only: what each item runs (or ran), in the order of `items`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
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
                    Outcome::Done(_) => ("done", None),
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

    pub(super) fn build(plan: &CleanPlan, mode: &'static str, results: &[CleanResultDto], done: u64) -> Self {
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
            uninstall_commands: Vec::new(),
            commands: Vec::new(),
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

    /// Marks the output as a removal of command-line tools.
    pub fn tools(mut self, commands: Vec<String>) -> Self {
        self.command = "tools";
        self.uninstall_commands = commands;
        self
    }

    /// Marks the output as a `prune`.
    pub fn prune(mut self, commands: Vec<String>) -> Self {
        self.command = "prune";
        self.commands = commands;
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
