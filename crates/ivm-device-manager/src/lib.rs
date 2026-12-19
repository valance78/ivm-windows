//! Device management layer.
//!
//! This crate is the single owner of iVM's runtime, storage and package
//! orchestration. The desktop application and the CLI use it directly.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use chrono::Utc;
use ivm_core::{
    Capability, Device, DeviceCategory, DeviceState, DiagnosticItem, DiagnosticReport,
    DiagnosticStatus, IvmError, IvmResult, OsCatalogEntry, RuntimeBackend, RuntimeInfo,
    RuntimeKind, SnapshotKind, SnapshotRecord,
};
use ivm_packages::{check_compatibility, inspect, CompatibilityReport, PackageInfo};
use ivm_platform_windows::{
    available_space, collect_diagnostics, create_desktop_shortcut, default_data_dir, host_metrics,
    open_in_file_manager, SecretStore, tcp_reachable,
};
use ivm_runtime::{RemoteConfig, RemoteXcodeBackend, validate_base_url};
use ivm_storage::{MIGRATIONS, SCHEMA_VERSION, Storage, StoredConnection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;


#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: String,
    pub theme: String,
    pub ui_scale: f64,
    pub keep_devices_in_background: bool,
    pub global_hotkeys: bool,
    pub confirm_on_quit: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme: "dark".into(),
            ui_scale: 1.0,
            keep_devices_in_background: true,
            global_hotkeys: false,
            confirm_on_quit: true,
        }
    }
}

