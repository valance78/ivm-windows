use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStatus {
    Pass,
    Warn,
    Fail,
    NotTested,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticItem {
    pub name: String,
    pub status: DiagnosticStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub generated_at: String,
    pub items: Vec<DiagnosticItem>,
}

/// Real host metrics sampled from the operating system.
///
/// These values describe the Windows/Linux host that runs iVM. They are never
/// presented as metrics of a remote iOS device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostMetrics {
    pub source: String,
    pub cpu_percent: f32,
    pub used_memory_mb: u64,
    pub total_memory_mb: u64,
    pub sampled_at: String,
}
