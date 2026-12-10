//! The agent skill ships inside the binary, so `brew`/`curl` installs can set it up
//! without the repository.

use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};

pub const SKILL_MD: &str = include_str!("../../../skills/cmac/SKILL.md");
const JSON_MD: &str = include_str!("../../../skills/cmac/references/json.md");

const FILES: &[(&str, &str)] = &[("SKILL.md", SKILL_MD), ("references/json.md", JSON_MD)];

#[derive(Debug, PartialEq, Eq)]
pub enum Written {
    Created(PathBuf),
    Updated(PathBuf),
    Unchanged(PathBuf),
}

/// Writes the skill into `<skills_dir>/cmac/`. A different existing file is only
/// replaced with `force`, so local edits are never lost silently.
pub fn install(skills_dir: &Path, force: bool) -> Result<Vec<Written>> {
    let root = skills_dir.join("cmac");
    let mut plan = Vec::new();
    for (rel, content) in FILES {
        let path = root.join(rel);
        match fs::read_to_string(&path) {
            Ok(existing) if existing == *content => plan.push((path, content, false, true)),
            Ok(_) if !force => bail!("{} exists and differs; re-run with --force to replace it", path.display()),
            Ok(_) => plan.push((path, content, true, false)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => plan.push((path, content, false, false)),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }
    let mut out = Vec::new();
    for (path, content, existed, same) in plan {
        if same {
            out.push(Written::Unchanged(path));
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
        }
        fs::write(&path, content).with_context(|| format!("cannot write {}", path.display()))?;
        out.push(if existed { Written::Updated(path) } else { Written::Created(path) });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_idempotently_and_protects_local_edits() {
        let dir = tempfile::tempdir().unwrap();
        let first = install(dir.path(), false).unwrap();
        assert!(first.iter().all(|w| matches!(w, Written::Created(_))));
        assert_eq!(fs::read_to_string(dir.path().join("cmac/SKILL.md")).unwrap(), SKILL_MD);
        assert!(dir.path().join("cmac/references/json.md").exists());

        let again = install(dir.path(), false).unwrap();
        assert!(again.iter().all(|w| matches!(w, Written::Unchanged(_))));

        fs::write(dir.path().join("cmac/SKILL.md"), "my edits").unwrap();
        assert!(install(dir.path(), false).is_err());
        assert_eq!(fs::read_to_string(dir.path().join("cmac/SKILL.md")).unwrap(), "my edits");
        let forced = install(dir.path(), true).unwrap();
        assert!(forced.contains(&Written::Updated(dir.path().join("cmac/SKILL.md"))));
    }

    #[test]
    fn skill_has_frontmatter() {
        assert!(SKILL_MD.starts_with("---\nname: cmac\ndescription: "));
    }
}
