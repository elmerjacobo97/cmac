//! Binaries installed with `cargo install`.

use super::*;
use std::path::Path;

pub(super) fn installed(home: &Path) -> io::Result<Option<Vec<Package>>> {
    let bin = std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from).join("bin");
    Ok(output("cargo", &["install", "--list"])?.map(|t| parse(&t, &bin)))
}

/// `name v1.2.3:` (or `name v1.2.3 (source):`) followed by its indented binaries.
fn parse(text: &str, bin: &Path) -> Vec<Package> {
    let mut packages: Vec<Package> = Vec::new();
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) {
            if let Some(p) = packages.last_mut() {
                p.paths.push(bin.join(line.trim()));
            }
            continue;
        }
        let mut words = line.trim_end_matches(':').split_whitespace();
        let Some(name) = words.next() else { continue };
        packages.push(Package {
            name: name.into(),
            version: words.next().map(|v| v.trim_start_matches('v').into()),
            paths: Vec::new(),
            requested: true,
            needs: Vec::new(),
            prefix: None,
        });
    }
    packages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_crates_and_their_binaries() {
        let text = "cmac-cli v0.1.0 (/src/cmac):\n    cmac\nripgrep v14.1.0:\n    rg\n";
        let p = parse(text, Path::new("/b"));
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].version.as_deref(), Some("0.1.0"));
        assert_eq!(p[1].paths, [Path::new("/b/rg")]);
    }
}
