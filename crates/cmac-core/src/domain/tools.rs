use super::clean::Skipped;
use std::path::{Path, PathBuf};

/// Who installed a command-line tool, and so who can remove it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Brew,
    Npm,
    Uv,
    Pipx,
    Cargo,
    /// The tool's own installer.
    Own,
}

impl Via {
    pub const MANAGERS: [Via; 5] = [Via::Brew, Via::Npm, Via::Uv, Via::Pipx, Via::Cargo];

    pub fn as_str(self) -> &'static str {
        match self {
            Via::Brew => "brew",
            Via::Npm => "npm",
            Via::Uv => "uv",
            Via::Pipx => "pipx",
            Via::Cargo => "cargo",
            Via::Own => "own",
        }
    }

    /// The command that removes `name`. `None` for tools with their own installer.
    pub fn uninstall_command(self, name: &str, prefix: Option<&Path>) -> Option<Vec<String>> {
        let words: &[&str] = match self {
            Via::Brew => &["brew", "uninstall", "--formula"],
            Via::Npm => &["npm", "uninstall", "-g"],
            Via::Uv => &["uv", "tool", "uninstall"],
            Via::Pipx => &["pipx", "uninstall"],
            Via::Cargo => &["cargo", "uninstall"],
            Via::Own => return None,
        };
        let mut command: Vec<String> = words.iter().copied().map(String::from).collect();
        if let Some(prefix) = prefix {
            command.extend(["--prefix".into(), prefix.display().to_string()]);
        }
        command.push(name.into());
        Some(command)
    }
}

#[derive(Debug, Clone)]
pub struct Tool {
    pub name: String,
    pub via: Via,
    pub version: Option<String>,
    /// Where the program itself is installed.
    pub paths: Vec<PathBuf>,
    pub size: u64,
    /// Known config, history and cache folders it keeps in the home directory.
    pub data: Vec<PathBuf>,
    pub data_size: u64,
    /// `false` when it is only there because something else needed it.
    pub requested: bool,
    /// Installed tools that depend on this one.
    pub needed_by: Vec<String>,
    /// npm only: the folder it was installed under, when not the default one.
    pub prefix: Option<PathBuf>,
    /// npm only: how many copies of this package are installed.
    pub copies: usize,
    /// With several copies: whether typing its command runs this one. `None` when unknown.
    pub runs: Option<bool>,
}

impl Tool {
    /// The Node version (fnm, nvm) this copy belongs to.
    pub fn node_version(&self) -> Option<&str> {
        let mut parts = self.prefix.as_deref()?.iter().filter_map(|p| p.to_str());
        while let Some(part) = parts.next() {
            match part {
                "node-versions" => return parts.next(),
                ".nvm" => return parts.nth(2),
                _ => {}
            }
        }
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolsReport {
    /// Biggest (program plus data) first.
    pub tools: Vec<Tool>,
    /// Package managers that could not be asked.
    pub skipped: Vec<Skipped>,
}
