//! `status`.

use cmac_core::domain::StatusReport;
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct StatusOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub disk: Option<DiskDto>,
    pub memory: Option<MemoryDto>,
    pub cpu: Option<CpuDto>,
    pub processes: Vec<ProcessDto>,
    pub uptime_seconds: Option<u64>,
    /// `null` on a Mac without a battery.
    pub battery: Option<BatteryDto>,
    pub safe_bytes: u64,
    pub trash_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct DiskDto {
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct MemoryDto {
    pub total_bytes: u64,
    pub free_percent: Option<u8>,
    pub swap_used_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct CpuDto {
    pub load_averages: [f64; 3],
    pub cores: u32,
}

#[derive(Debug, Serialize)]
pub struct ProcessDto {
    pub name: String,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct BatteryDto {
    pub percent: u8,
    pub state: String,
}

impl StatusOutput {
    pub fn new(r: &StatusReport) -> Self {
        StatusOutput {
            schema_version: SCHEMA_VERSION,
            command: "status",
            disk: r.disk.map(|d| DiskDto { total_bytes: d.total, free_bytes: d.free }),
            memory: r.memory.map(|m| MemoryDto {
                total_bytes: m.total,
                free_percent: m.free_percent,
                swap_used_bytes: m.swap_used,
            }),
            cpu: r.load.map(|l| CpuDto { load_averages: l.averages, cores: l.cores }),
            processes: r
                .processes
                .iter()
                .map(|p| ProcessDto { name: p.name.clone(), cpu_percent: p.cpu_percent, memory_bytes: p.memory })
                .collect(),
            uptime_seconds: r.uptime.map(|u| u.as_secs()),
            battery: r.battery.as_ref().map(|b| BatteryDto { percent: b.percent, state: b.state.clone() }),
            safe_bytes: r.safe_bytes,
            trash_bytes: r.trash_bytes,
        }
    }
}
