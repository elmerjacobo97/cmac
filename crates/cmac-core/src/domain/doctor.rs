#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessStatus {
    Granted,
    Denied,
    Unknown,
}

impl AccessStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            AccessStatus::Granted => "granted",
            AccessStatus::Denied => "denied",
            AccessStatus::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            CheckStatus::Ok => "ok",
            CheckStatus::Warn => "warn",
            CheckStatus::Fail => "fail",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheck {
    pub id: String,
    pub group: &'static str,
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    pub full_disk_access: AccessStatus,
    pub terminal: Option<String>,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn ok(&self) -> bool {
        self.full_disk_access != AccessStatus::Denied
            && !self.checks.iter().any(|c| c.status == CheckStatus::Fail)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolProbe {
    pub name: &'static str,
    pub required: bool,
    pub found: bool,
    pub note: &'static str,
}

#[derive(Debug, Clone)]
pub struct DoctorInput {
    pub terminal: Option<String>,
    pub ignore_file: Result<Option<String>, String>,
    pub config_file: Result<Option<String>, String>,
    pub tools: Vec<ToolProbe>,
}
