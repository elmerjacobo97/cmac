//! `cmac doctor`: diagnose Full Disk Access, config files, history and system tools.

use crate::app::{Config, IgnoreList, all_category_ids};
use crate::domain::{AccessStatus, CheckStatus, DoctorCheck, DoctorInput, DoctorReport};
use crate::ports::{FileSystem, HistoryLog};
use crate::rules::Rule;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub fn doctor(
    fs: &dyn FileSystem,
    history: &dyn HistoryLog,
    home: &Path,
    rules: &[Rule],
    input: DoctorInput,
) -> DoctorReport {
    let mut checks = Vec::new();
    let terminal = input.terminal.clone();
    let fda_hint = fda_hint(terminal.as_deref());

    let permission_targets = [
        ("fda-trash", "Trash (~/.Trash)", home.join(".Trash"), true, true),
        ("fda-safari", "Safari (~/Library/Safari)", home.join("Library/Safari"), true, false),
        ("fda-mail", "Mail (~/Library/Mail)", home.join("Library/Mail"), true, false),
        (
            "fda-ios-backups",
            "iOS backups (MobileSync/Backup)",
            home.join("Library/Application Support/MobileSync/Backup"),
            true,
            false,
        ),
        (
            "fda-launch-daemons",
            "System LaunchDaemons (/Library/LaunchDaemons)",
            PathBuf::from("/Library/LaunchDaemons"),
            false,
            false,
        ),
    ];

    let mut any_denied = false;
    let mut any_tcc_readable = false;

    for (id, label, path, tcc_protected, critical) in permission_targets {
        match fs.read_dir(&path) {
            Ok(_) => {
                if tcc_protected {
                    any_tcc_readable = true;
                }
                checks.push(DoctorCheck {
                    id: id.into(),
                    group: "permissions",
                    label: label.into(),
                    status: CheckStatus::Ok,
                    detail: "readable".into(),
                    hint: None,
                });
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                checks.push(DoctorCheck {
                    id: id.into(),
                    group: "permissions",
                    label: label.into(),
                    status: CheckStatus::Ok,
                    detail: "not present".into(),
                    hint: None,
                });
            }
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                any_denied = true;
                checks.push(DoctorCheck {
                    id: id.into(),
                    group: "permissions",
                    label: label.into(),
                    status: if critical { CheckStatus::Fail } else { CheckStatus::Warn },
                    detail: "permission denied".into(),
                    hint: Some(fda_hint.clone()),
                });
            }
            Err(e) => {
                checks.push(DoctorCheck {
                    id: id.into(),
                    group: "permissions",
                    label: label.into(),
                    status: CheckStatus::Warn,
                    detail: e.to_string(),
                    hint: None,
                });
            }
        }
    }

    let full_disk_access = if any_denied {
        AccessStatus::Denied
    } else if any_tcc_readable {
        AccessStatus::Granted
    } else {
        AccessStatus::Unknown
    };

    checks.push(check_ignore(input.ignore_file, home));
    checks.push(check_config(fs, input.config_file, home, rules));
    checks.push(check_history(history));

    let mut optional_present = Vec::new();
    let mut optional_missing = Vec::new();
    for tool in input.tools {
        if tool.required {
            checks.push(DoctorCheck {
                id: format!("tool-{}", tool.name),
                group: "tools",
                label: tool.name.into(),
                status: if tool.found { CheckStatus::Ok } else { CheckStatus::Warn },
                detail: if tool.found { "available".into() } else { "missing".into() },
                hint: (!tool.found).then(|| tool.note.into()),
            });
        } else if tool.found {
            optional_present.push(tool.name);
        } else {
            optional_missing.push(tool.name);
        }
    }
    if !optional_present.is_empty() || !optional_missing.is_empty() {
        let detail = match (optional_present.is_empty(), optional_missing.is_empty()) {
            (true, _) => "none detected".into(),
            (false, true) => format!("all available ({})", optional_present.join(", ")),
            (false, false) => format!(
                "available: {} (not installed: {})",
                optional_present.join(", "),
                optional_missing.join(", ")
            ),
        };
        checks.push(DoctorCheck {
            id: "tools-optional".into(),
            group: "tools",
            label: "Optional maintenance CLIs".into(),
            status: CheckStatus::Ok,
            detail,
            hint: None,
        });
    }

    DoctorReport {
        full_disk_access,
        terminal,
        checks,
    }
}

