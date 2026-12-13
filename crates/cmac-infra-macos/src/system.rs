//! The machine, asked through the system's own commands. Nothing is changed.

use cmac_core::domain::{Battery, Disk, Load, Memory, Process, VolumeDisk};
use cmac_core::ports::SystemInspector;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::volumes::{available_capacity, mounted_volumes, volumes_of};

pub struct MacSystem;

impl SystemInspector for MacSystem {
    fn disk(&self, path: &Path) -> Option<Disk> {
        volumes_of(&[path]).first().map(|v| Disk {
            total: v.total_bytes,
            free: v.free_bytes,
            available: available_capacity(path),
        })
    }

    fn volumes(&self) -> Vec<VolumeDisk> {
        mounted_volumes()
            .into_iter()
            .map(|v| {
                let mount = PathBuf::from(&v.mount);
                let name = mount
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| v.mount.clone());
                let available = available_capacity(&mount);
                VolumeDisk {
                    name,
                    mount,
                    disk: Disk { total: v.total_bytes, free: v.free_bytes, available },
                }
            })
            .collect()
    }

    fn memory(&self) -> Option<Memory> {
        let total = sysctl("hw.memsize")?.parse().ok()?;
        Some(Memory {
            total,
            free_percent: run("/usr/bin/memory_pressure", &["-Q"]).and_then(|o| parse_free(&o)),
            swap_used: sysctl("vm.swapusage").and_then(|o| parse_swap(&o)),
        })
    }

    fn load(&self) -> Option<Load> {
        let averages = parse_load(&sysctl("vm.loadavg")?)?;
        Some(Load { averages, cores: sysctl("hw.ncpu")?.parse().ok()? })
    }

    fn processes(&self, limit: usize) -> Vec<Process> {
        let Some(out) = run("/bin/ps", &["-Aceo", "pcpu=,rss=,comm=", "-r"]) else { return Vec::new() };
        out.lines()
            .filter_map(parse_process)
            .filter(|p| p.name != "ps" && p.name != "cmac")
            .take(limit)
            .collect()
    }

    fn uptime(&self) -> Option<Duration> {
        let booted = parse_boot(&sysctl("kern.boottime")?)?;
        SystemTime::now().duration_since(UNIX_EPOCH + Duration::from_secs(booted)).ok()
    }

    fn battery(&self) -> Option<Battery> {
        parse_battery(&run("/usr/bin/pmset", &["-g", "batt"])?)
    }
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).env("LC_ALL", "C").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn sysctl(name: &str) -> Option<String> {
    run("/usr/sbin/sysctl", &["-n", name])
}

/// "System-wide memory free percentage: 41%"
fn parse_free(out: &str) -> Option<u8> {
    out.split_once("free percentage:")?.1.trim().trim_end_matches('%').parse().ok()
}

/// "total = 5120.00M  used = 3607.62M  free = 1512.38M  (encrypted)"
fn parse_swap(out: &str) -> Option<u64> {
    let used = out.split_once("used = ")?.1.split_whitespace().next()?;
    let megabytes: f64 = used.strip_suffix('M')?.parse().ok()?;
    Some((megabytes * 1024.0 * 1024.0) as u64)
}

/// "{ 3.29 2.96 2.90 }"
fn parse_load(out: &str) -> Option<[f64; 3]> {
    let mut n = out.split_whitespace().filter_map(|w| w.parse::<f64>().ok());
    Some([n.next()?, n.next()?, n.next()?])
}

/// "{ sec = 1796651426, usec = 937799 } Mon Dec  7 ..."
fn parse_boot(out: &str) -> Option<u64> {
    out.split_once("sec = ")?.1.split(',').next()?.trim().parse().ok()
}

/// "41.2  59792 WindowServer": percent, resident KB, name (which may hold spaces).
fn parse_process(line: &str) -> Option<Process> {
    let (cpu, rest) = line.trim_start().split_once(char::is_whitespace)?;
    let (rss, name) = rest.trim_start().split_once(char::is_whitespace)?;
    Some(Process {
        name: name.trim().to_string(),
        cpu_percent: cpu.parse().ok()?,
        memory: rss.parse::<u64>().ok()? * 1024,
    })
}

/// " -InternalBattery-0 (id=123)\t82%; discharging; 3:12 remaining present: true"
fn parse_battery(out: &str) -> Option<Battery> {
    let line = out.lines().find(|l| l.contains("InternalBattery"))?;
    let (before, after) = line.split_once("%;")?;
    let percent = before.split_whitespace().last()?.parse().ok()?;
    Some(Battery { percent, state: after.split(';').next()?.trim().to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_system_prints() {
        assert_eq!(parse_free("System-wide memory free percentage: 41%"), Some(41));
        assert_eq!(parse_swap("total = 2.00M  used = 1.00M  free = 1.00M"), Some(1024 * 1024));
        assert_eq!(parse_load("{ 3.29 2.96 2.90 }"), Some([3.29, 2.96, 2.90]));
        assert_eq!(parse_boot("{ sec = 17, usec = 9 } Mon Dec  7"), Some(17));
        let p = parse_process(" 15.2 651056 Orca Helper (Renderer)").unwrap();
        assert_eq!((p.name.as_str(), p.memory), ("Orca Helper (Renderer)", 651056 * 1024));
        let battery = parse_battery("Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t82%; discharging; 3:12 remaining");
        assert_eq!(battery, Some(Battery { percent: 82, state: "discharging".into() }));
        assert_eq!(parse_battery("Now drawing from 'AC Power'"), None);
    }

    #[test]
    fn reads_this_machine() {
        assert!(MacSystem.memory().is_some() && MacSystem.load().is_some() && MacSystem.uptime().is_some());
    }
}
