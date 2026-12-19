use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::capability::{Capabilities, Capability};
use crate::device::{Device, DeviceState, RuntimeKind};
use crate::error::{IvmError, IvmResult};

/// Helper used by default trait methods and by backends for missing features.
pub fn unsupported<T>(capability: Capability) -> IvmResult<T> {
    Err(IvmError::UnsupportedCapability(capability))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteDevice {
    pub udid: String,
    pub name: String,
    pub state: String,
    pub runtime_identifier: String,
    pub device_type_identifier: Option<String>,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRuntime {
    pub identifier: String,
    pub name: String,
    pub version: String,
    pub build: Option<String>,
    pub platform: String,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeInfo {
    pub kind: RuntimeKind,
    pub name: String,
    pub description: String,
    pub available: bool,
    pub runtime_version: Option<String>,
    pub reason: Option<String>,
    pub transport: String,
    pub capabilities: Capabilities,
}

/// Metrics reported by a backend. Every metrics value names its source.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceMetrics {
    pub source: String,
    pub cpu_percent: Option<f32>,
    pub memory_mb: Option<u64>,
    pub gpu: Option<String>,
    pub fps: Option<f32>,
    pub latency_ms: Option<f64>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    Tap { x: f64, y: f64 },
    Swipe { x1: f64, y1: f64, x2: f64, y2: f64, duration_ms: u64 },
    LongPress { x: f64, y: f64, duration_ms: u64 },
    Text { text: String },
    Key { key: String },
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotKind {
    /// Complete VM state including CPU and RAM. Only reported by backends
    /// that really save that state.
    VmState,
    /// Copy of persistent device data while the device is stopped.
    DataCopy,
    /// JSON export of the device configuration. Never a VM snapshot.
    ConfigExport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub id: String,
    pub device_id: String,
    pub name: String,
    pub description: String,
    pub kind: SnapshotKind,
    /// Path relative to the iVM data directory.
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    pub runtime_snapshot_id: String,
    pub name: String,
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub device_id: Option<String>,
    pub action: String,
    pub detail: String,
    pub created_at: String,
}

/// Unified runtime interface. Backends implement only what they can really do
/// and declare the same operations through [`RuntimeBackend::info`].
///
/// Unsupported calls return [`IvmError::UnsupportedCapability`].
pub trait RuntimeBackend: Send + Sync {
    fn info(&self) -> RuntimeInfo;

    fn capabilities(&self) -> Capabilities {
        self.info().capabilities
    }

    /// Checks connectivity/authentication for remote backends.
    fn probe(&self) -> IvmResult<()> {
        Ok(())
    }

    fn list_runtimes(&self) -> IvmResult<Vec<RemoteRuntime>> {
        unsupported(Capability::ListRuntimes)
    }

    fn list_remote_devices(&self) -> IvmResult<Vec<RemoteDevice>> {
        unsupported(Capability::ListRuntimeDevices)
    }

    fn validate_configuration(&self, _device: &Device) -> IvmResult<Vec<String>> {
        Ok(Vec::new())
    }

    /// Creates runtime-side state. Returns the runtime-owned reference.
    fn create_device(&self, _device: &Device) -> IvmResult<Option<String>> {
        unsupported(Capability::CreateDevice)
    }

    fn delete_device(&self, _runtime_ref: &str) -> IvmResult<()> {
        unsupported(Capability::DeleteDevice)
    }

    fn start_device(&self, _runtime_ref: &str) -> IvmResult<()> {
        unsupported(Capability::StartDevice)
    }

    fn stop_device(&self, _runtime_ref: &str) -> IvmResult<()> {
        unsupported(Capability::StopDevice)
    }

    fn restart_device(&self, _runtime_ref: &str) -> IvmResult<()> {
        unsupported(Capability::RestartDevice)
    }

    fn cold_boot_device(&self, _runtime_ref: &str) -> IvmResult<()> {
        unsupported(Capability::ColdBoot)
    }

    fn reset_data(&self, _runtime_ref: &str) -> IvmResult<()> {
        unsupported(Capability::ResetData)
    }

    fn get_device_state(&self, _runtime_ref: &str) -> IvmResult<DeviceState> {
        unsupported(Capability::StartDevice)
    }

    fn install_application(
        &self,
        _runtime_ref: &str,
        _package_path: &Path,
        _bundle_id: &str,
    ) -> IvmResult<()> {
        unsupported(Capability::InstallApplication)
    }

    fn uninstall_application(&self, _runtime_ref: &str, _bundle_id: &str) -> IvmResult<()> {
        unsupported(Capability::UninstallApplication)
    }

    fn list_applications(&self, _runtime_ref: &str) -> IvmResult<Vec<crate::device::InstalledApp>> {
        unsupported(Capability::ListApplications)
    }

    fn launch_application(&self, _runtime_ref: &str, _bundle_id: &str) -> IvmResult<()> {
        unsupported(Capability::LaunchApplication)
    }

    fn terminate_application(&self, _runtime_ref: &str, _bundle_id: &str) -> IvmResult<()> {
        unsupported(Capability::TerminateApplication)
    }

    fn capture_screenshot(&self, _runtime_ref: &str) -> IvmResult<Vec<u8>> {
        unsupported(Capability::Screenshot)
    }

    fn send_input(&self, _runtime_ref: &str, _event: &InputEvent) -> IvmResult<()> {
        unsupported(Capability::SendInput)
    }

    fn rotate_display(&self, _runtime_ref: &str, _orientation: &str) -> IvmResult<()> {
        unsupported(Capability::RotateDisplay)
    }

    fn get_logs(&self, _runtime_ref: &str, _limit: usize) -> IvmResult<Vec<String>> {
        unsupported(Capability::Logs)
    }

    fn get_metrics(&self, _runtime_ref: &str) -> IvmResult<DeviceMetrics> {
        unsupported(Capability::Metrics)
    }

    fn create_snapshot(
        &self,
        _runtime_ref: &str,
        _name: &str,
        _description: &str,
    ) -> IvmResult<RuntimeSnapshot> {
        unsupported(Capability::CreateSnapshot)
    }

    fn restore_snapshot(&self, _runtime_ref: &str, _snapshot_id: &str) -> IvmResult<()> {
        unsupported(Capability::RestoreSnapshot)
    }

    fn delete_snapshot(&self, _runtime_ref: &str, _snapshot_id: &str) -> IvmResult<()> {
        unsupported(Capability::DeleteSnapshot)
    }
}