fn check_ignore(ignore_file: Result<Option<String>, String>, home: &Path) -> DoctorCheck {
    let label = "Ignore list (~/.config/cmac/ignore)".to_string();
    match ignore_file {
        Err(e) => DoctorCheck {
            id: "config-ignore".into(),
            group: "config",
            label,
            status: CheckStatus::Fail,
            detail: e,
            hint: Some("Fix permissions or remove a broken symlink at ~/.config/cmac/ignore.".into()),
        },
        Ok(None) => DoctorCheck {
            id: "config-ignore".into(),
            group: "config",
            label,
            status: CheckStatus::Ok,
            detail: "not configured".into(),
            hint: None,
        },
        Ok(Some(text)) => match IgnoreList::parse(&text, home) {
            Ok(list) => DoctorCheck {
                id: "config-ignore".into(),
                group: "config",
                label,
                status: CheckStatus::Ok,
                detail: format!("{} rule(s)", list.entries().len()),
                hint: None,
            },
            Err(e) => DoctorCheck {
                id: "config-ignore".into(),
                group: "config",
                label,
                status: CheckStatus::Fail,
                detail: e.to_string(),
                hint: Some("Fix ~/.config/cmac/ignore or manage it via `cmac ignore`.".into()),
            },
        },
    }
}

fn check_config(
    fs: &dyn FileSystem,
    config_file: Result<Option<String>, String>,
    home: &Path,
    rules: &[Rule],
) -> DoctorCheck {
    let label = "Config (~/.config/cmac/config.toml)".to_string();
    match config_file {
        Err(e) => DoctorCheck {
            id: "config-toml".into(),
            group: "config",
            label,
            status: CheckStatus::Fail,
            detail: e,
            hint: Some("Fix permissions or remove a broken symlink at ~/.config/cmac/config.toml.".into()),
        },
        Ok(None) => DoctorCheck {
            id: "config-toml".into(),
            group: "config",
            label,
            status: CheckStatus::Ok,
            detail: "not configured (using defaults)".into(),
            hint: None,
        },
        Ok(Some(text)) => match Config::parse(&text, home, &all_category_ids(rules)) {
            Ok(cfg) => {
                let mut missing = Vec::new();
                for p in &cfg.projects {
                    if fs.stat(p).is_err() {
                        missing.push(p.display().to_string());
                    }
                }
                let summary = summarize_config(&cfg);
                if missing.is_empty() {
                    DoctorCheck {
                        id: "config-toml".into(),
                        group: "config",
                        label,
                        status: CheckStatus::Ok,
                        detail: summary,
                        hint: None,
                    }
                } else {
                    DoctorCheck {
                        id: "config-toml".into(),
                        group: "config",
                        label,
                        status: CheckStatus::Warn,
                        detail: format!("{summary}; missing project path(s): {}", missing.join(", ")),
                        hint: Some("Reconnect the volume or update `projects` in ~/.config/cmac/config.toml.".into()),
                    }
                }
            }
            Err(e) => DoctorCheck {
                id: "config-toml".into(),
                group: "config",
                label,
                status: CheckStatus::Fail,
                detail: e.to_string(),
                hint: Some("Fix the invalid line in ~/.config/cmac/config.toml.".into()),
            },
        },
    }
}

fn summarize_config(cfg: &Config) -> String {
    let mut parts = Vec::new();
    if !cfg.projects.is_empty() {
        parts.push(format!("{} project root(s)", cfg.projects.len()));
    }
    if let Some(min) = cfg.min_size {
        parts.push(format!("min_size {min}"));
    }
    if let Some(days) = cfg.older_than_days {
        parts.push(format!("older_than_days {days}"));
    }
    if !cfg.exclude_categories.is_empty() {
        parts.push(format!("{} excluded category(s)", cfg.exclude_categories.len()));
    }
    if let Some(days) = cfg.history_max_days {
        parts.push(format!("history_max_days {days}"));
    }
    if let Some(runs) = cfg.history_max_runs {
        parts.push(format!("history_max_runs {runs}"));
    }
    if parts.is_empty() {
        "valid (no overrides set)".into()
    } else {
        parts.join(", ")
    }
}

