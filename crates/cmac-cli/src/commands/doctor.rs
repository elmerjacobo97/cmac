//! `cmac doctor`.

use anyhow::Result;
use cmac_api::DoctorOutput;
use cmac_core::app::doctor;
use cmac_core::domain::{DoctorInput, DoctorReport, ToolProbe};
use cmac_core::rules::CATALOG;
use cmac_infra_macos::{FileHistory, StdFileSystem, read_config_file, read_ignore_file};
use std::path::Path;

use crate::cli::DoctorArgs;
use crate::render;

use super::*;

pub fn run_doctor(args: DoctorArgs) -> Result<()> {
    let home = home()?;
    let report = run_doctor_report(&home);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&DoctorOutput::from(&report))?);
    } else {
        render::doctor_report(&report);
    }
    Ok(())
}

pub(crate) fn run_doctor_report(home: &Path) -> DoctorReport {
    let terminal = std::env::var("TERM_PROGRAM")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let tools = vec![
        probe_bin("/usr/sbin/lsof", "lsof", true, "open-file protection during `clean`"),
        probe_bin("/usr/bin/mdls", "mdls", true, "last-opened dates for `apps`"),
        probe_bin("/bin/launchctl", "launchctl", true, "loaded background jobs for `agents`"),
        probe_bin("/usr/sbin/diskutil", "diskutil", true, "APFS volume detection for `dupes --clone`"),
        probe_bin("/usr/bin/tmutil", "tmutil", true, "local Time Machine snapshot pruning"),
        probe_path("brew", false, "Homebrew cleanup"),
        probe_path("docker", false, "Docker cleanup"),
        probe_path("npm", false, "npm tools & cache"),
        probe_path("pnpm", false, "pnpm store"),
        probe_path("uv", false, "uv tools & cache"),
        probe_path("go", false, "Go module cache"),
        probe_path("conda", false, "Conda package cache"),
        probe_path("xcrun", false, "Xcode simulator cleanup"),
    ];
    let input = DoctorInput {
        terminal,
        ignore_file: read_ignore_file(home).map_err(|e| e.to_string()),
        config_file: read_config_file(home).map_err(|e| e.to_string()),
        tools,
    };
    let history = FileHistory::in_home(home);
    doctor(&StdFileSystem, &history, home, CATALOG, input)
}

fn probe_bin(abs: &str, name: &'static str, required: bool, note: &'static str) -> ToolProbe {
    ToolProbe {
        name,
        required,
        found: Path::new(abs).is_file(),
        note,
    }
}

fn probe_path(name: &'static str, required: bool, note: &'static str) -> ToolProbe {
    let found = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join(name).is_file()));
    ToolProbe { name, required, found, note }
}
