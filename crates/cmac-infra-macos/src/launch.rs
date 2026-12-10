use cmac_core::ports::{LaunchInspector, LaunchJob};
use plist::Value;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Reads launchd plists with the `plist` crate and asks `launchctl list` what is loaded.
pub struct MacLaunchInspector;

fn job_from(value: &Value) -> io::Result<LaunchJob> {
    let d = value.as_dictionary().ok_or_else(|| io::Error::other("plist is not a dictionary"))?;
    let text = |k: &str| d.get(k).and_then(Value::as_string).filter(|s| !s.is_empty()).map(String::from);
    let program = text("Program")
        .or_else(|| {
            d.get("ProgramArguments").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_string).map(String::from)
        })
        .or_else(|| text("BundleProgram")) // relative to the app bundle: reported as unknown
        .map(PathBuf::from);
    let keep_alive = match d.get("KeepAlive") {
        Some(Value::Boolean(b)) => *b,
        Some(Value::Dictionary(_)) => true,
        _ => false,
    };
    Ok(LaunchJob {
        label: text("Label"),
        program,
        run_at_load: d.get("RunAtLoad").and_then(Value::as_boolean).unwrap_or(false),
        keep_alive,
    })
}

fn parse_launchctl_list(out: &str) -> HashSet<String> {
    out.lines()
        .skip(1) // header: PID Status Label
        .filter_map(|l| l.split('\t').nth(2).map(str::trim).filter(|s| !s.is_empty()).map(String::from))
        .collect()
}

impl LaunchInspector for MacLaunchInspector {
    fn read_job(&self, plist: &Path) -> io::Result<LaunchJob> {
        job_from(&Value::from_file(plist).map_err(io::Error::other)?)
    }

    fn loaded_labels(&self) -> io::Result<HashSet<String>> {
        let out = Command::new("/bin/launchctl").arg("list").output()?;
        if !out.status.success() {
            return Err(io::Error::other("launchctl list failed"));
        }
        Ok(parse_launchctl_list(&String::from_utf8_lossy(&out.stdout)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, d: plist::Dictionary) -> PathBuf {
        let p = dir.join(name);
        Value::Dictionary(d).to_file_xml(&p).unwrap();
        p
    }

    #[test]
    fn reads_program_or_arguments_and_flags() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = plist::Dictionary::new();
        a.insert("Label".into(), "x.a".into());
        a.insert("Program".into(), "/bin/a".into());
        a.insert("RunAtLoad".into(), true.into());
        let mut b = plist::Dictionary::new();
        b.insert("Label".into(), "x.b".into());
        b.insert("ProgramArguments".into(), Value::Array(vec!["/bin/b".into(), "--flag".into()]));
        b.insert("KeepAlive".into(), Value::Dictionary(plist::Dictionary::new()));
        let ja = MacLaunchInspector.read_job(&write(dir.path(), "a.plist", a)).unwrap();
        let jb = MacLaunchInspector.read_job(&write(dir.path(), "b.plist", b)).unwrap();
        assert_eq!(ja, LaunchJob { label: Some("x.a".into()), program: Some("/bin/a".into()), run_at_load: true, keep_alive: false });
        assert_eq!(jb.program, Some(PathBuf::from("/bin/b")));
        assert!(jb.keep_alive);
        let empty = MacLaunchInspector.read_job(&write(dir.path(), "e.plist", plist::Dictionary::new())).unwrap();
        assert_eq!(empty, LaunchJob::default());
        std::fs::write(dir.path().join("bad.plist"), "nope").unwrap();
        assert!(MacLaunchInspector.read_job(&dir.path().join("bad.plist")).is_err());
    }

    #[test]
    fn parses_launchctl_list() {
        let out = "PID\tStatus\tLabel\n865\t0\tcom.github.facebook.watchman\n-\t0\tcom.apple.x\n";
        let s = parse_launchctl_list(out);
        assert!(s.contains("com.github.facebook.watchman") && s.contains("com.apple.x"));
        assert_eq!(s.len(), 2);
    }
}