fn check_history(history: &dyn HistoryLog) -> DoctorCheck {
    let label = "History log (history.jsonl)".to_string();
    match history.read() {
        Ok(read) if read.unreadable == 0 => DoctorCheck {
            id: "config-history".into(),
            group: "config",
            label,
            status: CheckStatus::Ok,
            detail: format!("{} entry(s)", read.entries.len()),
            hint: None,
        },
        Ok(read) => DoctorCheck {
            id: "config-history".into(),
            group: "config",
            label,
            status: CheckStatus::Warn,
            detail: format!("{} entry(s), {} unreadable line(s)", read.entries.len(), read.unreadable),
            hint: Some("Corrupted lines in history.jsonl are ignored during undo. Run `cmac history prune --apply` to compact the log.".into()),
        },
        Err(e) => DoctorCheck {
            id: "config-history".into(),
            group: "config",
            label,
            status: CheckStatus::Fail,
            detail: e.to_string(),
            hint: Some("Check permissions on ~/Library/Application Support/cmac/history.jsonl.".into()),
        },
    }
}

fn fda_hint(terminal: Option<&str>) -> String {
    match terminal {
        Some(term) => format!(
            "Grant {term} Full Disk Access in System Settings > Privacy & Security > Full Disk Access, then restart it."
        ),
        None => "Grant your terminal Full Disk Access in System Settings > Privacy & Security > Full Disk Access, then restart it.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ToolProbe;
    use crate::rules::CATALOG;
    use crate::testing::{FakeFileSystem, FakeHistoryLog};

    fn input() -> DoctorInput {
        DoctorInput {
            terminal: Some("Ghostty".into()),
            ignore_file: Ok(None),
            config_file: Ok(None),
            tools: vec![
                ToolProbe { name: "lsof", required: true, found: true, note: "open file checks" },
                ToolProbe { name: "brew", required: false, found: true, note: "Homebrew" },
            ],
        }
    }

    #[test]
    fn granted_when_tcc_folders_are_readable() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/Users/me", 0);
        fs.dir("/Users/me/.Trash", 0);
        let r = doctor(&fs, &FakeHistoryLog::default(), Path::new("/Users/me"), CATALOG, input());
        assert_eq!(r.full_disk_access, AccessStatus::Granted);
        assert!(r.ok());
    }

    #[test]
    fn denied_when_trash_or_safari_is_blocked() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/Users/me", 0);
        fs.dir("/Users/me/.Trash", 0);
        fs.deny("/Users/me/.Trash");
        let r = doctor(&fs, &FakeHistoryLog::default(), Path::new("/Users/me"), CATALOG, input());
        assert_eq!(r.full_disk_access, AccessStatus::Denied);
        assert!(!r.ok());
        let trash = r.checks.iter().find(|c| c.id == "fda-trash").unwrap();
        assert_eq!(trash.status, CheckStatus::Fail);
        assert!(trash.hint.as_deref().unwrap().contains("Ghostty"));
    }

    #[test]
    fn reports_bad_config_and_missing_project_dirs() {
        let mut fs = FakeFileSystem::new();
        fs.dir("/Users/me", 0);
        fs.dir("/Users/me/.Trash", 0);
        let mut bad = input();
        bad.ignore_file = Ok(Some("relative/path\n".into()));
        bad.config_file = Ok(Some("projects = [\"/missing/proj\"]\n".into()));
        let r = doctor(&fs, &FakeHistoryLog::default(), Path::new("/Users/me"), CATALOG, bad);
        assert!(!r.ok());
        assert_eq!(r.checks.iter().find(|c| c.id == "config-ignore").unwrap().status, CheckStatus::Fail);
        assert_eq!(r.checks.iter().find(|c| c.id == "config-toml").unwrap().status, CheckStatus::Warn);
    }
}
