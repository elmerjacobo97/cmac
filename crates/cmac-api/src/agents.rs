//! Launch agents inside an `agents` result.

use cmac_core::domain::{Agent, AgentScope, AgentStatus};
use serde::Serialize;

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
