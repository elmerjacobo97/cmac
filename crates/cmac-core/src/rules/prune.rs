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
    task("simulators", "Simulators of missing runtimes", Risk::Safe, "Their app data goes with them.",
        &["xcrun", "simctl", "delete", "unavailable"], &["Library/Developer/CoreSimulator"]),
    task("homebrew", "Old Homebrew versions and downloads", Risk::Safe, "Installed versions stay.",
        &["brew", "cleanup"], &["Library/Caches/Homebrew", "/opt/homebrew", "/usr/local/Cellar"]),
];

pub fn task_for(id: &str) -> Option<&'static Task> {
    TASKS.iter().find(|t| t.category.id == id)
}
