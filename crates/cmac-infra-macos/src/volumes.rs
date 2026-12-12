use objc2_foundation::{NSArray, NSNumber, NSString, NSURL};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub mount: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// The volumes holding `paths`, each listed once, with their free space (`df`).
/// Best effort: empty when it cannot be measured.
pub fn volumes_of<P: AsRef<Path>>(paths: &[P]) -> Vec<Volume> {
    if paths.is_empty() {
        return Vec::new();
    }
    // `df` still prints the other lines when one path is gone, so the exit code is ignored.
    let Ok(out) = Command::new("/bin/df").arg("-kP").args(paths.iter().map(AsRef::as_ref)).output() else {
        return Vec::new();
    };
    parse_df(&String::from_utf8_lossy(&out.stdout))
}

/// Capacity macOS can make available for important writes, including purgeable data.
pub fn available_capacity(path: &Path) -> Option<u64> {
    let path = NSString::from_str(path.to_str()?);
    let url = NSURL::fileURLWithPath(&path);
    let key = NSString::from_str("NSURLVolumeAvailableCapacityForImportantUsageKey");
    let keys = NSArray::from_slice(&[&*key]);
    let values = url.resourceValuesForKeys_error(&keys).ok()?;
    let number = values.objectForKey(&key)?;
    u64::try_from(number.downcast::<NSNumber>().ok()?.longLongValue()).ok()
}

/// `df -kP` columns: filesystem, blocks, used, available, capacity%, mount.
/// Filesystem and mount names may contain spaces, so the capacity column is the anchor.
fn parse_df(out: &str) -> Vec<Volume> {
    let mut volumes: Vec<Volume> = Vec::new();
    for line in out.lines().skip(1) {
        let Some((before, mount)) = line.split_once("% ") else { continue };
        let fields: Vec<&str> = before.split_whitespace().collect();
        let Some(kb) = fields.len().checked_sub(2).and_then(|i| fields[i].parse::<u64>().ok()) else { continue };
        let total = fields.len().checked_sub(4).and_then(|i| fields[i].parse::<u64>().ok()).unwrap_or(0);
        let mount = mount.trim_start().to_string();
        if !volumes.iter().any(|v| v.mount == mount) {
            volumes.push(Volume { mount, free_bytes: kb * 1024, total_bytes: total * 1024 });
        }
    }
    volumes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_with_spaces_and_lists_each_volume_once() {
        let out = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                   /dev/disk3s1 100 60 40 60% /System/Volumes/Data\n\
                   map auto home 10 0 7 0% /Volumes/My Disk\n\
                   /dev/disk3s1 100 60 40 60% /System/Volumes/Data\n";
        let v = |mount: &str, kb: u64, total: u64| Volume { mount: mount.into(), free_bytes: kb * 1024, total_bytes: total * 1024 };
        assert_eq!(parse_df(out), vec![v("/System/Volumes/Data", 40, 100), v("/Volumes/My Disk", 7, 10)]);
    }

    #[test]
    fn measures_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(volumes_of(&[dir.path()])[0].free_bytes > 0);
        assert!(available_capacity(dir.path()).is_some_and(|bytes| bytes > 0));
    }
}
