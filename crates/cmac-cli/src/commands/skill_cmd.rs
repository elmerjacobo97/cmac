//! `cmac skill`.

use anyhow::Result;

use crate::cli::SkillAction;
use crate::skill;

use super::*;

pub fn run_skill(action: SkillAction) -> Result<()> {
    match action {
        SkillAction::Print => print!("{}", skill::SKILL_MD),
        SkillAction::Install { dir, force } => {
            let dir = match dir {
                Some(d) => d,
                None => home()?.join(".claude/skills"),
            };
            for w in skill::install(&dir, force)? {
                match w {
                    skill::Written::Created(p) => println!(" created   {}", p.display()),
                    skill::Written::Updated(p) => println!(" updated   {}", p.display()),
                    skill::Written::Unchanged(p) => println!(" unchanged {}", p.display()),
                }
            }
            println!(" Skill installed. Ask your agent something like \"free up space on my Mac\".");
        }
    }
    Ok(())
}
