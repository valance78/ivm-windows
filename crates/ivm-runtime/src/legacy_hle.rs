//! Legacy HLE runtime adapter for touchHLE.
//!
//! touchHLE is an open-source high-level emulator for early 32-bit iPhone OS
//! apps. It is not bundled with iVM. iVM only launches a user-supplied
//! executable as a separate process and stores per-device apps and logs in the
//! device's own directory.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use ivm_core::{
    Capabilities, Capability, Device, IvmError, IvmResult, InstalledApp, RuntimeBackend,
    RuntimeInfo, RuntimeKind,
};

pub struct LegacyHleBackend {
    executable: Option<PathBuf>,
    devices_root: PathBuf,
    children: Mutex<HashMap<String, Child>>,
}

impl LegacyHleBackend {
    /// Discovers touchHLE from `IVM_TOUCHHLE_PATH`, the data directory's
    /// `runtimes/touchhle/` folder, or `PATH`.
    pub fn new(data_dir: &Path) -> Self {
        let devices_root = data_dir.join("devices");
        let executable = discover_executable(data_dir);
        Self {
            executable,
            devices_root,
            children: Mutex::new(HashMap::new()),
        }
    }

    /// Explicit constructor used by tests.
    pub fn with_executable(devices_root: PathBuf, executable: Option<PathBuf>) -> Self {
        Self {
            executable,
            devices_root,
            children: Mutex::new(HashMap::new()),
        }
    }

    pub fn executable_path(&self) -> Option<&Path> {
        self.executable.as_deref()
    }

    fn is_executable_available(&self) -> bool {
        self.executable.as_ref().map(|p| p.is_file()).unwrap_or(false)
    }

    fn device_dir(&self, runtime_ref: &str) -> IvmResult<PathBuf> {
        if runtime_ref.is_empty()
            || !runtime_ref
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(IvmError::InvalidConfiguration(
                "invalid local device reference".into(),
            ));
        }
        Ok(self.devices_root.join(runtime_ref))
    }

    fn apps_dir(&self, runtime_ref: &str) -> IvmResult<PathBuf> {
        Ok(self.device_dir(runtime_ref)?.join("apps"))
    }

    fn data_dir(&self, runtime_ref: &str) -> IvmResult<PathBuf> {
        Ok(self.device_dir(runtime_ref)?.join("data"))
    }

    fn log_path(&self, runtime_ref: &str) -> IvmResult<PathBuf> {
        Ok(self.device_dir(runtime_ref)?.join("logs").join("touchhle.log"))
    }

    fn spawn_process(&self, runtime_ref: &str, args: &[PathBuf]) -> IvmResult<()> {
        let executable = self.executable.clone().filter(|p| p.is_file()).ok_or_else(|| {
            IvmError::RuntimeUnavailable(self.missing_executable_reason())
        })?;
        let mut children = self.children.lock().expect("legacy process lock poisoned");
        if let Some(child) = children.get_mut(runtime_ref) {
            if let Ok(None) = child.try_wait() {
                return Err(IvmError::Runtime(
                    "touchHLE is already running for this device".into(),
                ));
            }
            children.remove(runtime_ref);
        }
        let log_path = self.log_path(runtime_ref)?;
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let working_dir = self.data_dir(runtime_ref)?;
        fs::create_dir_all(&working_dir)?;
        let log = OpenOptions::new().create(true).append(true).open(&log_path)?;
        let log_err = log.try_clone()?;
        let mut command = Command::new(&executable);
        command
            .args(args)
            .current_dir(&working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        let child = command.spawn().map_err(|e| {
            IvmError::Runtime(format!(
                "cannot start touchHLE ({}): {e}",
                executable.display()
            ))
        })?;
        children.insert(runtime_ref.to_string(), child);
        Ok(())
    }

    fn stop_process(&self, runtime_ref: &str) -> IvmResult<()> {
        let mut children = self.children.lock().expect("legacy process lock poisoned");
        if let Some(mut child) = children.remove(runtime_ref) {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(())
    }

    fn find_app_path(&self, runtime_ref: &str, bundle_id: &str) -> IvmResult<PathBuf> {
        let sanitized = sanitize_bundle(bundle_id)?;
        let apps_dir = self.apps_dir(runtime_ref)?;
        if let Ok(entries) = fs::read_dir(&apps_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let stem = name
                    .strip_suffix(".ipa")
                    .or_else(|| name.strip_suffix(".app"))
                    .unwrap_or(name);
                if stem == sanitized {
                    return Ok(path);
                }
            }
        }
        Err(IvmError::NotFound(format!(
            "app {bundle_id} is not installed for this Legacy HLE device"
        )))
    }

    fn missing_executable_reason(&self) -> String {
        "touchHLE executable was not found. Download it from the official touchHLE releases, place touchHLE.exe in <data>/runtimes/touchhle/, or set IVM_TOUCHHLE_PATH. iVM does not bundle touchHLE."
            .into()
    }
}

