use super::clean::Skipped;
use std::path::PathBuf;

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
    pub fn uninstall_command(self, name: &str) -> Option<Vec<String>> {
        let words: &[&str] = match self {
            Via::Brew => &["brew", "uninstall", "--formula"],
            Via::Npm => &["npm", "uninstall", "-g"],
            Via::Uv => &["uv", "tool", "uninstall"],
            Via::Pipx => &["pipx", "uninstall"],
            Via::Cargo => &["cargo", "uninstall"],
            Via::Own => return None,
        };
        Some(words.iter().copied().chain([name]).map(String::from).collect())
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
}

#[derive(Debug, Clone, Default)]
pub struct ToolsReport {
    /// Biggest (program plus data) first.
    pub tools: Vec<Tool>,
    /// Package managers that could not be asked.
    pub skipped: Vec<Skipped>,
}
