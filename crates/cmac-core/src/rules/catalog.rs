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

/// Folders that items next to them link into (see `app/clean/shared.rs`).
pub static SHARED_STORES: &[&str] = &[".cache/huggingface/hub/blobs"];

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
        category: cat("xcode-device-support", "Xcode device support", "Debug symbols copied from connected Apple devices", Risk::Safe,
            "Re-created when you connect a device again."),
        locations: &[
            "Library/Developer/Xcode/iOS DeviceSupport",
            "Library/Developer/Xcode/watchOS DeviceSupport",
            "Library/Developer/Xcode/tvOS DeviceSupport",
            "Library/Developer/Xcode/visionOS DeviceSupport",
        ],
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
            "`npm cache clean --force` clears it; packages download again when needed."),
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
        category: cat("editor-caches", "Editor caches", "VS Code and Cursor caches", Risk::Safe,
            "Rebuilt by the editor; quit it first. Settings and extensions are not touched."),
        locations: &[
            "Library/Application Support/Code/Cache",
            "Library/Application Support/Code/CachedData",
            "Library/Application Support/Code/CachedExtensionVSIXs",
            "Library/Application Support/Cursor/Cache",
            "Library/Application Support/Cursor/CachedData",
            "Library/Application Support/Cursor/CachedExtensionVSIXs",
        ],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("simulator-caches", "Simulator caches", "CoreSimulator caches", Risk::Safe,
            "Rebuilt by the iOS simulators."),
        locations: &["Library/Developer/CoreSimulator/Caches"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("xcode-test-devices", "Xcode test devices", "Simulator clones made by Xcode test runs", Risk::Review,
            "Recreated by the next test run; do not remove while tests are running."),
        locations: &["Library/Developer/XCTestDevices"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("uv-cache", "uv cache", "Python packages downloaded by uv", Risk::Safe,
            "`uv cache prune` removes entries no longer needed by installed tools."),
        locations: &[".cache/uv"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("python-caches", "Python caches", "pip, Poetry and mypy caches", Risk::Safe,
            "Rebuilt or re-downloaded when needed."),
        locations: &["Library/Caches/pip", ".cache/pip", "Library/Caches/pypoetry", ".cache/pypoetry", "Library/Caches/mypy", ".cache/mypy"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("swiftpm-cache", "SwiftPM cache", "Swift package manager downloads and build metadata", Risk::Safe,
            "Recreated by the next Swift package build."),
        locations: &["Library/Caches/org.swift.swiftpm"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("cocoapods-cache", "CocoaPods cache", "Downloaded CocoaPods sources and specs", Risk::Safe,
            "Downloaded again on the next install."),
        locations: &["Library/Caches/CocoaPods"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("playwright-cache", "Playwright browsers", "Browser binaries installed by Playwright", Risk::Safe,
            "Downloaded again when a project installs its browsers."),
        locations: &["Library/Caches/ms-playwright"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("jetbrains-cache", "JetBrains caches", "IDE indexes and caches", Risk::Safe,
            "Rebuilt by JetBrains IDEs; quit them first."),
        locations: &["Library/Caches/JetBrains"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("diagnostic-reports", "Diagnostic reports", "Crash and diagnostic reports", Risk::Review,
            "Keep reports you still need for debugging."),
        locations: &["Library/Logs/DiagnosticReports"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("yarn-cache", "Yarn cache", "Yarn (Berry) global package cache", Risk::Safe,
            "Re-downloaded on the next install."),
        locations: &[".yarn/berry/cache"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("nuget-cache", "NuGet packages", ".NET package cache", Risk::Safe,
            "Restored by the next `dotnet restore`."),
        locations: &[".nuget/packages"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("dart-cache", "Dart/Flutter packages", "pub package downloads", Risk::Review,
            "Restored by `flutter pub get`; globally activated tools must be activated again."),
        locations: &[".pub-cache/hosted", ".pub-cache/git"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("maven-repository", "Maven repository", "Maven local repository", Risk::Review,
            "Mostly downloads, but also holds artifacts you installed locally with `mvn install`."),
        locations: &[".m2/repository"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("huggingface-models", "Hugging Face models", "Models downloaded from Hugging Face", Risk::Review,
            "Large and slow to download again. `blobs` is shared and only goes together with the models that use it."),
        locations: &[".cache/huggingface/hub", ".cache/huggingface/xet"],
        old_after_days: None,
        clean: CleanPolicy::Contents,
    },
    Rule {
        category: cat("local-ai-models", "Local AI models", "LM Studio and Ollama models", Risk::Review,
            "Models you picked; remove them in LM Studio or with `ollama rm`."),
        locations: &[".lmstudio/models", ".ollama/models"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
    Rule {
        category: cat("android-emulators", "Android emulators", "Android virtual devices", Risk::Review,
            "Contains emulator data; delete devices in Android Studio's Device Manager."),
        locations: &[".android/avd"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
    Rule {
        category: cat("go-modules", "Go modules", "Go module cache", Risk::Review,
            "Files are read-only; use `go clean -modcache`."),
        locations: &["go/pkg/mod"],
        old_after_days: None,
        clean: CleanPolicy::Never,
    },
    Rule {
        category: cat("conda-packages", "Conda packages", "Conda package cache", Risk::Review,
            "Environments may link into it; use `conda clean --all`."),
        locations: &[".conda/pkgs"],
        old_after_days: None,
        clean: CleanPolicy::Never,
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

/// Folders an app writes to while it runs: `clean` skips items inside them when the app
/// with that bundle id is running. (`~/Library/Caches` is matched by name instead.)
pub const OWNED_BY_APP: &[(&str, &str)] = &[
    ("Library/Application Support/Code", "com.microsoft.VSCode"),
    ("Library/Application Support/Cursor", "com.todesktop.230313mzl4w4u92"),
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
    pub const MYPY_CACHE: Category = cat("project-mypy-cache", "mypy cache", "Type-check results inside projects", Risk::Safe,
        "Recreated by the next mypy run.");

    pub const GRADLE_BUILD: Category = cat("project-gradle-build", "Gradle build/", "Gradle build output", Risk::Safe,
        "Rebuilt on the next Gradle build.");
    pub const FLUTTER_BUILD: Category = cat("project-flutter-build", "Flutter build/", "Flutter build output and tool cache", Risk::Safe,
        "Rebuilt by `flutter run` / `flutter build`.");
    pub const SWIFT_BUILD: Category = cat("project-swift-build", "Swift .build/", "Swift Package Manager build output", Risk::Safe,
        "Rebuilt by `swift build`.");
    pub const WEB_CACHE: Category = cat("project-web-build", "Web framework output", ".nuxt, .output, .svelte-kit, .turbo and .angular folders", Risk::Safe,
        "Rebuilt by the next dev or build run.");
    pub const JS_DIST: Category = cat("project-js-dist", "JavaScript dist/", "dist/ next to a package.json", Risk::Review,
        "Usually build output, but some projects commit it or keep hand-made files there.");
    pub const COCOAPODS: Category = cat("project-cocoapods", "CocoaPods Pods/", "Dependencies installed by CocoaPods", Risk::Review,
        "Restored by `pod install`; some projects commit it.");

    pub const ALL: &[Category] = &[
        NODE_MODULES, RUST_TARGET, NEXT_BUILD, GRADLE_PROJECT, PYTHON_VENV, MYPY_CACHE, GRADLE_BUILD, FLUTTER_BUILD, SWIFT_BUILD,
        WEB_CACHE, JS_DIST, COCOAPODS,
    ];
}

/// macOS services that keep caches open. The user cannot quit them, so a summary of
/// what is in use groups them together.
pub const SYSTEM_PROCESSES: &[&str] = &[
    "NotificationCenter", "UserEventAgent", "akd", "amsaccountsd", "appstoreagent", "assistantd", "bird",
    "chronod", "cloudd", "duetexpertd", "familycircled", "nsurlsessiond", "passd", "remindd", "secd",
    "suggestd", "trustd", "usernoted",
];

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
