//! The cleanups `cmac prune` can ask other programs to do. None of them uses the Trash.

use crate::domain::{Category, Risk};

pub struct Task {
    /// The id is what `--ids` takes. `safe` tasks run by default, `review` ones only by id.
    pub category: Category,
    /// Exactly what runs, without a shell.
    pub command: &'static [&'static str],
    /// What it removes from: home-relative, or absolute. If any is on the user's ignore
    /// list, the task does not run.
    pub touches: &'static [&'static str],
}

const fn task(
    id: &'static str,
    name: &'static str,
    risk: Risk,
    hint: &'static str,
    command: &'static [&'static str],
    touches: &'static [&'static str],
) -> Task {
    Task { category: Category { id, name, description: name, risk, hint }, command, touches }
}

const DOCKER: &[&str] = &["Library/Containers/com.docker.docker", ".docker"];
const BREW: &[&str] = &["Library/Caches/Homebrew", "/opt/homebrew/Cellar", "/usr/local/Cellar"];

/// In the order they run. `-f` only stops Docker from asking again.
pub static TASKS: &[Task] = &[
    task("docker-build-cache", "Docker build cache", Risk::Safe, "The next builds are slower.",
        &["docker", "builder", "prune", "-f"], DOCKER),
    task("docker-dangling-images", "Docker untagged images", Risk::Safe, "Leftovers of earlier builds.",
        &["docker", "image", "prune", "-f"], DOCKER),
    task("docker-unused-images", "Docker images no container uses", Risk::Review,
        "Downloaded again when needed; images you built yourself must be built again.",
        &["docker", "image", "prune", "-a", "-f"], DOCKER),
    task("pnpm-store", "pnpm packages no project uses", Risk::Safe, "Downloaded again when needed.",
        &["pnpm", "store", "prune"], &["Library/pnpm"]),
    task("go-modules", "Go module cache", Risk::Review, "Modules download again when needed.",
        &["go", "clean", "-modcache"], &["go/pkg/mod"]),
    task("conda-packages", "Conda package cache", Risk::Review, "Environments may link into it; packages download again when needed.",
        &["conda", "clean", "--all", "--yes"], &[".conda/pkgs"]),
    task("uv-cache", "uv cache", Risk::Safe, "Packages download again when needed.",
        &["uv", "cache", "prune"], &[".cache/uv"]),
    task("npm-cache", "npm cache", Risk::Safe, "Packages download again when needed.",
        &["npm", "cache", "clean", "--force"], &[".npm"]),
    task("simulators", "Simulators of missing runtimes", Risk::Safe, "Their app data goes with them.",
        &["xcrun", "simctl", "delete", "unavailable"], &["Library/Developer/CoreSimulator"]),
    task("homebrew", "Old Homebrew versions and downloads", Risk::Safe, "Installed versions stay.",
        &["brew", "cleanup"], BREW),
    task("brew-autoremove", "Unused Homebrew dependencies", Risk::Safe, "Homebrew removes formulae no installed formula needs.",
        &["brew", "autoremove"], BREW),
    task("time-machine-snapshots", "Local Time Machine snapshots", Risk::Review,
        "Snapshot size is unknown; thinning removes local restore points managed by Time Machine.",
        &["tmutil", "thinlocalsnapshots", "/", "100000000000", "1"], &[]),
];

pub fn task_for(id: &str) -> Option<&'static Task> {
    TASKS.iter().find(|t| t.category.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn task_ids_are_unique_kebab_case_and_have_commands() {
        let mut seen = HashSet::new();
        for task in TASKS {
            let id = task.category.id;
            assert!(seen.insert(id), "duplicate task id {id}");
            assert!(!id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{id}");
            assert!(!task.command.is_empty(), "empty command for {id}");
            assert_ne!(task.category.risk, Risk::Dangerous);
        }
    }
}
