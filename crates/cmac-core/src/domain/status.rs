//! A snapshot of the Mac. A `None` is something that could not be read.

use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disk {
    pub total: u64,
    /// Available blocks reported by `df`, without estimating space macOS may purge.
    pub free: u64,
    /// Capacity Foundation reports for important writes, including purgeable space.
    pub available: Option<u64>,
}

/// A user-visible mounted volume (external SSD, USB drive, secondary disk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeDisk {
    pub name: String,
    pub mount: PathBuf,
    pub disk: Disk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub free_percent: Option<u8>,
    pub swap_used: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    /// Load average over the last 1, 5 and 15 minutes.
    pub averages: [f64; 3],
    pub cores: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub name: String,
    pub cpu_percent: f64,
    pub memory: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    /// As macOS words it: "charging", "discharging", "charged"...
    pub state: String,
}

#[derive(Debug, Clone)]
pub struct StatusReport {
    pub disk: Option<Disk>,
    /// Additional user-visible mounted volumes (external drives, secondary disks).
    pub volumes: Vec<VolumeDisk>,
    pub memory: Option<Memory>,
    pub load: Option<Load>,
    /// Busiest first.
    pub processes: Vec<Process>,
    pub uptime: Option<Duration>,
    /// `None` on a Mac without one.
    pub battery: Option<Battery>,
    /// Size of the `safe` categories `clean` removes, in use or not.
    pub safe_bytes: u64,
    /// `None` when the Trash cannot be read.
    pub trash_bytes: Option<u64>,
}
