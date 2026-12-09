use crate::domain::{Category, CleanPolicy, Risk};

/// A category plus where it lives. Locations are relative to the home directory.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub category: Category,
    pub locations: &'static [&'static str],
    /// If set, also report how many bytes are in files older than this many days.
    pub old_after_days: Option<u64>,
    /// What `cmac clean` may do with this category.
    pub clean: CleanPolicy,
}

const fn cat(id: &'static str, name: &'static str, description: &'static str, risk: Risk, hint: &'static str) -> Category {
    Category { id, name, description, risk, hint }
}

pub static CATALOG: &[Rule] = &[
    Rule {
        category: cat("user-caches", "App caches", "Per-app caches in ~/Library/Caches", Risk::Safe,
            "Apps rebuild these automatically; quit the app first and expect a slower first launch."),
        locations: &["Library/Caches"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("user-logs", "Logs", "App and system logs in ~/Library/Logs", Risk::Safe,
            "Only useful for debugging; safe to remove."),
        locations: &["Library/Logs"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("xcode-derived-data", "Xcode DerivedData", "Xcode build products and indexes", Risk::Safe,
            "Rebuilt on the next build (first build is slower)."),
        locations: &["Library/Developer/Xcode/DerivedData"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("xcode-device-support", "Xcode device support", "Debug symbols copied from connected iOS devices", Risk::Safe,
            "Re-created when you connect a device again."),
        locations: &["Library/Developer/Xcode/iOS DeviceSupport"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("xcode-archives", "Xcode archives", "Archived app builds", Risk::Review,
            "Needed to symbolicate crash reports of shipped builds; keep the ones you released."),
        locations: &["Library/Developer/Xcode/Archives"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
    Rule {
        category: cat("simulators", "iOS simulators", "CoreSimulator device data", Risk::Review,
            "Contains simulator app data; `xcrun simctl delete unavailable` is the safer cleanup."),
        locations: &["Library/Developer/CoreSimulator/Devices"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
    Rule {
        category: cat("homebrew-cache", "Homebrew downloads", "Downloaded bottles and sources", Risk::Safe,
            "`brew cleanup` does the same; re-downloaded when needed."),
        locations: &["Library/Caches/Homebrew"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("npm-cache", "npm cache", "~/.npm download cache", Risk::Safe,
            "Re-downloaded on the next install."),
        locations: &[".npm"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("pnpm-store", "pnpm store", "Content-addressed package store", Risk::Review,
            "Projects hard-link to it; prefer `pnpm store prune` over deleting it."),
        locations: &["Library/pnpm/store", "Library/Caches/pnpm"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("bun-cache", "Bun cache", "Bun package download cache", Risk::Safe,
            "Re-downloaded on the next install."),
        locations: &[".bun/install/cache"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("cargo-cache", "Cargo cache", "Downloaded crates and git checkouts", Risk::Safe,
            "Re-downloaded on the next build; offline builds will fail until then."),
        locations: &[".cargo/registry", ".cargo/git"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("gradle-cache", "Gradle cache", "Gradle dependency and build caches", Risk::Safe,
            "Re-downloaded on the next build."),
        locations: &[".gradle/caches"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("dot-cache", "~/.cache", "Generic XDG cache directory", Risk::Review,
            "Mostly regenerable, but may hold large model downloads (e.g. Hugging Face) that are slow to fetch again."),
        locations: &[".cache"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("trash", "Trash", "Items already deleted by you", Risk::Review,
            "Emptying it is permanent."),
        locations: &[".Trash"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("downloads", "Downloads", "Your Downloads folder", Risk::Review,
            "Your files; review before removing. Old files are the likeliest candidates."),
        locations: &["Downloads"],
        old_after_days: Some(30),
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("ios-backups", "iOS device backups", "Finder backups of iPhones/iPads", Risk::Review,
            "May be your only backup of a device."),
        locations: &["Library/Application Support/MobileSync/Backup"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
    Rule {
        category: cat("docker-data", "Docker data", "Docker Desktop disk image and volumes", Risk::Review,
            "Contains images, containers and volumes; use `docker system prune` instead of deleting files."),
        locations: &["Library/Containers/com.docker.docker/Data"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
];

/// Categories found by searching project folders (`--projects`).
pub mod projects {
    use super::*;

    pub const NODE_MODULES: Category = cat("project-node-modules", "node_modules", "JavaScript dependencies inside projects", Risk::Safe,
        "Restored by `npm/pnpm/yarn/bun install`.");
    pub const RUST_TARGET: Category = cat("project-rust-target", "Rust target/", "Cargo build output inside projects", Risk::Safe,
        "Rebuilt by `cargo build` (can take a while for big projects).");
    pub const NEXT_BUILD: Category = cat("project-next-build", "Next.js .next/", "Next.js build output", Risk::Safe,
        "Rebuilt by `next build` / `next dev`.");
    pub const GRADLE_PROJECT: Category = cat("project-gradle", "Project .gradle/", "Gradle per-project cache", Risk::Safe,
        "Rebuilt on the next Gradle run.");
    pub const PYTHON_VENV: Category = cat("project-python-venv", "Python virtualenvs", "Virtual environments inside projects", Risk::Review,
        "Recreatable only if the project has a requirements/lock file.");

    pub const ALL: &[Category] = &[NODE_MODULES, RUST_TARGET, NEXT_BUILD, GRADLE_PROJECT, PYTHON_VENV];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::is_protected;
    use std::collections::HashSet;
    use std::path::Path;

    #[test]
    fn ids_are_unique_and_kebab_case() {
        let mut seen = HashSet::new();
        for id in CATALOG.iter().map(|r| r.category.id).chain(projects::ALL.iter().map(|c| c.id)) {
            assert!(seen.insert(id), "duplicate id {id}");
            assert!(id.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{id}");
        }
    }

    #[test]
    fn no_rule_points_at_a_protected_path() {
        let home = Path::new("/Users/me");
        for rule in CATALOG {
            for loc in rule.locations {
                assert!(!is_protected(&home.join(loc), home), "{} -> {loc}", rule.category.id);
            }
        }
    }

    #[test]
    fn no_rule_is_dangerous() {
        assert!(CATALOG.iter().all(|r| r.category.risk != Risk::Dangerous));
    }
}
