//! `cmac agents`.

use cmac_core::domain::{Agent, AgentScope, AgentStatus};
use comfy_table::{Attribute, Cell, CellAlignment, Color};

use super::*;

pub fn agents(agents: &[Agent]) {
    println!();
    if agents.is_empty() {
        println!(" No launch agents or daemons found.");
        return;
    }
    let mut t = table();
    t.set_header(vec![
        header("STATUS", CellAlignment::Left),
        header("LOADED", CellAlignment::Left),
        header("SCOPE", CellAlignment::Left),
        header("JOB", CellAlignment::Left),
        header("OWNER", CellAlignment::Left),
        header("PROGRAM", CellAlignment::Left),
    ]);
    for a in agents {
        let (status, color, detail) = match &a.status {
            AgentStatus::Ok => ("● ok", Color::Green, None),
            AgentStatus::Broken(r) => ("● broken", Color::Red, Some(r)),
            AgentStatus::Unknown(r) => ("● unknown", Color::Grey, Some(r)),
        };
        let name = a.label.clone().unwrap_or_else(|| {
            a.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        });
        let mut program = a.program.as_deref().map(display_name).unwrap_or_default();
        if let Some(d) = detail {
            if !program.is_empty() {
                program.push('\n');
            }
            program.push_str(d);
        }
        let mut flags = Vec::new();
        if a.run_at_load {
            flags.push("at login");
        }
        if a.keep_alive {
            flags.push("kept alive");
        }
        let job = if flags.is_empty() { name } else { format!("{name}\n{}", flags.join(", ")) };
        t.add_row(vec![
            Cell::new(status).fg(color),
            Cell::new(if a.loaded { "yes" } else { "" }),
            Cell::new(match a.scope {
                AgentScope::User => "user",
                AgentScope::System => "system",
            })
            .add_attribute(Attribute::Dim),
            Cell::new(job).add_attribute(Attribute::Bold),
            Cell::new(a.owner.as_deref().unwrap_or("")),
            Cell::new(program).add_attribute(Attribute::Dim),
        ]);
    }
    println!("{t}");
    println!(" user = ~/Library/LaunchAgents (cmac removes broken ones)   system = /Library (needs admin; never touched)");
    println!(" LOADED is only known for your user's jobs.");
}