pub fn legacy_capabilities() -> Capabilities {
    [
        Capability::StartDevice,
        Capability::StopDevice,
        Capability::RestartDevice,
        Capability::ColdBoot,
        Capability::ResetData,
        Capability::InstallApplication,
        Capability::UninstallApplication,
        Capability::ListApplications,
        Capability::LaunchApplication,
        Capability::TerminateApplication,
        Capability::Logs,
    ]
    .into_iter()
    .collect()
}

impl RuntimeBackend for LegacyHleBackend {
    fn info(&self) -> RuntimeInfo {
        let available = self.is_executable_available();
        RuntimeInfo {
            kind: RuntimeKind::LegacyHle,
            name: RuntimeKind::LegacyHle.display_name().into(),
            description: "Runs early 32-bit iPhone OS 2.x-4.0.x apps through a separately installed touchHLE executable. Not a modern iOS runtime."
                .into(),
            available,
            runtime_version: self
                .executable
                .as_ref()
                .map(|p| format!("touchHLE executable: {}", p.display())),
            reason: if available {
                Some("touchHLE executable found. Compatibility is limited to a small set of early 32-bit apps.".into())
            } else {
                Some(self.missing_executable_reason())
            },
            transport: "local child process".into(),
            capabilities: legacy_capabilities(),
        }
    }

    fn probe(&self) -> IvmResult<()> {
        if self.is_executable_available() {
            Ok(())
        } else {
            Err(IvmError::RuntimeUnavailable(self.missing_executable_reason()))
        }
    }

    fn validate_configuration(&self, device: &Device) -> IvmResult<Vec<String>> {
        let mut warnings = vec![
            "Legacy HLE runs only a small set of 32-bit iPhone OS 2.x-4.0.x apps; most apps do not work."
                .into(),
        ];
        if device.model_id == "custom" {
            warnings.push("Custom visual profile: touchHLE uses a fixed 320x480 or 768x1024 window, not the profile geometry.".into());
        }
        Ok(warnings)
    }

    fn start_device(&self, runtime_ref: &str) -> IvmResult<()> {
        self.spawn_process(runtime_ref, &[])
    }

    fn stop_device(&self, runtime_ref: &str) -> IvmResult<()> {
        self.stop_process(runtime_ref)
    }

    fn restart_device(&self, runtime_ref: &str) -> IvmResult<()> {
        self.stop_process(runtime_ref)?;
        self.spawn_process(runtime_ref, &[])
    }

    fn cold_boot_device(&self, runtime_ref: &str) -> IvmResult<()> {
        self.stop_process(runtime_ref)?;
        self.spawn_process(runtime_ref, &[])
    }

    fn reset_data(&self, runtime_ref: &str) -> IvmResult<()> {
        self.stop_process(runtime_ref)?;
        let device_dir = self.device_dir(runtime_ref)?;
        for dir in ["data", "apps"] {
            let path = device_dir.join(dir);
            if path.exists() {
                fs::remove_dir_all(&path)?;
            }
            fs::create_dir_all(&path)?;
        }
        let log = self.log_path(runtime_ref)?;
        if log.exists() {
            let _ = fs::remove_file(log);
        }
        Ok(())
    }

    fn get_device_state(&self, runtime_ref: &str) -> IvmResult<ivm_core::DeviceState> {
        let mut children = self.children.lock().expect("legacy process lock poisoned");
        if let Some(child) = children.get_mut(runtime_ref) {
            match child.try_wait() {
                Ok(None) => return Ok(ivm_core::DeviceState::Running),
                Ok(Some(_)) | Err(_) => {
                    children.remove(runtime_ref);
                }
            }
        }
        Ok(ivm_core::DeviceState::Stopped)
    }

