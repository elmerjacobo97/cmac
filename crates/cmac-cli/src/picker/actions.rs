//! Side-effecting row actions shared by `Picker` and `Browser`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub trait RowActions {
    fn reveal(&self, path: &Path) -> Result<(), String>;
    fn ignore(&self, path: &Path) -> Result<bool, String>;
}

/// Default no-op implementation used in unit tests.
pub struct NoopActions;

impl RowActions for NoopActions {
    fn reveal(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }

    fn ignore(&self, _: &Path) -> Result<bool, String> {
        Ok(true)
    }
}

/// Real macOS actions: reveal in Finder and append to `~/.config/cmac/ignore`.
pub struct MacActions {
    home: PathBuf,
}

impl MacActions {
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }
}

impl RowActions for MacActions {
    fn reveal(&self, path: &Path) -> Result<(), String> {
        let status = Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open exited with {status}"))
        }
    }

    fn ignore(&self, path: &Path) -> Result<bool, String> {
        crate::commands::add_path_to_ignore(&self.home, path).map_err(|e| e.to_string())
    }
}
