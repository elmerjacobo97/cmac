//! Other programs' own cleanups. No shell; previews change nothing.

use cmac_core::ports::{Maintenance, Preview};
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub struct MacMaintenance;

impl Maintenance for MacMaintenance {
    fn preview(&self, task: &str) -> io::Result<Preview> {
        match task {
            "docker-build-cache" => docker(|| {
                local_builder()?;
                reclaimable("Build Cache")
            }),
            "docker-dangling-images" => docker(|| {
                let sizes = ask("docker", &["image", "ls", "--filter", "dangling=true", "--format", "{{.Size}}"])?;
                let count = sizes.lines().count();
                Ok(pending(count > 0, sizes.lines().filter_map(parse_size).sum()))
            }),
            "docker-unused-images" => docker(|| reclaimable("Images")),
            "pnpm-store" => installed("pnpm", || {
                let store = PathBuf::from(ask("pnpm", &["store", "path"])?.trim());
                dirs_preview([store])
            }),
            "go-modules" => installed("go", || dirs_preview([PathBuf::from(ask("go", &["env", "GOMODCACHE"])?.trim())])),
            "conda-packages" => installed("conda", || {
                let out = ask("conda", &["info", "--json"])?;
                let info: serde_json::Value = serde_json::from_str(&out)
                    .map_err(|e| io::Error::other(format!("unexpected `conda info` output: {e}")))?;
                let dirs = info["pkgs_dirs"].as_array().ok_or_else(|| io::Error::other("unexpected `conda info` output"))?
                    .iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect::<Vec<_>>();
                dirs_preview(dirs)
            }),
            "uv-cache" => installed("uv", || dirs_preview([PathBuf::from(ask("uv", &["cache", "dir"])?.trim())])),
            "npm-cache" => installed("npm", || dirs_preview([PathBuf::from(ask("npm", &["config", "get", "cache"])?.trim())])),
            "simulators" => installed("xcrun", || {
                // Without Xcode there is no `simctl`.
                let Ok(list) = ask("xcrun", &["simctl", "list", "devices", "unavailable", "-j"]) else {
                    return Ok(Preview::Missing);
                };
                Ok(pending(count_devices(&list)? > 0, 0))
            }),
            "homebrew" => installed("brew", || Ok(parse_brew(&ask("brew", &["cleanup", "-n"])?))),
            "brew-autoremove" => installed("brew", || Ok(parse_autoremove(&ask("brew", &["autoremove", "--dry-run"])?))),
            "time-machine-snapshots" => installed("tmutil", || {
                Ok(pending(count_snapshots(&ask("tmutil", &["listlocalsnapshots", "/"])?) > 0, 0))
            }),
            _ => Err(io::Error::other("unknown task")),
        }
    }

    fn run(&self, command: &[&str]) -> io::Result<()> {
        let [program, args @ ..] = command else { return Err(io::Error::other("empty command")) };
        // The same checks as the preview: never prune another machine.
        if *program == "docker" {
            local_docker()?;
            if args.first() == Some(&"builder") {
                local_builder()?;
            }
        }
        ask(program, args).map(drop)
    }
}

fn pending(any: bool, bytes: u64) -> Preview {
    match any {
        true => Preview::Pending { bytes, locations: Vec::new() },
        false => Preview::Nothing,
    }
}