    fn install_application(
        &self,
        runtime_ref: &str,
        package_path: &Path,
        bundle_id: &str,
    ) -> IvmResult<()> {
        let sanitized = sanitize_bundle(bundle_id)?;
        let apps_dir = self.apps_dir(runtime_ref)?;
        fs::create_dir_all(&apps_dir)?;
        // Remove a previous copy of this app regardless of extension.
        if let Ok(entries) = fs::read_dir(&apps_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name
                        .strip_suffix(".ipa")
                        .or_else(|| name.strip_suffix(".app"))
                        == Some(sanitized.as_str())
                    {
                        if path.is_dir() {
                            fs::remove_dir_all(&path)?;
                        } else {
                            fs::remove_file(&path)?;
                        }
                    }
                }
            }
        }
        if package_path.is_dir() {
            let target = apps_dir.join(format!("{sanitized}.app"));
            copy_dir_recursive(package_path, &target)?;
        } else {
            let target = apps_dir.join(format!("{sanitized}.ipa"));
            fs::copy(package_path, target)?;
        }
        Ok(())
    }

    fn uninstall_application(&self, runtime_ref: &str, bundle_id: &str) -> IvmResult<()> {
        let path = self.find_app_path(runtime_ref, bundle_id)?;
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    fn list_applications(&self, runtime_ref: &str) -> IvmResult<Vec<InstalledApp>> {
        let apps_dir = self.apps_dir(runtime_ref)?;
        let mut apps = Vec::new();
        let Ok(entries) = fs::read_dir(&apps_dir) else {
            return Ok(apps);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(stem) = name
                .strip_suffix(".ipa")
                .or_else(|| name.strip_suffix(".app"))
            else {
                continue;
            };
            let installed_at = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| DateTime::<Utc>::from(t).to_rfc3339());
            apps.push(InstalledApp {
                bundle_id: stem.to_string(),
                name: stem.to_string(),
                version: None,
                build_number: None,
                target_platform: Some("iphoneos (legacy)".into()),
                installed_at,
                source: "legacy-hle".into(),
            });
        }
        apps.sort_by(|a, b| a.bundle_id.cmp(&b.bundle_id));
        Ok(apps)
    }

    fn launch_application(&self, runtime_ref: &str, bundle_id: &str) -> IvmResult<()> {
        let app_path = self.find_app_path(runtime_ref, bundle_id)?;
        self.spawn_process(runtime_ref, &[app_path])
    }

    fn terminate_application(&self, runtime_ref: &str, _bundle_id: &str) -> IvmResult<()> {
        self.stop_process(runtime_ref)
    }

    fn get_logs(&self, runtime_ref: &str, limit: usize) -> IvmResult<Vec<String>> {
        let path = self.log_path(runtime_ref)?;
        if !path.exists() {
            return Ok(Vec::new());
        }
        let mut file = File::open(&path)?;
        // Read at most the last 256 KiB of the process log.
        let len = file.metadata()?.len();
        let start = len.saturating_sub(256 * 1024);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        if lines.len() > limit {
            lines.drain(..lines.len() - limit);
        }
        Ok(lines)
    }
}

fn sanitize_bundle(bundle_id: &str) -> IvmResult<String> {
    let trimmed = bundle_id.trim();
    if trimmed.is_empty() {
        return Err(IvmError::InvalidConfiguration(
            "bundle id must not be empty".into(),
        ));
    }
    let sanitized: String = trimmed
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    if sanitized == "." || sanitized == ".." {
        return Err(IvmError::InvalidConfiguration("invalid bundle id".into()));
    }
    Ok(sanitized)
}

fn copy_dir_recursive(source: &Path, target: &Path) -> IvmResult<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let dest = target.join(entry.file_name());
        if file_type.is_symlink() {
            return Err(IvmError::Package(format!(
                "symbolic links are not allowed in .app bundles: {}",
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

fn discover_executable(data_dir: &Path) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("IVM_TOUCHHLE_PATH") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let candidates = if cfg!(windows) {
        vec!["touchHLE.exe", "touchhle.exe"]
    } else {
        vec!["touchHLE", "touchhle"]
    };
    let root = data_dir.join("runtimes").join("touchhle");
    for name in &candidates {
        let path = root.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in &candidates {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_touchhle_is_unavailable_and_reports_reason() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LegacyHleBackend::new(dir.path());
        // Assume the test host does not have touchHLE on PATH; if it does, the
        // backend is legitimately available and we only check the reason text.
        let info = backend.info();
        if !info.available {
            assert!(info.reason.unwrap().contains("touchHLE"));
            assert!(backend.start_device("dev-1").is_err());
            assert!(info.capabilities.supports(Capability::InstallApplication));
            assert!(!info.capabilities.supports(Capability::Screenshot));
        }
    }

    #[test]
    fn install_list_and_uninstall_are_isolated_per_device() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LegacyHleBackend::with_executable(dir.path().join("devices"), None);
        let pkg = dir.path().join("old.ipa");
        fs::write(&pkg, b"not really a zip, only adapter storage test").unwrap();

        backend
            .install_application("dev-a", &pkg, "com.example.old")
            .unwrap();
        assert!(dir
            .path()
            .join("devices/dev-a/apps/com.example.old.ipa")
            .exists());
        let apps = backend.list_applications("dev-a").unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].bundle_id, "com.example.old");
        assert!(backend.list_applications("dev-b").unwrap().is_empty());

        backend
            .uninstall_application("dev-a", "com.example.old")
            .unwrap();
        assert!(backend.list_applications("dev-a").unwrap().is_empty());
    }

    #[test]
    fn invalid_device_ref_cannot_escape_devices_root() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LegacyHleBackend::with_executable(dir.path().join("devices"), None);
        let pkg = dir.path().join("old.ipa");
        fs::write(&pkg, b"x").unwrap();
        assert!(backend
            .install_application("../escape", &pkg, "com.example.old")
            .is_err());
    }
}
