//! `doctor`.

use cmac_core::domain::{DoctorCheck, DoctorReport};
use serde::Serialize;

use super::*;

#[derive(Debug, Serialize)]
pub struct DoctorOutput {
    pub schema_version: u32,
    pub command: &'static str,
    pub ok: bool,
    pub full_disk_access: &'static str,
    pub terminal: Option<String>,
    pub checks: Vec<DoctorCheckDto>,
}

#[derive(Debug, Serialize)]
pub struct DoctorCheckDto {
    pub id: String,
    pub group: &'static str,
    pub label: String,
    pub status: &'static str,
    pub detail: String,
    pub hint: Option<String>,
}

impl From<&DoctorCheck> for DoctorCheckDto {
    fn from(c: &DoctorCheck) -> Self {
        Self {
            id: c.id.clone(),
            group: c.group,
            label: c.label.clone(),
            status: c.status.as_str(),
            detail: c.detail.clone(),
            hint: c.hint.clone(),
        }
    }
}

impl From<&DoctorReport> for DoctorOutput {
    fn from(r: &DoctorReport) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: "doctor",
            ok: r.ok(),
            full_disk_access: r.full_disk_access.as_str(),
            terminal: r.terminal.clone(),
            checks: r.checks.iter().map(DoctorCheckDto::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmac_core::domain::{AccessStatus, CheckStatus};

    #[test]
    fn serializes_doctor_output() {
        let report = DoctorReport {
            full_disk_access: AccessStatus::Denied,
            terminal: Some("iTerm2".into()),
            checks: vec![DoctorCheck {
                id: "fda-trash".into(),
                group: "permissions",
                label: "Trash".into(),
                status: CheckStatus::Fail,
                detail: "permission denied".into(),
                hint: Some("Grant access".into()),
            }],
        };
        let out = DoctorOutput::from(&report);
        assert_eq!(out.schema_version, SCHEMA_VERSION);
        assert_eq!(out.command, "doctor");
        assert!(!out.ok);
        assert_eq!(out.full_disk_access, "denied");
        assert_eq!(out.checks[0].status, "fail");
    }
}
