//! `cmac ignore list | add | remove | check`.

use anyhow::{Context, Result};
use cmac_api::{IgnoreCheckOutput, IgnoreListOutput, IgnoreMutationOutput};
use cmac_core::app::{
    IgnoreMatchKind, add_ignore_entry, format_ignore_line, parse_ignore_path, remove_ignore_entry,
};
use cmac_infra_macos::{ignore_path, read_ignore_file, write_ignore_file};
use std::path::{Path, PathBuf};

use crate::cli::IgnoreAction;

use super::*;

pub fn run_ignore(action: IgnoreAction) -> Result<()> {
    let home = home()?;
    let file = ignore_path(&home);
    match action {
        IgnoreAction::List { json } => {
            let list = ignore_list(&home)?;
            let entries = list.entries();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&IgnoreListOutput::new(&file, &entries))?
                );
            } else if entries.is_empty() {
                println!(" Ignore list is empty ({}).", file.display());
            } else {
                println!(" Ignore list ({}):", file.display());
                for e in &entries {
                    println!("  {}: {}  ({})", e.line, e.raw, e.path.display());
                }
            }
        }
        IgnoreAction::Add { path, json } => {
            let resolved = resolve_user_path(&path, &home)?;
            let (changed, entry) = add_path_with_entry(&home, &resolved)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&IgnoreMutationOutput::add(
                        &file,
                        &resolved,
                        entry,
                        changed
                    ))?
                );
            } else if changed {
                println!(" Added {} to {}", entry, file.display());
            } else {
                println!(" Already in {}: {}", file.display(), entry);
            }
        }
        IgnoreAction::Remove { path, json } => {
            let resolved = resolve_user_path(&path, &home)?;
            let existing = read_raw_ignore(&home, &file)?;
            let entry = format_ignore_line(&resolved, &home);
            let (updated, removed) = remove_ignore_entry(&existing, &resolved, &home)
                .with_context(|| format!("cannot use the ignore list {}", file.display()))?;
            if removed > 0 {
                write_ignore_file(&home, &updated)
                    .with_context(|| format!("cannot write {}", file.display()))?;
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&IgnoreMutationOutput::remove(
                        &file,
                        &resolved,
                        entry,
                        removed
                    ))?
                );
            } else if removed > 0 {
                println!(" Removed {removed} matching entry(s) ({entry}) from {}", file.display());
            } else {
                println!(" No matching entry for {entry} in {}", file.display());
            }
        }
        IgnoreAction::Check { path, json } => {
            let resolved = resolve_user_path(&path, &home)?;
            let list = ignore_list(&home)?;
            let matched = list.matching_entry(&resolved);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&IgnoreCheckOutput::new(
                        &file,
                        &resolved,
                        matched
                    ))?
                );
            } else if let Some((entry, kind)) = matched {
                let relation = match kind {
                    IgnoreMatchKind::Exact => "exact match",
                    IgnoreMatchKind::InsideProtected => "inside protected folder",
                    IgnoreMatchKind::ContainsProtected => "contains protected folder",
                };
                println!(
                    " Protected ({relation}): {} matches line {}: {}",
                    resolved.display(),
                    entry.line,
                    entry.raw
                );
            } else {
                println!(" Not protected: {}", resolved.display());
            }
        }
    }
    Ok(())
}

/// Shared by `cmac ignore add` and the TUI `i` action.
pub(crate) fn add_path_to_ignore(home: &Path, path: &Path) -> Result<bool> {
    let (changed, _) = add_path_with_entry(home, path)?;
    Ok(changed)
}

fn add_path_with_entry(home: &Path, path: &Path) -> Result<(bool, String)> {
    let file = ignore_path(home);
    let existing = read_raw_ignore(home, &file)?;
    let (updated, changed, entry) = add_ignore_entry(&existing, path, home)
        .with_context(|| format!("cannot update {}", file.display()))?;
    if changed {
        write_ignore_file(home, &updated)
            .with_context(|| format!("cannot write {}", file.display()))?;
    }
    Ok((changed, entry))
}

fn read_raw_ignore(home: &Path, file: &Path) -> Result<String> {
    Ok(read_ignore_file(home)
        .with_context(|| format!("cannot read {}", file.display()))?
        .unwrap_or_default())
}

fn resolve_user_path(raw: &Path, home: &Path) -> Result<PathBuf> {
    let raw_str = raw.to_string_lossy();
    let expanded = if raw_str == "~" {
        home.to_path_buf()
    } else if let Some(rel) = raw_str.strip_prefix("~/") {
        home.join(rel)
    } else if raw_str.starts_with('~') {
        parse_ignore_path(&raw_str, home)?;
        unreachable!()
    } else {
        std::path::absolute(raw).with_context(|| format!("invalid path: {}", raw.display()))?
    };
    parse_ignore_path(&expanded.to_string_lossy(), home)
        .map_err(|e| anyhow::anyhow!("{e}"))
}
