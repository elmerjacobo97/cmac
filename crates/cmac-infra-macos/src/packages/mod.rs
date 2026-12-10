//! Package managers, asked through their own commands. No shell, nothing is changed.

mod brew;
mod cargo;
mod npm;
mod pipx;
mod uv;

use cmac_core::domain::Via;
use cmac_core::ports::{Package, PackageInspector, PackageRemover};
use std::io;
use std::path::PathBuf;
use std::process::Command;

pub struct MacPackages {
    home: PathBuf,
}

impl MacPackages {
    pub fn in_home(home: &std::path::Path) -> Self {
        Self { home: home.to_path_buf() }
    }
}

impl PackageInspector for MacPackages {
    fn installed(&self, via: Via) -> io::Result<Option<Vec<Package>>> {
        match via {
            Via::Brew => brew::installed(),
            Via::Npm => npm::installed(&self.home),
            Via::Uv => uv::installed(),
            Via::Pipx => pipx::installed(),
            Via::Cargo => cargo::installed(&self.home),
            Via::Own => Ok(None),
        }
    }
}

impl PackageRemover for MacPackages {
    /// Runs exactly the command the plan showed. No shell, no `--force`, and Homebrew
    /// is told not to remove anything else on its own.
    fn uninstall(&self, via: Via, name: &str, prefix: Option<&std::path::Path>) -> io::Result<()> {
        if name.starts_with('-') || name.is_empty() {
            return Err(io::Error::other("unusual package name"));
        }
        let words = via.uninstall_command(name, prefix).ok_or_else(|| io::Error::other("no uninstall command"))?;
        let out = Command::new(&words[0])
            .args(&words[1..])
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("HOMEBREW_NO_AUTOREMOVE", "1")
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::null())
            .output()?;
        if out.status.success() {
            return Ok(());
        }
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("no message");
        Err(io::Error::other(format!("`{}` failed: {why}", words.join(" "))))
    }
}

/// Standard output of a command; `None` when the program is not installed.
fn output(program: &str, args: &[&str]) -> io::Result<Option<String>> {
    let out = Command::new(program)
        .args(args)
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("NO_COLOR", "1")
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // `npm ls` exits non-zero over a broken package but still prints the list.
    if !out.status.success() && !text.trim_start().starts_with('{') {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(io::Error::other(format!("`{program}` failed: {}", why.lines().next().unwrap_or("no message"))));
    }
    Ok(Some(text))
}

fn json(text: &str) -> io::Result<serde_json::Value> {
    serde_json::from_str(text).map_err(|e| io::Error::other(format!("unexpected output: {e}")))
}
