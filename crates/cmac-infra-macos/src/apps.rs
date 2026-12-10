use cmac_core::ports::{AppInspector, BundleInfo, OpenFile};
use plist::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Reads app bundles with the `plist` crate (XML and binary), lists running
/// processes with `ps`, open files with `lsof`, and asks Spotlight (`mdls`) when apps were last opened.
pub struct MacAppInspector;

impl AppInspector for MacAppInspector {
    fn read_bundle(&self, app: &Path) -> io::Result<BundleInfo> {
        let value = Value::from_file(app.join("Contents/Info.plist")).map_err(io::Error::other)?;
        let dict = value.as_dictionary().ok_or_else(|| io::Error::other("Info.plist is not a dictionary"))?;
        let text = |key: &str| dict.get(key).and_then(Value::as_string).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let bundle_id = text("CFBundleIdentifier").ok_or_else(|| io::Error::other("Info.plist has no CFBundleIdentifier"))?;
        Ok(BundleInfo {
            bundle_id,
            display_name: text("CFBundleDisplayName").or_else(|| text("CFBundleName")),
            version: text("CFBundleShortVersionString"),
        })
    }

    fn running_executables(&self) -> io::Result<Vec<PathBuf>> {
        let out = Command::new("/bin/ps").args(["-axo", "comm="]).output()?;
        if !out.status.success() {
            return Err(io::Error::other("ps failed"));
        }
        Ok(parse_ps(&String::from_utf8_lossy(&out.stdout)))
    }

    fn open_files(&self) -> io::Result<Vec<OpenFile>> {
        // Only this user's processes; -w hides warnings about unreachable mounts.
        let uid = Command::new("/usr/bin/id").arg("-u").output()?;
        let uid = String::from_utf8_lossy(&uid.stdout).trim().to_string();
        if uid.is_empty() {
            return Err(io::Error::other("cannot read the user id"));
        }
        let out = Command::new("/usr/sbin/lsof").args(["-nPw", "-Fcn", "-u", &uid]).output()?;
        // lsof exits 1 when part of the listing failed; trust it only if it printed files.
        let files = parse_lsof(&String::from_utf8_lossy(&out.stdout));
        if files.is_empty() {
            return Err(io::Error::other(format!("lsof listed no open files ({})", out.status)));
        }
        Ok(files)
    }

    fn last_used(&self, apps: &[PathBuf]) -> Vec<Option<SystemTime>> {
        if apps.is_empty() {
            return Vec::new();
        }
        let out = Command::new("/usr/bin/mdls").args(["-raw", "-name", "kMDItemLastUsedDate"]).args(apps).output();
        match out {
            // One NUL-separated value per path, in order; "(null)" when unknown.
            Ok(o) if o.status.success() => {
                let mut v: Vec<Option<SystemTime>> =
                    String::from_utf8_lossy(&o.stdout).split('\0').map(parse_mdls_date).collect();
                v.resize(apps.len(), None);
                v
            }
            _ => vec![None; apps.len()],
        }
    }
}

fn parse_ps(out: &str) -> Vec<PathBuf> {
    out.lines().map(str::trim).filter(|l| l.starts_with('/')).map(PathBuf::from).collect()
}

/// `lsof -Fcn` prints one field per line: `p<pid>`, then `c<command>`, then `f<fd>`/`n<name>` per file.
fn parse_lsof(out: &str) -> Vec<OpenFile> {
    let mut process = String::new();
    let mut files = Vec::new();
    for line in out.lines() {
        if let Some(c) = line.strip_prefix('c') {
            process = c.to_string();
        } else if let Some(n) = line.strip_prefix('n')
            && n.starts_with('/')
        {
            files.push(OpenFile { process: process.clone(), path: PathBuf::from(n) });
        }
    }
    files
}

/// Parses `2026-11-30 16:11:46 +0000` (what `mdls` prints).
fn parse_mdls_date(s: &str) -> Option<SystemTime> {
    let mut parts = s.split_whitespace();
    let (date, time, tz) = (parts.next()?, parts.next()?, parts.next()?);
    let d: Vec<i64> = date.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let t: Vec<i64> = time.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    if d.len() != 3 || t.len() != 3 || tz.len() != 5 {
        return None;
    }
    let sign = if tz.starts_with('-') { -1 } else { 1 };
    let offset = sign * (tz[1..3].parse::<i64>().ok()? * 3600 + tz[3..5].parse::<i64>().ok()? * 60);
    let secs = days_from_civil(d[0], d[1], d[2]) * 86_400 + t[0] * 3600 + t[1] * 60 + t[2] - offset;
    u64::try_from(secs).ok().map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn bundle(dir: &Path, binary: bool) -> PathBuf {
        let app = dir.join("Test.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert("CFBundleIdentifier".into(), "dev.cmac.test".into());
        d.insert("CFBundleName".into(), "Test".into());
        d.insert("CFBundleShortVersionString".into(), "1.2.3".into());
        let v = Value::Dictionary(d);
        let path = app.join("Contents/Info.plist");
        if binary { v.to_file_binary(&path).unwrap() } else { v.to_file_xml(&path).unwrap() }
        app
    }

    #[test]
    fn reads_xml_and_binary_info_plist() {
        for binary in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let info = MacAppInspector.read_bundle(&bundle(dir.path(), binary)).unwrap();
            assert_eq!(info.bundle_id, "dev.cmac.test");
            assert_eq!(info.display_name.as_deref(), Some("Test"));
            assert_eq!(info.version.as_deref(), Some("1.2.3"));
        }
    }

    #[test]
    fn missing_info_plist_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(MacAppInspector.read_bundle(dir.path()).is_err());
    }

    #[test]
    fn parses_ps_output() {
        let out = "/sbin/launchd\n  /Applications/Notion.app/Contents/MacOS/Notion\n(kernel_task)\n";
        assert_eq!(
            parse_ps(out),
            vec![PathBuf::from("/sbin/launchd"), PathBuf::from("/Applications/Notion.app/Contents/MacOS/Notion")]
        );
    }

    #[test]
    fn parses_mdls_dates() {
        let t = parse_mdls_date("2026-11-30 16:11:46 +0000").unwrap();
        assert_eq!(t.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_796_055_106);
        let shifted = parse_mdls_date("2026-11-30 18:11:46 +0200").unwrap();
        assert_eq!(t, shifted);
        assert_eq!(parse_mdls_date("(null)"), None);
        assert_eq!(parse_mdls_date(""), None);
    }

    #[test]
    fn parses_lsof_names() {
        let out = "p42\ncRaycast\nfcwd\nn/Users/me\nf4\nnlocalhost:443\np43\ncsome helper\nf3\nn/Users/me/Library/Caches/a b/db\n";
        let f = |process: &str, path: &str| OpenFile { process: process.into(), path: path.into() };
        assert_eq!(parse_lsof(out), vec![f("Raycast", "/Users/me"), f("some helper", "/Users/me/Library/Caches/a b/db")]);
    }

    #[test]
    fn open_files_include_this_test_binary() {
        let exe = std::env::current_exe().unwrap();
        let files = MacAppInspector.open_files().unwrap();
        assert!(files.iter().any(|f| f.path == exe || f.path.file_name() == exe.file_name()), "{exe:?} not in lsof output");
    }

    #[test]
    fn running_executables_include_this_test() {
        let exes = MacAppInspector.running_executables().unwrap();
        assert!(!exes.is_empty());
    }
}
