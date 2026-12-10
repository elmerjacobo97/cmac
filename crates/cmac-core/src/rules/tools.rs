//! Tools with their own installer, and the folders known tools keep. Home-relative.

use crate::domain::{Category, Risk};

/// Removed by its package manager: not through the Trash.
pub const PACKAGE: Category = Category {
    id: "tool-package",
    name: "Uninstalled by its package manager",
    description: "A tool installed by Homebrew, npm, uv, pipx or cargo",
    risk: Risk::Safe,
    hint: "Does not go to the Trash; install it again to get it back.",
};

/// The files of a tool with its own installer.
pub const PROGRAM: Category = Category {
    id: "tool-files",
    name: "Program files",
    description: "A tool installed by its own installer",
    risk: Risk::Safe,
    hint: "Install it again to get it back.",
};

pub const DATA: Category = Category {
    id: "tool-data",
    name: "Tool data",
    description: "Config, history and cache folders of a tool",
    risk: Risk::Review,
    hint: "May hold settings, history, sessions and credentials.",
};

/// Runtimes and managers other things rely on without saying so.
pub static BASE_TOOLS: &[&str] = &["node", "npm", "git", "python", "uv", "pipx", "fnm", "rust", "rustup"];

/// A tool no package manager knows about. It is installed if its first path exists.
pub struct OwnTool {
    pub name: &'static str,
    pub paths: &'static [&'static str],
}

pub static OWN_TOOLS: &[OwnTool] = &[
    OwnTool { name: "claude", paths: &[".local/share/claude", ".local/bin/claude"] },
    OwnTool { name: "codex", paths: &[".codex/packages/standalone", ".local/bin/codex"] },
    OwnTool { name: "cursor-agent", paths: &[".local/share/cursor-agent", ".local/bin/cursor-agent"] },
    OwnTool { name: "opencode", paths: &[".opencode/bin"] },
    OwnTool { name: "bun", paths: &[".bun/bin/bun", ".bun/bin/bunx"] },
];

/// Data folders of a tool, under any of the names it is installed as.
pub struct ToolData {
    pub names: &'static [&'static str],
    pub paths: &'static [&'static str],
}

pub static TOOL_DATA: &[ToolData] = &[
    ToolData { names: &["claude", "claude-code", "@anthropic-ai/claude-code"], paths: &[".claude", ".claude.json"] },
    ToolData { names: &["codex", "@openai/codex"], paths: &[".codex"] },
    ToolData {
        names: &["opencode", "opencode-ai"],
        paths: &[".opencode", ".config/opencode", ".local/share/opencode"],
    },
    ToolData { names: &["qwen-code", "@qwen-code/qwen-code"], paths: &[".qwen"] },
    ToolData { names: &["gemini-cli", "@google/gemini-cli"], paths: &[".gemini"] },
    ToolData { names: &["mole"], paths: &[".config/mole"] },
];