fn dirs_preview(dirs: impl IntoIterator<Item = PathBuf>) -> io::Result<Preview> {
    let mut locations = Vec::new();
    for path in dirs {
        match std::fs::read_dir(&path) {
            Ok(mut entries) => {
                if entries.next().transpose()?.is_some() {
                    locations.push(path);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(match locations.is_empty() {
        true => Preview::Nothing,
        false => Preview::Pending { bytes: 0, locations },
    })
}

/// `Missing` when the program is not on the `PATH`.
fn installed(program: &str, then: impl FnOnce() -> io::Result<Preview>) -> io::Result<Preview> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    match std::env::split_paths(&path).any(|dir| dir.join(program).is_file()) {
        true => then(),
        false => Ok(Preview::Missing),
    }
}

fn docker(then: impl FnOnce() -> io::Result<Preview>) -> io::Result<Preview> {
    installed("docker", || {
        local_docker()?;
        then()
    })
}

/// A Docker context or `DOCKER_HOST` may point at a server. Only this Mac is pruned.
fn local_docker() -> io::Result<()> {
    let host = match std::env::var("DOCKER_HOST") {
        Ok(host) if !host.is_empty() => host,
        _ => ask("docker", &["context", "inspect", "--format", "{{.Endpoints.docker.Host}}"])?,
    };
    match host.trim() {
        host if host.starts_with("unix://") => Ok(()),
        host => Err(io::Error::other(format!("Docker points to another machine ({host})"))),
    }
}

/// Same for the builder `docker builder prune` would use. Without buildx it is the daemon.
fn local_builder() -> io::Result<()> {
    let Ok(builder) = ask("docker", &["buildx", "inspect"]) else { return Ok(()) };
    match builder_driver(&builder) {
        Some("docker" | "docker-container") => Ok(()),
        driver => Err(io::Error::other(format!(
            "the current Docker builder is not local ({})",
            driver.unwrap_or("unknown driver")
        ))),
    }
}

fn builder_driver(inspect: &str) -> Option<&str> {
    inspect.lines().find_map(|l| l.strip_prefix("Driver:")).map(str::trim)
}

fn ask(program: &str, args: &[&str]) -> io::Result<String> {
    let mut command = Command::new(program);
    command.args(args)
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null());
    if program == "brew" && args.first() == Some(&"autoremove") {
        command.env_remove("HOMEBREW_NO_AUTOREMOVE");
    } else {
        command.env("HOMEBREW_NO_AUTOREMOVE", "1");
    }
    let out = command.output()?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    let why = why.lines().find(|l| !l.trim().is_empty()).unwrap_or("no message");
    Err(io::Error::other(format!("`{program} {}` failed: {why}", args.join(" "))))
}

/// The reclaimable size of one row of `docker system df`.
fn reclaimable(kind: &str) -> io::Result<Preview> {
    let rows = ask("docker", &["system", "df", "--format", "{{json .}}"])?;
    let bytes = parse_df_row(&rows, kind).ok_or_else(|| io::Error::other("unexpected `docker system df` output"))?;
    Ok(pending(bytes > 0, bytes))
}

fn parse_df_row(rows: &str, kind: &str) -> Option<u64> {
    rows.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|row| row["Type"] == kind)
        .and_then(|row| parse_size(row["Reclaimable"].as_str()?))
}

/// "3.866GB (52%)", "139.3kB", "0B".
fn parse_size(text: &str) -> Option<u64> {
    let word = text.split_whitespace().next()?;
    let unit = word.find(|c: char| c.is_ascii_alphabetic())?;
    let scale = match &word[unit..] {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((word[..unit].parse::<f64>().ok()? * scale) as u64)
}

fn count_devices(list: &str) -> io::Result<usize> {
    let value: serde_json::Value =
        serde_json::from_str(list).map_err(|e| io::Error::other(format!("unexpected output: {e}")))?;
    let runtimes = value["devices"].as_object().ok_or_else(|| io::Error::other("unexpected `simctl` output"))?;
    Ok(runtimes.values().filter_map(|d| d.as_array()).map(Vec::len).sum())
}

/// `brew cleanup -n`: "Would remove: ..." lines and, when files have a size, a total.
fn parse_brew(out: &str) -> Preview {
    let total = out
        .lines()
        .find_map(|l| l.split_once("free approximately ")?.1.split_whitespace().next())
        .and_then(parse_size);
    pending(out.lines().any(|l| l.starts_with("Would remove")), total.unwrap_or(0))
}

fn parse_autoremove(out: &str) -> Preview {
    pending(
        out.lines().any(|line| {
            let line = line.trim_start().trim_start_matches("==> ");
            line.starts_with("Would autoremove") || line.starts_with("Would uninstall")
        }),
        0,
    )
}

fn count_snapshots(out: &str) -> usize {
    out.lines().filter(|line| line.trim().starts_with("com.apple.TimeMachine.")).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_programs_print() {
        let rows = "{\"Reclaimable\":\"3.866GB (52%)\",\"Type\":\"Images\"}\n{\"Reclaimable\":\"0B\",\"Type\":\"Build Cache\"}";
        assert_eq!(parse_df_row(rows, "Images"), Some(3_866_000_000));
        assert_eq!(parse_df_row(rows, "Build Cache"), Some(0));
        assert_eq!(builder_driver("Name:   desktop-linux\nDriver: docker\n"), Some("docker"));
        assert_eq!(count_devices(r#"{"devices":{"a":[],"b":[{},{}]}}"#).unwrap(), 2);
        let out = "Would remove: /x (1MB)\n==> This operation would free approximately 1.5MB of disk space.";
        assert_eq!(parse_brew(out), pending(true, 1_500_000));
        assert_eq!(parse_brew(""), Preview::Nothing);
        assert_eq!(parse_autoremove("==> Would autoremove 1 unneeded formula:\nfoo\n"), pending(true, 0));
        assert_eq!(parse_autoremove("==> Would autoremove 2 unneeded formulae:\nfoo\nbar\n"), pending(true, 0));
        assert_eq!(parse_autoremove("Would uninstall (because it is unused):\nfoo\n"), pending(true, 0));
        assert_eq!(parse_autoremove(""), Preview::Nothing);
        assert_eq!(parse_autoremove("Nothing to autoremove\n"), Preview::Nothing);
        assert_eq!(count_snapshots("Snapshots for disk /:\n"), 0);
        assert_eq!(
            count_snapshots(
                "Snapshots for disk /:\n  com.apple.TimeMachine.2026-12-12-000000.local\ncom.apple.TimeMachine.2026-12-12-010000.local\n"
            ),
            2
        );
    }

    #[test]
    fn dirs_preview_ignores_empty_and_missing_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty");
        let missing = dir.path().join("missing");
        let populated_a = dir.path().join("populated-a");
        let populated_b = dir.path().join("populated-b");
        std::fs::create_dir(&empty).unwrap();
        std::fs::create_dir(&populated_a).unwrap();
        std::fs::create_dir(&populated_b).unwrap();

        assert_eq!(dirs_preview([empty.clone(), missing.clone()]).unwrap(), Preview::Nothing);

        std::fs::write(populated_a.join("item"), b"x").unwrap();
        std::fs::write(populated_b.join("item"), b"y").unwrap();
        assert_eq!(
            dirs_preview([empty, missing, populated_a.clone(), populated_b.clone()]).unwrap(),
            Preview::Pending { bytes: 0, locations: vec![populated_a, populated_b] }
        );
    }
}