impl AppSettings {
    pub fn validate(&self) -> IvmResult<()> {
        if !["system", "ru", "en"].contains(&self.language.as_str()) {
            return Err(IvmError::InvalidConfiguration("unknown language".into()));
        }
        if !["dark", "light", "system"].contains(&self.theme.as_str()) {
            return Err(IvmError::InvalidConfiguration("unknown theme".into()));
        }
        if !(0.8..=1.5).contains(&self.ui_scale) {
            return Err(IvmError::InvalidConfiguration(
                "ui_scale must be between 0.8 and 1.5".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotResult {
    pub device_id: String,
    pub path: Option<String>,
    pub png_base64: String,
    pub captured_at: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogsResult {
    pub source: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceWindowMetrics {
    pub host: ivm_core::HostMetrics,
    pub device: Option<ivm_core::DeviceMetrics>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeListView {
    pub info: RuntimeInfo,
    pub runtimes: Vec<ivm_core::RemoteRuntime>,
    pub remote_devices: Vec<ivm_core::RemoteDevice>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub configured: bool,
    pub connected: bool,
    pub url: Option<String>,
    pub host_name: Option<String>,
    pub xcode_version: Option<String>,
    pub macos_version: Option<String>,
    pub companion_version: Option<String>,
    pub client_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectionResult {
    pub package: PackageInfo,
    pub compatibility: Vec<CompatibilityReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallResult {
    pub device_id: String,
    pub package: PackageInfo,
    pub compatibility: CompatibilityReport,
    pub installed_at: String,
    pub message: String,
}

pub struct DeviceManager {
    data_dir: PathBuf,
    storage: Storage,
    remote: Arc<RemoteXcodeBackend>,
    backends: BTreeMap<RuntimeKind, Arc<dyn RuntimeBackend>>,
    secrets: SecretStore,
}

impl DeviceManager {
    pub fn new(data_dir: Option<PathBuf>) -> IvmResult<Self> {
        let data_dir = data_dir.unwrap_or_else(default_data_dir);
        let storage = Storage::open(&data_dir)?;
        let remote = Arc::new(RemoteXcodeBackend::new());
        let legacy = Arc::new(ivm_runtime::LegacyHleBackend::new(&data_dir));
        let physical = Arc::new(ivm_runtime::UnavailableBackend::physical_device());
        let local = Arc::new(ivm_runtime::UnavailableBackend::local_compatibility());

        // Restore the remote companion connection, including its token, from the
        // OS secret store. The database never stores the token.
        if let Some(connection) = storage.get_connection("remote-xcode")? {
            let secrets = SecretStore::new(&data_dir);
            if let Some(token) = secrets.get("remote-xcode-token")? {
                let client_id = secrets.get("remote-xcode-client-id")?;
                remote.set_config(Some(RemoteConfig {
                    base_url: connection.url,
                    token,
                    client_id,
                }));
            }
        }

        let mut backends: BTreeMap<RuntimeKind, Arc<dyn RuntimeBackend>> = BTreeMap::new();
        backends.insert(RuntimeKind::RemoteXcode, remote.clone());
        backends.insert(RuntimeKind::LegacyHle, legacy.clone());
        backends.insert(RuntimeKind::PhysicalDevice, physical.clone());
        backends.insert(RuntimeKind::LocalCompatibility, local.clone());

        let manager = Self {
            data_dir: data_dir.clone(),
            storage,
            remote,
            backends,
            secrets: SecretStore::new(&data_dir),
        };
        manager.reconcile_device_states();
        Ok(manager)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    pub fn backend(&self, kind: RuntimeKind) -> Arc<dyn RuntimeBackend> {
        self.backends
            .get(&kind)
            .cloned()
            .expect("runtime backend is always registered")
    }

    pub fn runtime_infos(&self) -> Vec<RuntimeInfo> {
        RuntimeKind::ALL
            .iter()
            .map(|kind| self.backend(*kind).info())
            .collect()
    }

    pub fn runtime_views(&self) -> Vec<RuntimeListView> {
        RuntimeKind::ALL
            .iter()
            .map(|kind| {
                let backend = self.backend(*kind);
                let info = backend.info();
                let mut runtimes = Vec::new();
                let mut devices = Vec::new();
                let mut error = None;
                if info.available && info.capabilities.supports(Capability::ListRuntimes) {
                    match backend.list_runtimes() {
                        Ok(list) => runtimes = list,
                        Err(err) => error = Some(err.to_string()),
                    }
                }
                if info.available && info.capabilities.supports(Capability::ListRuntimeDevices) {
                    match backend.list_remote_devices() {
                        Ok(list) => devices = list,
                        Err(err) => {
                            if error.is_none() {
                                error = Some(err.to_string());
                            }
                        }
                    }
                }
                RuntimeListView {
                    info,
                    runtimes,
                    remote_devices: devices,
                    error,
                }
            })
            .collect()
    }

    pub fn profiles(&self) -> Vec<ivm_core::DeviceProfile> {
        ivm_core::profiles()
    }

    pub fn os_catalog(&self) -> Vec<OsCatalogEntry> {
        ivm_core::os_catalog::os_catalog()
    }

    pub fn list_devices(&self) -> IvmResult<Vec<Device>> {
        self.storage.list_devices()
    }

    pub fn get_device(&self, id: &str) -> IvmResult<Device> {
        self.storage.get_device(id)
    }

    pub fn create_device(&self, request: CreateDeviceRequest) -> IvmResult<Device> {
        let name = request.name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(IvmError::InvalidConfiguration(
                "device name must contain 1 to 64 characters".into(),
            ));
        }
        let profile = ivm_core::find_profile(&request.model_id).ok_or_else(|| {
            IvmError::InvalidConfiguration(format!("unknown device profile {}", request.model_id))
        })?;
        let os_entry = self
            .os_catalog()
            .into_iter()
            .find(|entry| entry.id == request.os_version_id)
            .ok_or_else(|| {
                IvmError::InvalidConfiguration(format!("unknown OS version {}", request.os_version_id))
            })?;
        if os_entry.engine != request.runtime {
            return Err(IvmError::InvalidConfiguration(format!(
                "{} requires {}, not {}.",
                os_entry.display_name,
                os_entry.engine.display_name(),
                request.runtime.display_name()
            )));
        }

        let backend = self.backend(request.runtime);
        let backend_info = backend.info();
        let now = ivm_core::device::now_rfc3339();
        let mut hardware = request.hardware.unwrap_or_default();
        if hardware.display_resolution == "profile-native" && profile.screen_width > 0 {
            hardware.display_resolution = format!("{}x{}", profile.screen_width, profile.screen_height);
        }
        if hardware.orientation == ivm_core::Orientation::Portrait
            && profile.default_orientation != ivm_core::Orientation::Portrait
        {
            hardware.orientation = profile.default_orientation;
        }
        hardware.validate()?;

        let mut device = Device {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            model_id: profile.id.clone(),
            model_name: profile.name.clone(),
            category: profile.category,
            os_version_id: os_entry.id.clone(),
            os_version: os_entry.exact_version.clone(),
            runtime: request.runtime,
            runtime_ref: None,
            state: DeviceState::Created,
            hardware: hardware.clone(),
            created_at: now.clone(),
            updated_at: now,
            last_started_at: None,
            last_error: None,
        };
        device.validate()?;

        // Physical-device and local-compatibility runtimes are intentionally
        // unavailable. Do not create a device that can never run.
        if !backend_info.available
            && matches!(
                request.runtime,
                RuntimeKind::PhysicalDevice | RuntimeKind::LocalCompatibility
            )
        {
            return Err(IvmError::RuntimeUnavailable(
                backend_info
                    .reason
                    .unwrap_or_else(|| "runtime unavailable".into()),
            ));
        }

        // Remote Xcode and Legacy HLE can be configured after creation.
        if request.runtime == RuntimeKind::LegacyHle {
            device.state = if backend_info.available {
                DeviceState::Stopped
            } else {
                DeviceState::Unsupported
            };
            device.runtime_ref = Some(device.id.clone());
        } else if !backend_info.available {
            device.state = DeviceState::Created;
        } else if backend_info.capabilities.supports(Capability::CreateDevice) {
            device.state = DeviceState::Provisioning;
            self.storage.save_device(&device)?;
            self.storage.ensure_device_dirs(&device)?;
            match backend.create_device(&device) {
                Ok(reference) => {
                    device.runtime_ref = reference;
                    device.state = DeviceState::Stopped;
                    device.last_error = None;
                }
                Err(error) => {
                    device.state = DeviceState::Error;
                    device.last_error = Some(error.to_string());
                    self.storage.save_device(&device)?;
                    self.storage
                        .add_history(Some(&device.id), "device.create_failed", &error.to_string())?;
                    return Err(error);
                }
            }
        } else {
            device.state = DeviceState::Stopped;
        }

        self.storage.save_device(&device)?;
        self.storage.ensure_device_dirs(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.create", &format!("{} created", device.name))?;

        if device.hardware.auto_start && device.state == DeviceState::Stopped {
            // Best effort only; a failed auto-start leaves the device saved.
            let _ = self.start_device(&device.id);
            return self.storage.get_device(&device.id);
        }
        Ok(device)
    }

    pub fn update_device(&self, id: &str, request: UpdateDeviceRequest) -> IvmResult<Device> {
        let mut device = self.storage.get_device(id)?;
        if let Some(name) = request.name {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 64 {
                return Err(IvmError::InvalidConfiguration(
                    "device name must contain 1 to 64 characters".into(),
                ));
            }
            device.name = name.to_string();
        }
        if let Some(hardware) = request.hardware {
            hardware.validate()?;
            device.hardware = hardware;
        }
        device.updated_at = ivm_core::device::now_rfc3339();
        device.validate()?;
        self.storage.save_device(&device)?;
        self.storage.ensure_device_dirs(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.update", "Configuration updated")?;
        Ok(device)
    }

    pub fn duplicate_device(&self, id: &str, new_name: Option<String>) -> IvmResult<Device> {
        let source = self.storage.get_device(id)?;
        let mut device = source.clone();
        device.id = Uuid::new_v4().to_string();
        let base_name = new_name.unwrap_or_else(|| format!("{} copy", source.name));
        device.name = base_name.chars().take(64).collect();
        if device.name.trim().is_empty() {
            device.name = "Device copy".into();
        }
        device.runtime_ref = None;
        device.state = DeviceState::Created;
        device.last_error = None;
        let now = ivm_core::device::now_rfc3339();
        device.created_at = now.clone();
        device.updated_at = now;
        device.validate()?;

        self.storage.save_device(&device)?;
        self.storage.ensure_device_dirs(&device)?;
        // Copy persistent local data for local backends only. Remote simulator
        // state is not cloned by iVM.
        if matches!(device.runtime, RuntimeKind::LegacyHle) {
            let source_data = self.storage.device_data_dir(&source.id);
            let target_data = self.storage.device_data_dir(&device.id);
            if source_data.exists() {
                copy_dir_recursive(&source_data, &target_data)?;
            }
            for app in self.storage.list_installed_apps(&source.id)? {
                self.storage.upsert_installed_app(&device.id, &app)?;
            }
        }
        if device.runtime == RuntimeKind::LegacyHle {
            device.state = DeviceState::Stopped;
            device.runtime_ref = Some(device.id.clone());
        }
        let backend = self.backend(device.runtime);
        if device.runtime == RuntimeKind::RemoteXcode
            && backend.info().available
            && backend.info().capabilities.supports(Capability::CreateDevice)
        {
            device.state = DeviceState::Provisioning;
            match backend.create_device(&device) {
                Ok(reference) => {
                    device.runtime_ref = reference;
                    device.state = DeviceState::Stopped;
                }
                Err(error) => {
                    device.state = DeviceState::Error;
                    device.last_error = Some(error.to_string());
                }
            }
        }
        self.storage.save_device(&device)?;
        self.storage.ensure_device_dirs(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.duplicate", &format!("Duplicated from {}", source.id))?;
        Ok(device)
    }

    pub fn delete_device(&self, id: &str, purge_data: bool) -> IvmResult<()> {
        let device = self.storage.get_device(id)?;
        if device.state.is_active() {
            let _ = self.stop_device(id);
            let device = self.storage.get_device(id)?;
            if device.state.is_active() {
                return Err(IvmError::InvalidTransition {
                    from: device.state.to_string(),
                    to: DeviceState::Stopped.to_string(),
                });
            }
        }
        let backend = self.backend(device.runtime);
        if let Some(reference) = device.runtime_ref.as_deref() {
            if backend.info().available
                && backend.info().capabilities.supports(Capability::DeleteDevice)
            {
                backend.delete_device(reference)?;
            }
        }
        if purge_data {
            self.storage.remove_device_dir(id)?;
        }
        self.storage.delete_device_row(id)?;
        self.storage.add_history(
            None,
            "device.delete",
            &format!("Deleted device {} ({})", device.name, device.id),
        )?;
        Ok(())
    }

    pub fn start_device(&self, id: &str) -> IvmResult<Device> {
        let mut device = self.storage.get_device(id)?;
        if device.state.is_running() {
            return Ok(device);
        }
        let backend = self.backend(device.runtime);
        let backend_info = backend.info();
        if !backend_info.available {
            device.state = if device.runtime == RuntimeKind::LegacyHle {
                DeviceState::Unsupported
            } else {
                DeviceState::Disconnected
            };
            let reason = backend_info.reason.clone().unwrap_or_else(|| "runtime unavailable".into());
            device.last_error = Some(reason.clone());
            self.persist_device(&mut device)?;
            return Err(IvmError::RuntimeUnavailable(reason));
        }
        if !backend_info.capabilities.supports(Capability::StartDevice) {
            return Err(IvmError::UnsupportedCapability(Capability::StartDevice));
        }
        if device.runtime_ref.is_none() {
            if backend_info.capabilities.supports(Capability::CreateDevice) {
                device.state = DeviceState::Provisioning;
                self.persist_device(&mut device)?;
                match backend.create_device(&device) {
                    Ok(reference) => {
                        device.runtime_ref = reference;
                    }
                    Err(error) => {
                        device.state = DeviceState::Error;
                        device.last_error = Some(error.to_string());
                        self.persist_device(&mut device)?;
                        return Err(error);
                    }
                }
            } else if device.runtime == RuntimeKind::LegacyHle {
                device.runtime_ref = Some(device.id.clone());
            } else {
                return Err(IvmError::RuntimeUnavailable(
                    "runtime cannot create a device for this profile".into(),
                ));
            }
        }
        device.state.ensure_transition(DeviceState::Starting)?;
        device.state = DeviceState::Starting;
        device.last_error = None;
        self.persist_device(&mut device)?;
        if let Err(error) = backend.start_device(device.runtime_ref.as_deref().unwrap()) {
            device.state = DeviceState::Error;
            device.last_error = Some(error.to_string());
            self.persist_device(&mut device)?;
            self.storage
                .add_history(Some(&device.id), "device.start_failed", &error.to_string())?;
            return Err(error);
        }
        device.state = DeviceState::Booting;
        self.persist_device(&mut device)?;
        if let Ok(state) = backend.get_device_state(device.runtime_ref.as_deref().unwrap()) {
            if state == DeviceState::Running || state == DeviceState::Starting {
                device.state = DeviceState::Running;
            } else {
                device.state = state;
            }
        } else {
            device.state = DeviceState::Running;
        }
        device.last_started_at = Some(ivm_core::device::now_rfc3339());
        device.last_error = None;
        self.persist_device(&mut device)?;
        self.storage
            .add_history(Some(&device.id), "device.start", "Device started")?;
        Ok(device)
    }

    pub fn stop_device(&self, id: &str) -> IvmResult<Device> {
        let mut device = self.storage.get_device(id)?;
        if device.state == DeviceState::Stopped || device.state == DeviceState::Created {
            if device.state != DeviceState::Stopped {
                device.state = DeviceState::Stopped;
                device.updated_at = ivm_core::device::now_rfc3339();
                self.storage.save_device(&device)?;
            }
            return Ok(device);
        }
        let backend = self.backend(device.runtime);
        let runtime_ref = device.runtime_ref.clone();
        if let Some(reference) = runtime_ref.as_deref() {
            if backend.info().available
                && backend.info().capabilities.supports(Capability::StopDevice)
            {
                device.state.ensure_transition(DeviceState::Stopping)?;
                device.state = DeviceState::Stopping;
                self.persist_device(&mut device)?;
                if let Err(error) = backend.stop_device(reference) {
                    device.state = DeviceState::Error;
                    device.last_error = Some(error.to_string());
                    self.persist_device(&mut device)?;
                    return Err(error);
                }
            }
        }
        device.state = DeviceState::Stopped;
        device.last_error = None;
        device.updated_at = ivm_core::device::now_rfc3339();
        self.storage.save_device(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.stop", "Device stopped")?;
        Ok(device)
    }

    pub fn restart_device(&self, id: &str) -> IvmResult<Device> {
        let device = self.storage.get_device(id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::RestartDevice) {
            return Err(IvmError::UnsupportedCapability(Capability::RestartDevice));
        }
        self.stop_device(id)?;
        self.start_device(id)
    }

    pub fn cold_boot_device(&self, id: &str) -> IvmResult<Device> {
        let device = self.storage.get_device(id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::ColdBoot) {
            return Err(IvmError::UnsupportedCapability(Capability::ColdBoot));
        }
        self.stop_device(id)?;
        self.start_device(id)
    }

    pub fn reset_device_data(&self, id: &str) -> IvmResult<Device> {
        let mut device = self.storage.get_device(id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::ResetData) {
            return Err(IvmError::UnsupportedCapability(Capability::ResetData));
        }
        if device.state.is_running() {
            self.stop_device(id)?;
            device = self.storage.get_device(id)?;
        }
        if let Some(reference) = device.runtime_ref.as_deref() {
            backend.reset_data(reference)?;
        }
        self.storage.clear_installed_apps(&device.id)?;
        device.state = DeviceState::Stopped;
        device.last_error = None;
        device.updated_at = ivm_core::device::now_rfc3339();
        self.storage.save_device(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.reset", "Device data reset")?;
        Ok(device)
    }

    pub fn inspect_package(&self, path: &Path) -> IvmResult<InspectionResult> {
        let package = inspect(path)?;
        let compatibility = RuntimeKind::ALL
            .iter()
            .map(|kind| check_compatibility(&package, *kind))
            .collect();
        Ok(InspectionResult {
            package,
            compatibility,
        })
    }

    pub fn install_package(
        &self,
        device_id: &str,
        source_path: &Path,
    ) -> IvmResult<InstallResult> {
        let mut device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        let backend_info = backend.info();
        if !backend_info.available {
            return Err(IvmError::RuntimeUnavailable(
                backend_info
                    .reason
                    .unwrap_or_else(|| "runtime unavailable".into()),
            ));
        }
        if !backend_info.capabilities.supports(Capability::InstallApplication) {
            return Err(IvmError::UnsupportedCapability(Capability::InstallApplication));
        }
        if device.runtime_ref.is_none() {
            return Err(IvmError::Runtime(
                "Device has no runtime reference. Start or reset the device first.".into(),
            ));
        }

        let free = available_space(&self.data_dir).unwrap_or(0);
        let inspection = self.inspect_package(source_path)?;
        let package = inspection.package.clone();
        let compatibility = inspection
            .compatibility
            .iter()
            .find(|report| report.runtime == device.runtime)
            .cloned()
            .unwrap_or_else(|| check_compatibility(&package, device.runtime));
        if !compatibility.compatible {
            let detail = compatibility.reasons.join("; ");
            self.storage.add_history(
                Some(&device.id),
                "app.install_failed",
                &format!("{}: {}", package.bundle_id, detail),
            )?;
            return Err(IvmError::Package(format!("incompatible package: {detail}")));
        }

        let prepared_path = self.cache_package(source_path)?;
        let prepared_meta = fs::metadata(&prepared_path)?;
        if free > 0 && free < prepared_meta.len().saturating_mul(2).max(100 * 1024 * 1024) {
            return Err(IvmError::Storage(
                "not enough free disk space to install the package".into(),
            ));
        }
        if device.runtime == RuntimeKind::RemoteXcode
            && !device.state.is_running()
            && device.runtime_ref.is_some()
        {
            return Err(IvmError::Runtime(
                "Start the remote simulator before installing a package. simctl install requires a booted device in this iVM version."
                    .into(),
            ));
        }

        backend.install_application(
            device.runtime_ref.as_deref().unwrap(),
            &prepared_path,
            &package.bundle_id,
        )?;
        let installed_at = ivm_core::device::now_rfc3339();
        let app = ivm_core::InstalledApp {
            bundle_id: package.bundle_id.clone(),
            name: package.app_name.clone(),
            version: package.version.clone(),
            build_number: package.build_number.clone(),
            target_platform: Some(package.target_platform.label().into()),
            installed_at: Some(installed_at.clone()),
            source: "runtime".into(),
        };
        self.storage.upsert_installed_app(&device.id, &app)?;
        self.storage
            .add_history(Some(&device.id), "app.install", &format!("Installed {}", package.bundle_id))?;
        Ok(InstallResult {
            device_id: device.id.clone(),
            package,
            compatibility,
            installed_at,
            message: "Package installed successfully.".into(),
        })
    }

    pub fn list_apps(&self, device_id: &str) -> IvmResult<Vec<ivm_core::InstalledApp>> {
        let device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        if let Some(reference) = device.runtime_ref.as_deref() {
            if backend.info().available
                && backend.info().capabilities.supports(Capability::ListApplications)
            {
                match backend.list_applications(reference) {
                    Ok(runtime_apps) => {
                        for app in &runtime_apps {
                            self.storage.upsert_installed_app(device_id, app)?;
                        }
                        return Ok(runtime_apps);
                    }
                    Err(_) => {
                        // Fall back to the last known local list when the host
                        // is unreachable. The source field keeps this honest.
                    }
                }
            }
        }
        let mut apps = self.storage.list_installed_apps(device_id)?;
        for app in &mut apps {
            if app.source == "runtime" {
                app.source = "local-db (last known)".into();
            }
        }
        Ok(apps)
    }

    pub fn launch_app(&self, device_id: &str, bundle_id: &str) -> IvmResult<()> {
        let mut device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::LaunchApplication) {
            return Err(IvmError::UnsupportedCapability(Capability::LaunchApplication));
        }
        if device.runtime == RuntimeKind::LegacyHle {
            if device.runtime_ref.is_none() {
                device.runtime_ref = Some(device.id.clone());
            }
            if !device.state.is_running() {
                device.state = DeviceState::Starting;
                self.persist_device(&mut device)?;
                backend.launch_application(device.runtime_ref.as_deref().unwrap(), bundle_id)?;
                device.state = DeviceState::Running;
                device.last_started_at = Some(ivm_core::device::now_rfc3339());
                self.persist_device(&mut device)?;
                self.storage
                    .add_history(Some(&device.id), "app.launch", bundle_id)?;
                return Ok(());
            }
        } else if !device.state.is_running() {
            return Err(IvmError::Runtime(
                "Start the device before launching an application.".into(),
            ));
        }
        let reference = device
            .runtime_ref
            .as_deref()
            .ok_or_else(|| IvmError::Runtime("Device has no runtime reference.".into()))?;
        backend.launch_application(reference, bundle_id)?;
        self.storage
            .add_history(Some(&device.id), "app.launch", bundle_id)?;
        Ok(())
    }

    pub fn terminate_app(&self, device_id: &str, bundle_id: &str) -> IvmResult<()> {
        let device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::TerminateApplication) {
            return Err(IvmError::UnsupportedCapability(
                Capability::TerminateApplication,
            ));
        }
        if let Some(reference) = device.runtime_ref.as_deref() {
            backend.terminate_application(reference, bundle_id)?;
        }
        self.storage
            .add_history(Some(&device.id), "app.terminate", bundle_id)?;
        Ok(())
    }

    pub fn uninstall_app(&self, device_id: &str, bundle_id: &str) -> IvmResult<()> {
        let device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::UninstallApplication) {
            return Err(IvmError::UnsupportedCapability(
                Capability::UninstallApplication,
            ));
        }
        if let Some(reference) = device.runtime_ref.as_deref() {
            backend.uninstall_application(reference, bundle_id)?;
        }
        self.storage.remove_installed_app(device_id, bundle_id)?;
        self.storage
            .add_history(Some(&device.id), "app.uninstall", bundle_id)?;
        Ok(())
    }

    pub fn screenshot(&self, device_id: &str, save: bool) -> IvmResult<ScreenshotResult> {
        let device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        if !backend.info().capabilities.supports(Capability::Screenshot) {
            return Err(IvmError::UnsupportedCapability(Capability::Screenshot));
        }
        let reference = device
            .runtime_ref
            .as_deref()
            .ok_or_else(|| IvmError::Runtime("Device has no runtime reference.".into()))?;
        let bytes = backend.capture_screenshot(reference)?;
        let captured_at = ivm_core::device::now_rfc3339();
        let path = if save {
            let dir = self.storage.device_screenshots_dir(&device.id);
            fs::create_dir_all(&dir)?;
            let filename = format!(
                "screenshot-{}.png",
                captured_at.replace(':', "-").replace(' ', "_")
            );
            let full = dir.join(&filename);
            fs::write(&full, &bytes)?;
            Some(full.to_string_lossy().into_owned())
        } else {
            None
        };
        Ok(ScreenshotResult {
            device_id: device.id.clone(),
            path,
            png_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
            captured_at,
            source: format!("{} runtime", device.runtime.slug()),
        })
    }

    pub fn logs(&self, device_id: &str, limit: usize) -> IvmResult<LogsResult> {
        let device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        let source = format!("{} runtime", device.runtime.slug());
        if !backend.info().capabilities.supports(Capability::Logs) {
            return Ok(LogsResult {
                source,
                lines: vec![format!(
                    "Logs are not supported by the {} runtime.",
                    device.runtime.display_name()
                )],
            });
        }
        let reference = match device.runtime_ref.as_deref() {
            Some(reference) => reference,
            None => {
                return Ok(LogsResult {
                    source,
                    lines: vec!["Device has no runtime reference; no live logs available.".into()],
                });
            }
        };
        match backend.get_logs(reference, limit.clamp(1, 2000)) {
            Ok(lines) => Ok(LogsResult { source, lines }),
            Err(error) => Ok(LogsResult {
                source,
                lines: vec![format!("Could not read logs: {error}")],
            }),
        }
    }

    pub fn device_metrics(&self, device_id: &str) -> IvmResult<DeviceWindowMetrics> {
        let device = self.storage.get_device(device_id)?;
        let backend = self.backend(device.runtime);
        let host = host_metrics();
        let device_metrics = if backend.info().capabilities.supports(Capability::Metrics) {
            if let Some(reference) = device.runtime_ref.as_deref() {
                backend.get_metrics(reference).ok()
            } else {
                None
            }
        } else {
            None
        };
        let note = if device_metrics.is_none() {
            format!(
                "The {} runtime does not provide device CPU/RAM/FPS metrics. Host metrics describe the machine running iVM.",
                device.runtime.display_name()
            )
        } else {
            "Device metrics come from the connected runtime and are labelled by source.".into()
        };
        Ok(DeviceWindowMetrics {
            host,
            device: device_metrics,
            note,
        })
    }

    pub fn list_snapshots(&self, device_id: Option<&str>) -> IvmResult<Vec<SnapshotRecord>> {
        self.storage.list_snapshots(device_id)
    }

    pub fn create_data_snapshot(
        &self,
        device_id: &str,
        name: &str,
        description: &str,
    ) -> IvmResult<SnapshotRecord> {
        let device = self.storage.get_device(device_id)?;
        if device.state.is_running() {
            return Err(IvmError::InvalidConfiguration(
                "Stop the device before creating a data-copy snapshot.".into(),
            ));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(IvmError::InvalidConfiguration(
                "snapshot name must contain 1 to 80 characters".into(),
            ));
        }
        let snapshot_id = Uuid::new_v4().to_string();
        let target = self
            .storage
            .device_snapshots_dir(&device.id)
            .join(&snapshot_id);
        fs::create_dir_all(&target)?;
        let source = self.storage.device_data_dir(&device.id);
        if source.exists() {
            copy_dir_recursive(&source, &target.join("data"))?;
        } else {
            fs::create_dir_all(&target.join("data"))?;
        }
        let size = directory_size(&target);
        let record = SnapshotRecord {
            id: snapshot_id,
            device_id: device.id.clone(),
            name: name.to_string(),
            description: description.to_string(),
            kind: SnapshotKind::DataCopy,
            path: format!("devices/{}/snapshots/{}", device.id, record_id_placeholder()),
            size_bytes: size,
            created_at: ivm_core::device::now_rfc3339(),
        };
        // Fix the placeholder path after the id is known.
        let record = SnapshotRecord {
            path: format!("devices/{}/snapshots/{}", device.id, record.id),
            ..record
        };
        self.storage.save_snapshot(&record)?;
        self.storage
            .add_history(Some(&device.id), "snapshot.create", name)?;
        Ok(record)
    }

    pub fn restore_snapshot(&self, snapshot_id: &str) -> IvmResult<String> {
        let snapshot = self.storage.get_snapshot(snapshot_id)?;
        let device = self.storage.get_device(&snapshot.device_id)?;
        if device.state.is_running() {
            return Err(IvmError::InvalidConfiguration(
                "Stop the device before restoring a snapshot.".into(),
            ));
        }
        let source = self.data_dir.join(&snapshot.path).join("data");
        if !source.exists() {
            return Err(IvmError::NotFound(format!(
                "snapshot data {}",
                source.display()
            )));
        }
        let target = self.storage.device_data_dir(&device.id);
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        fs::create_dir_all(&target)?;
        copy_dir_recursive(&source, &target)?;
        self.storage
            .add_history(Some(&device.id), "snapshot.restore", &snapshot.name)?;
        Ok(device.id)
    }

    pub fn delete_snapshot(&self, snapshot_id: &str) -> IvmResult<()> {
        let snapshot = self.storage.get_snapshot(snapshot_id)?;
        let path = self.data_dir.join(&snapshot.path);
        if path.exists()
            && path
                .strip_prefix(&self.data_dir)
                .map(|rel| rel.starts_with("devices"))
                .unwrap_or(false)
        {
            fs::remove_dir_all(&path)?;
        }
        self.storage.delete_snapshot_row(snapshot_id)?;
        self.storage
            .add_history(Some(&snapshot.device_id), "snapshot.delete", &snapshot.name)?;
        Ok(())
    }

    pub fn create_device_from_snapshot(
        &self,
        snapshot_id: &str,
        new_name: Option<String>,
    ) -> IvmResult<Device> {
        let snapshot = self.storage.get_snapshot(snapshot_id)?;
        let source = self.storage.get_device(&snapshot.device_id)?;
        let mut device = source.clone();
        device.id = Uuid::new_v4().to_string();
        device.name = new_name.unwrap_or_else(|| format!("{} from {}", source.name, snapshot.name));
        if device.name.chars().count() > 64 {
            device.name = device.name.chars().take(64).collect();
        }
        device.runtime_ref = None;
        device.state = DeviceState::Created;
        device.last_error = None;
        let now = ivm_core::device::now_rfc3339();
        device.created_at = now.clone();
        device.updated_at = now;
        device.validate()?;

        self.storage.save_device(&device)?;
        self.storage.ensure_device_dirs(&device)?;
        let source_data = self.data_dir.join(&snapshot.path).join("data");
        let target_data = self.storage.device_data_dir(&device.id);
        if source_data.exists() {
            copy_dir_recursive(&source_data, &target_data)?;
        }
        if device.runtime == RuntimeKind::LegacyHle {
            device.state = DeviceState::Stopped;
            device.runtime_ref = Some(device.id.clone());
        }
        self.storage.save_device(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.create_from_snapshot", &snapshot.name)?;
        Ok(device)
    }

    pub fn get_settings(&self) -> IvmResult<AppSettings> {
        Ok(self
            .storage
            .get_setting("app")?
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn set_settings(&self, settings: AppSettings) -> IvmResult<AppSettings> {
        settings.validate()?;
        self.storage
            .set_setting("app", &serde_json::to_value(&settings)?)?;
        self.storage.sync_settings_mirror()?;
        self.storage
            .add_history(None, "settings.update", "Application settings updated")?;
        Ok(settings)
    }

    pub fn export_device_config(&self, device_id: &str, destination: &Path) -> IvmResult<String> {
        let device = self.storage.get_device(device_id)?;
        let payload = json!({
            "format": "ivm-device-config",
            "format_version": 1,
            "exported_at": ivm_core::device::now_rfc3339(),
            "device": device,
        });
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(destination, serde_json::to_string_pretty(&payload)?)?;
        self.storage
            .add_history(Some(&device.id), "device.export_config", &destination.to_string_lossy())?;
        Ok(destination.to_string_lossy().into_owned())
    }

    pub fn import_device_config(&self, source: &Path) -> IvmResult<Device> {
        if fs::metadata(source)?.len() > 1024 * 1024 {
            return Err(IvmError::InvalidConfiguration(
                "device configuration file is too large".into(),
            ));
        }
        let raw = fs::read_to_string(source)?;
        let value: Value = serde_json::from_str(&raw)?;
        if value.get("format").and_then(Value::as_str) != Some("ivm-device-config")
            || value.get("format_version").and_then(Value::as_i64) != Some(1)
        {
            return Err(IvmError::InvalidConfiguration(
                "unsupported device configuration format".into(),
            ));
        }
        let mut device: Device = serde_json::from_value(
            value
                .get("device")
                .cloned()
                .ok_or_else(|| IvmError::InvalidConfiguration("missing device".into()))?,
        )?;
        device.id = Uuid::new_v4().to_string();
        device.name = format!("{} (imported)", device.name).chars().take(64).collect();
        device.runtime_ref = None;
        device.state = DeviceState::Created;
        device.last_error = None;
        let now = ivm_core::device::now_rfc3339();
        device.created_at = now.clone();
        device.updated_at = now;
        device.validate()?;
        self.storage.save_device(&device)?;
        self.storage.ensure_device_dirs(&device)?;
        self.storage
            .add_history(Some(&device.id), "device.import_config", &source.to_string_lossy())?;
        Ok(device)
    }

    pub fn open_device_folder(&self, id: &str) -> IvmResult<String> {
        let dir = self.storage.device_dir(id);
        self.storage.ensure_device_dirs(&self.storage.get_device(id)?)?;
        open_in_file_manager(&dir)?;
        Ok(dir.to_string_lossy().into_owned())
    }

    pub fn create_device_shortcut(&self, id: &str) -> IvmResult<String> {
        let device = self.storage.get_device(id)?;
        let target = std::env::current_exe()?;
        let description = format!("Open iVM device {}", device.name);
        create_desktop_shortcut(
            &format!("iVM - {}", device.name),
            &target,
            "",
            &description,
        )
    }

    pub fn connect_remote(
        &self,
        base_url: &str,
        pairing_code: Option<&str>,
        token: Option<&str>,
        client_name: Option<&str>,
    ) -> IvmResult<ConnectionStatus> {
        let base_url = validate_base_url(base_url)?;
        let scheme_https = base_url.starts_with("https://");
        let host = base_url
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split('/')
            .next()
            .unwrap_or("")
            .rsplit_once(':')
            .map(|(h, _)| h)
            .unwrap_or_else(|| {
                base_url
                    .split("://")
                    .nth(1)
                    .unwrap_or("")
                    .split('/')
                    .next()
                    .unwrap_or("")
            });
        let loopback = host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host == "::1";
        if !scheme_https && !loopback && std::env::var("IVM_ALLOW_INSECURE_REMOTE").as_deref() != Ok("1")
        {
            return Err(IvmError::InvalidConfiguration(
                "Plain HTTP is allowed only for loopback (use an SSH tunnel) or when IVM_ALLOW_INSECURE_REMOTE=1. Otherwise use https://."
                    .into(),
            ));
        }

        let token = if let Some(code) = pairing_code.map(str::trim).filter(|s| !s.is_empty()) {
            let pair = RemoteXcodeBackend::pair(
                &base_url,
                code,
                client_name.unwrap_or("Windows iVM client"),
            )?;
            self.secrets.set("remote-xcode-client-id", &pair.client_id)?;
            pair.token
        } else {
            let token = token
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    IvmError::InvalidConfiguration(
                        "Provide either a pairing code or an existing client token.".into(),
                    )
                })?;
            token.to_string()
        };
        self.remote.set_config(Some(RemoteConfig {
            base_url: base_url.clone(),
            token: token.clone(),
            client_id: self.secrets.get("remote-xcode-client-id")?,
        }));
        if let Err(error) = self.remote.health() {
            self.remote.set_config(None);
            return Err(error);
        }
        let health = self.remote.health()?;
        let now = ivm_core::device::now_rfc3339();
        let existing = self.storage.get_connection("remote-xcode").ok().flatten();
        let connection = StoredConnection {
            id: "remote-xcode".into(),
            kind: "remote-xcode".into(),
            name: health.host_name.clone(),
            url: base_url.clone(),
            created_at: existing.map(|c| c.created_at).unwrap_or_else(|| now.clone()),
            updated_at: now,
        };
        self.storage.save_connection(&connection)?;
        self.secrets.set("remote-xcode-token", &token)?;
        self.storage
            .add_history(None, "connection.connect", &format!("Connected to {}", health.host_name))?;
        Ok(ConnectionStatus {
            configured: true,
            connected: true,
            url: Some(base_url),
            host_name: Some(health.host_name),
            xcode_version: health.xcode_version,
            macos_version: health.macos_version,
            companion_version: health.companion_version,
            client_id: self.secrets.get("remote-xcode-client-id")?,
            message: "Connected to iVM Companion.".into(),
        })
    }

    pub fn disconnect_remote(&self, revoke: bool) -> IvmResult<ConnectionStatus> {
        if revoke && self.remote.is_configured() {
            if let Err(error) = self.remote.revoke_current_client() {
                return Err(IvmError::Connection(format!(
                    "could not revoke the client token on the Mac: {error}"
                )));
            }
        }
        self.remote.set_config(None);
        self.secrets.delete("remote-xcode-token")?;
        self.secrets.delete("remote-xcode-client-id")?;
        self.storage.delete_connection("remote-xcode")?;
        self.storage
            .add_history(None, "connection.disconnect", "Disconnected from iVM Companion")?;
        Ok(ConnectionStatus {
            configured: false,
            connected: false,
            url: None,
            host_name: None,
            xcode_version: None,
            macos_version: None,
            companion_version: None,
            client_id: None,
            message: "Disconnected.".into(),
        })
    }

    pub fn connection_status(&self) -> ConnectionStatus {
        if !self.remote.is_configured() {
            return ConnectionStatus {
                configured: false,
                connected: false,
                url: None,
                host_name: None,
                xcode_version: None,
                macos_version: None,
                companion_version: None,
                client_id: None,
                message: "No companion connection is configured.".into(),
            };
        }
        let url = self.remote.config_snapshot().map(|c| c.base_url);
        match self.remote.health() {
            Ok(health) => ConnectionStatus {
                configured: true,
                connected: true,
                url,
                host_name: Some(health.host_name),
                xcode_version: health.xcode_version,
                macos_version: health.macos_version,
                companion_version: health.companion_version,
                client_id: self.secrets.get("remote-xcode-client-id").ok().flatten(),
                message: "Connected to iVM Companion.".into(),
            },
            Err(error) => ConnectionStatus {
                configured: true,
                connected: false,
                url,
                host_name: None,
                xcode_version: None,
                macos_version: None,
                companion_version: None,
                client_id: self.secrets.get("remote-xcode-client-id").ok().flatten(),
                message: error.to_string(),
            },
        }
    }

    pub fn run_diagnostics(&self) -> DiagnosticReport {
        let mut extra = Vec::new();
        for info in self.runtime_infos() {
            extra.push(DiagnosticItem {
                name: format!("Runtime: {}", info.name),
                status: if info.available {
                    DiagnosticStatus::Pass
                } else {
                    DiagnosticStatus::Warn
                },
                detail: info
                    .reason
                    .unwrap_or_else(|| "No reason reported".into()),
            });
        }
        let status = self.connection_status();
        extra.push(DiagnosticItem {
            name: "Connected Hosts".into(),
            status: if status.connected {
                DiagnosticStatus::Pass
            } else if status.configured {
                DiagnosticStatus::Warn
            } else {
                DiagnosticStatus::Info
            },
            detail: status.message,
        });
        let reachable = tcp_reachable("1.1.1.1", 443, std::time::Duration::from_secs(2));
        extra.push(DiagnosticItem {
            name: "Network Connectivity".into(),
            status: if reachable {
                DiagnosticStatus::Pass
            } else {
                DiagnosticStatus::Warn
            },
            detail: if reachable {
                "TCP 443 to 1.1.1.1 succeeded.".into()
            } else {
                "No outbound HTTPS reachability detected (this may be expected on an isolated host).".into()
            },
        });
        let devices = self.list_devices().unwrap_or_default();
        extra.push(DiagnosticItem {
            name: "Virtual Devices".into(),
            status: DiagnosticStatus::Info,
            detail: format!(
                "{} configured device(s), {} running",
                devices.len(),
                devices.iter().filter(|d| d.state.is_running()).count()
            ),
        });
        extra.push(DiagnosticItem {
            name: "Secret Storage".into(),
            status: DiagnosticStatus::Pass,
            detail: format!(
                "iVM uses {} for connection secrets.",
                self.secrets.backend_name()
            ),
        });
        collect_diagnostics(extra)
    }

    pub fn list_history(&self, limit: usize) -> IvmResult<Vec<ivm_core::HistoryEntry>> {
        self.storage.list_history(limit)
    }

    pub fn persist_device(&self, device: &mut Device) -> IvmResult<()> {
        device.updated_at = ivm_core::device::now_rfc3339();
        self.storage.save_device(device)?;
        self.storage.ensure_device_dirs(device)?;
        Ok(())
    }

    pub fn reconcile_device_states(&self) {
        let devices = self.storage.list_devices().unwrap_or_default();
        for mut device in devices {
            if !device.state.is_active() && device.state != DeviceState::Disconnected {
                continue;
            }
            let backend = self.backend(device.runtime);
            if !backend.info().available {
                device.state = if device.runtime == RuntimeKind::LegacyHle {
                    DeviceState::Unsupported
                } else {
                    DeviceState::Disconnected
                };
                device.updated_at = ivm_core::device::now_rfc3339();
                let _ = self.storage.save_device(&device);
                continue;
            }
            if let Some(reference) = device.runtime_ref.as_deref() {
                match backend.get_device_state(reference) {
                    Ok(state) => {
                        device.state = state;
                    }
                    Err(_) => {
                        device.state = DeviceState::Disconnected;
                    }
                }
                device.updated_at = ivm_core::device::now_rfc3339();
                let _ = self.storage.save_device(&device);
            } else if device.runtime == RuntimeKind::LegacyHle {
                device.state = DeviceState::Stopped;
                device.updated_at = ivm_core::device::now_rfc3339();
                let _ = self.storage.save_device(&device);
            } else if device.runtime == RuntimeKind::RemoteXcode {
                device.state = DeviceState::Created;
                device.updated_at = ivm_core::device::now_rfc3339();
                let _ = self.storage.save_device(&device);
            }
        }
    }

    fn cache_package(&self, source_path: &Path) -> IvmResult<PathBuf> {
        let packages_dir = self.storage.packages_dir();
        fs::create_dir_all(&packages_dir)?;
        if source_path.is_file() {
            let hash = hash_file(source_path)?;
            let safe_name = sanitize_filename(source_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "package".into()));
            let target = packages_dir.join(format!("{hash}-{safe_name}"));
            if !target.exists() {
                fs::copy(source_path, &target)?;
            }
            Ok(target)
        } else {
            let hash = hash_directory(source_path)?;
            let app_name = source_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "App.app".into());
            let target = packages_dir.join(format!("{hash}.ipa"));
            if !target.exists() {
                let file = fs::File::create(&target)?;
                let mut zip = ZipWriter::new(file);
                let options = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                let root = format!("Payload/{app_name}");
                write_directory_to_zip(&mut zip, source_path, &root, &options)?;
                zip.finish()
                    .map_err(|e| IvmError::Storage(format!("cannot finalize package cache: {e}")))?;
            }
            Ok(target)
        }
    }
}

fn copy_dir_recursive(source: &Path, target: &Path) -> IvmResult<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let dest = target.join(entry.file_name());
        if file_type.is_symlink() {
            return Err(IvmError::Package(format!(
                "symbolic links are not allowed: {}",
                entry.path().display()
            )));
        } else if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

fn directory_size(path: &Path) -> u64 {
    fs::read_dir(path)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| {
                    if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        directory_size(&entry.path())
                    } else {
                        entry.metadata().map(|m| m.len()).unwrap_or(0)
                    }
                })
                .sum()
        })
        .unwrap_or(0)
}

fn hash_file(path: &Path) -> IvmResult<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = std::io::Read::read(&mut file, &mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex_digest(hasher))
}

fn hash_directory(path: &Path) -> IvmResult<String> {
    let mut hasher = Sha256::new();
    let mut entries = Vec::new();
    collect_directory_entries(path, path, &mut entries)?;
    entries.sort();
    for (relative, contents) in entries {
        hasher.update(relative.as_bytes());
        hasher.update([0]);
        hasher.update(contents);
        hasher.update([0]);
    }
    Ok(hex_digest(hasher))
}

fn collect_directory_entries(
    root: &Path,
    current: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
) -> IvmResult<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(IvmError::Package(format!(
                "symbolic links are not allowed: {}",
                entry.path().display()
            )));
        }
        let relative = entry
            .path()
            .strip_prefix(root)
            .map_err(|e| IvmError::Storage(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        if file_type.is_dir() {
            collect_directory_entries(root, &entry.path(), out)?;
        } else {
            out.push((relative, fs::read(entry.path())?));
        }
    }
    Ok(())
}

fn hex_digest(hasher: Sha256) -> String {
    format!("{:x}", hasher.finalize())
}

fn sanitize_filename(name: String) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    if safe.len() > 80 {
        let ext = safe.rsplit('.').next().unwrap_or("").to_string();
        safe = safe.chars().take(70).collect();
        if !ext.is_empty() && ext != safe {
            safe.push('.');
            safe.push_str(&ext);
        }
    }
    if safe.is_empty() {
        "package".into()
    } else {
        safe
    }
}

fn write_directory_to_zip(
    zip: &mut ZipWriter<fs::File>,
    source: &Path,
    root: &str,
    options: &SimpleFileOptions,
) -> IvmResult<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let archive_path = format!("{root}/{name}");
        if file_type.is_symlink() {
            return Err(IvmError::Package(format!(
                "symbolic links are not allowed: {}",
                entry.path().display()
            )));
        } else if file_type.is_dir() {
            write_directory_to_zip(zip, &entry.path(), &archive_path, options)?;
        } else {
            zip.start_file(&archive_path, *options)
                .map_err(|e| IvmError::Storage(format!("cannot write ZIP entry: {e}")))?;
            let mut file = fs::File::open(entry.path())?;
            std::io::copy(&mut file, zip)
                .map_err(|e| IvmError::Storage(format!("cannot copy package file: {e}")))?;
        }
    }
    Ok(())
}

fn record_id_placeholder() -> String {
    // Only used to build a temporary path; replaced immediately.
    "pending".into()
}

use ivm_core::HardwareConfig;

    #[derive(Debug, Clone, Deserialize)]
    pub struct CreateDeviceRequest {
        pub name: String,
        pub model_id: String,
        pub os_version_id: String,
        pub runtime: RuntimeKind,
        #[serde(default)]
        pub hardware: Option<HardwareConfig>,
    }

    #[derive(Debug, Clone, Deserialize, Default)]
    pub struct UpdateDeviceRequest {
        #[serde(default)]
        pub name: Option<String>,
        #[serde(default)]
        pub hardware: Option<HardwareConfig>,
    }

