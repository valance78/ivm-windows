//! Host integration: data directory, real host diagnostics, secret storage,
//! file manager integration and Windows desktop shortcuts.
//!
//! The crate compiles on Linux/macOS for development and tests. Windows-only
//! operations return a clear `UnsupportedPlatform` error elsewhere.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ivm_core::device::now_rfc3339;
use ivm_core::{
    DiagnosticItem, DiagnosticReport, DiagnosticStatus, HostMetrics, IvmError, IvmResult,
};
use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};

/// Default iVM data directory.
///
/// `IVM_DATA_DIR` overrides the default for portable installs and tests.
/// Windows default: `%LOCALAPPDATA%\\iVM`.
pub fn default_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("IVM_DATA_DIR") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("iVM");
        }
    }
    dirs::data_local_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("iVM")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub removable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostSnapshot {
    pub os_name: String,
    pub os_version: String,
    pub kernel_version: String,
    pub host_name: String,
    pub architecture: String,
    pub cpu_cores: usize,
    pub total_memory_mb: u64,
    pub used_memory_mb: u64,
    pub disks: Vec<DiskInfo>,
    pub gpu: Option<String>,
    pub sampled_at: String,
}

#[cfg(windows)]
pub fn host_platform_name() -> &'static str {
    "Windows"
}

#[cfg(target_os = "macos")]
pub fn host_platform_name() -> &'static str {
    "macOS"
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn host_platform_name() -> &'static str {
    "Linux"
}

/// Samples real host CPU/RAM. CPU usage needs two samples separated by
/// sysinfo's minimum interval.
pub fn host_metrics() -> HostMetrics {
    let mut system = System::new_all();
    system.refresh_cpu_usage();
    let interval = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.min(Duration::from_millis(300));
    std::thread::sleep(interval);
    system.refresh_cpu_usage();
    system.refresh_memory();
    let total = system.total_memory() / (1024 * 1024);
    let used = system.used_memory() / (1024 * 1024);
    HostMetrics {
        source: format!("{} host (iVM machine)", host_platform_name()),
        cpu_percent: (system.global_cpu_usage() * 10.0).round() / 10.0,
        used_memory_mb: used,
        total_memory_mb: total,
        sampled_at: now_rfc3339(),
    }
}

pub fn host_snapshot() -> HostSnapshot {
    let mut system = System::new_all();
    system.refresh_memory();
    let disks = Disks::new_with_refreshed_list()
        .iter()
        .map(|disk| DiskInfo {
            name: disk.name().to_string_lossy().into_owned(),
            mount_point: disk.mount_point().to_string_lossy().into_owned(),
            total_bytes: disk.total_space(),
            available_bytes: disk.available_space(),
            removable: disk.is_removable(),
        })
        .collect();
    HostSnapshot {
        os_name: System::name().unwrap_or_else(|| host_platform_name().into()),
        os_version: System::os_version().unwrap_or_else(|| "unknown".into()),
        kernel_version: System::kernel_version().unwrap_or_else(|| "unknown".into()),
        host_name: System::host_name().unwrap_or_else(|| "unknown".into()),
        architecture: std::env::consts::ARCH.into(),
        cpu_cores: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or_else(|_| system.cpus().len()),
        total_memory_mb: system.total_memory() / (1024 * 1024),
        used_memory_mb: system.used_memory() / (1024 * 1024),
        disks,
        gpu: gpu_name(),
        sampled_at: now_rfc3339(),
    }
}

/// Free bytes on the filesystem that contains `path` (or its nearest parent).
pub fn available_space(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            return None;
        }
    }
    let disks = Disks::new_with_refreshed_list();
    let probe_str = probe.to_string_lossy();
    disks
        .iter()
        .filter(|d| probe_str.starts_with(&d.mount_point().to_string_lossy().trim_end_matches(['/', '\\'])))
        .max_by_key(|d| d.mount_point().to_string_lossy().len())
        .map(|d| d.available_space())
}

/// Returns the GPU name reported by the host, if it can be queried.
pub fn gpu_name() -> Option<String> {
    #[cfg(windows)]
    {
        let output = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_VideoController | Select-Object -First 1 -ExpandProperty Name)",
            ])
            .output()
            .ok()?;
        if output.status.success() {
            let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        if let Ok(entries) = fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("card") && !name.contains('-') {
                    let vendor = fs::read_to_string(entry.path().join("device/vendor")).unwrap_or_default();
                    let device = fs::read_to_string(entry.path().join("device/device")).unwrap_or_default();
                    if !vendor.trim().is_empty() {
                        return Some(format!("DRM {} (vendor {} device {})", name, vendor.trim(), device.trim()));
                    }
                }
            }
        }
        let output = Command::new("lspci").output().ok()?;
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            let gpu_lines: Vec<&str> = text
                .lines()
                .filter(|l| l.contains("VGA compatible controller") || l.contains("3D controller"))
                .collect();
            if !gpu_lines.is_empty() {
                return Some(gpu_lines.join("; "));
            }
        }
        None
    }
}

pub fn webview2_status() -> (DiagnosticStatus, String) {
    #[cfg(windows)]
    {
        let mut roots = Vec::new();
        if let Some(pf) = std::env::var_os("ProgramFiles(x86)") {
            roots.push(PathBuf::from(pf));
        }
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            roots.push(PathBuf::from(pf));
        }
        for root in roots {
            let base = root.join("Microsoft").join("EdgeWebView").join("Application");
            if let Ok(entries) = fs::read_dir(&base) {
                let versions: Vec<String> = entries
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                if !versions.is_empty() {
                    return (
                        DiagnosticStatus::Pass,
                        format!("WebView2 Runtime found in {} ({})", base.display(), versions.join(", ")),
                    );
                }
            }
        }
        (
            DiagnosticStatus::Fail,
            "WebView2 Runtime was not found in the standard installation directories. The installer can run Microsoft's official bootstrapper."
                .into(),
        )
    }
    #[cfg(not(windows))]
    {
        (
            DiagnosticStatus::Info,
            "Not applicable on this host: WebView2 is used by the Windows desktop build."
                .into(),
        )
    }
}

/// Builds a diagnostics report from real host probes plus caller-supplied
/// runtime/connection checks.
pub fn collect_diagnostics(extra: Vec<DiagnosticItem>) -> DiagnosticReport {
    let snap = host_snapshot();
    let mut items = vec![
        DiagnosticItem {
            name: "Operating System".into(),
            status: DiagnosticStatus::Pass,
            detail: format!("{} {} (kernel {}) on {}", snap.os_name, snap.os_version, snap.kernel_version, snap.host_name),
        },
        DiagnosticItem {
            name: "CPU Architecture".into(),
            status: DiagnosticStatus::Pass,
            detail: format!("{} ({} logical cores reported)", snap.architecture, snap.cpu_cores),
        },
        DiagnosticItem {
            name: "RAM".into(),
            status: if snap.total_memory_mb < 4096 { DiagnosticStatus::Warn } else { DiagnosticStatus::Pass },
            detail: format!("{} MiB total, {} MiB in use at sampling time", snap.total_memory_mb, snap.used_memory_mb),
        },
    ];

    match available_space(&default_data_dir()) {
        Some(free) => {
            let gib = free as f64 / 1024.0 / 1024.0 / 1024.0;
            items.push(DiagnosticItem {
                name: "Available Storage".into(),
                status: if free < 2 * 1024 * 1024 * 1024 { DiagnosticStatus::Warn } else { DiagnosticStatus::Pass },
                detail: format!("{:.1} GiB free on the iVM data volume", gib),
            });
        }
        None => items.push(DiagnosticItem {
            name: "Available Storage".into(),
            status: DiagnosticStatus::Warn,
            detail: "Could not determine free space for the iVM data volume".into(),
        }),
    }

    items.push(DiagnosticItem {
        name: "GPU".into(),
        status: if snap.gpu.is_some() { DiagnosticStatus::Pass } else { DiagnosticStatus::Info },
        detail: snap.gpu.clone().unwrap_or_else(|| "No GPU name reported by the host query".into()),
    });

    #[cfg(windows)]
    {
        let d3d11 = Path::new(r"C:\Windows\System32\d3d11.dll").exists();
        let d3d12 = Path::new(r"C:\Windows\System32\d3d12.dll").exists();
        items.push(DiagnosticItem {
            name: "Direct3D".into(),
            status: if d3d11 || d3d12 { DiagnosticStatus::Pass } else { DiagnosticStatus::Warn },
            detail: format!("d3d11.dll present: {d3d11}; d3d12.dll present: {d3d12}. iVM's device preview uses WebView2, not a custom Direct3D renderer."),
        });
    }
    #[cfg(not(windows))]
    {
        items.push(DiagnosticItem {
            name: "Direct3D".into(),
            status: DiagnosticStatus::Info,
            detail: "Not applicable on this host. Direct3D is a Windows API.".into(),
        });
    }

    items.push(DiagnosticItem {
        name: "Vulkan".into(),
        status: DiagnosticStatus::Info,
        detail: "Vulkan is not used by the current iVM runtime backends.".into(),
    });

    let (webview_status, webview_detail) = webview2_status();
    items.push(DiagnosticItem {
        name: "WebView2 Runtime".into(),
        status: webview_status,
        detail: webview_detail,
    });

    items.extend(extra);
    DiagnosticReport {
        generated_at: now_rfc3339(),
        items,
    }
}

// ---------------------------------------------------------------------------
// Secret storage
// ---------------------------------------------------------------------------

/// Connection secrets. On Windows values live in Windows Credential Manager.
/// On other hosts (development/tests) they live in a 0600 JSON file under the
/// data directory. Secrets are never written to the SQLite database or logs.
pub struct SecretStore {
    data_dir: PathBuf,
    service: String,
}

impl SecretStore {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            service: "iVM".into(),
        }
    }

    pub fn backend_name(&self) -> &'static str {
        #[cfg(windows)]
        {
            "Windows Credential Manager"
        }
        #[cfg(not(windows))]
        {
            "local permission-restricted file (development fallback)"
        }
    }

    #[cfg(windows)]
    fn entry(&self, key: &str) -> IvmResult<keyring::Entry> {
        keyring::Entry::new(&self.service, key)
            .map_err(|e| IvmError::Storage(format!("credential store error: {e}")))
    }

    pub fn set(&self, key: &str, value: &str) -> IvmResult<()> {
        #[cfg(windows)]
        {
            self.entry(key)?
                .set_password(value)
                .map_err(|e| IvmError::Storage(format!("cannot store secret: {e}")))
        }
        #[cfg(not(windows))]
        {
            let mut map = self.read_file()?;
            map.insert(key.to_string(), value.to_string());
            self.write_file(&map)
        }
    }

    pub fn get(&self, key: &str) -> IvmResult<Option<String>> {
        #[cfg(windows)]
        {
            match self.entry(key)?.get_password() {
                Ok(value) => Ok(Some(value)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(IvmError::Storage(format!("cannot read secret: {e}"))),
            }
        }
        #[cfg(not(windows))]
        {
            Ok(self.read_file()?.remove(key))
        }
    }

    pub fn delete(&self, key: &str) -> IvmResult<()> {
        #[cfg(windows)]
        {
            match self.entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(IvmError::Storage(format!("cannot delete secret: {e}"))),
            }
        }
        #[cfg(not(windows))]
        {
            let mut map = self.read_file()?;
            map.remove(key);
            self.write_file(&map)
        }
    }

    #[cfg(not(windows))]
    fn secret_file(&self) -> PathBuf {
        self.data_dir.join("secrets.dev.json")
    }

    #[cfg(not(windows))]
    fn read_file(&self) -> IvmResult<std::collections::BTreeMap<String, String>> {
        let path = self.secret_file();
        if !path.exists() {
            return Ok(Default::default());
        }
        let bytes = fs::read(&path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| IvmError::Storage(format!("cannot parse local secret file: {e}")))
    }

    #[cfg(not(windows))]
    fn write_file(&self, map: &std::collections::BTreeMap<String, String>) -> IvmResult<()> {
        fs::create_dir_all(&self.data_dir)?;
        let path = self.secret_file();
        fs::write(&path, serde_json::to_vec_pretty(map)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Shell integration
// ---------------------------------------------------------------------------

pub fn open_in_file_manager(path: &Path) -> IvmResult<()> {
    if !path.exists() {
        return Err(IvmError::NotFound(format!("path {}", path.display())));
    }
    #[cfg(windows)]
    {
        Command::new("explorer.exe").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

/// Creates a `.lnk` shortcut on the current user's desktop. Windows only.
pub fn create_desktop_shortcut(
    name: &str,
    target: &Path,
    arguments: &str,
    description: &str,
) -> IvmResult<String> {
    #[cfg(windows)]
    {
        let safe_name = escape_ps(name);
        let safe_target = escape_ps(&target.to_string_lossy());
        let safe_args = escape_ps(arguments);
        let safe_desc = escape_ps(description);
        let script = format!(
            "$desktop=[Environment]::GetFolderPath('Desktop');\
             $path=Join-Path $desktop '{safe_name}.lnk';\
             $shell=New-Object -ComObject WScript.Shell;\
             $shortcut=$shell.CreateShortcut($path);\
             $shortcut.TargetPath='{safe_target}';\
             $shortcut.Arguments='{safe_args}';\
             $shortcut.Description='{safe_desc}';\
             $shortcut.WorkingDirectory=Split-Path -Parent '{safe_target}';\
             $shortcut.Save();\
             Write-Output $path"
        );
        let output = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()?;
        if !output.status.success() {
            return Err(IvmError::UnsupportedPlatform(format!(
                "PowerShell could not create the shortcut: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (name, target, arguments, description);
        Err(IvmError::UnsupportedPlatform(
            "desktop shortcuts are implemented for Windows only".into(),
        ))
    }
}

fn escape_ps(value: &str) -> String {
    value.replace('\'', "''")
}

/// Runs a short blocking TCP reachability probe. Used by diagnostics.
pub fn tcp_reachable(host: &str, port: u16, timeout: Duration) -> bool {
    use std::net::ToSocketAddrs;
    let started = Instant::now();
    let Ok(addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    for addr in addrs {
        if started.elapsed() >= timeout {
            break;
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        if std::net::TcpStream::connect_timeout(&addr, remaining).is_ok() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_can_be_overridden() {
        let previous = std::env::var_os("IVM_DATA_DIR");
        std::env::set_var("IVM_DATA_DIR", "/tmp/ivm-test-override");
        assert_eq!(default_data_dir(), PathBuf::from("/tmp/ivm-test-override"));
        match previous {
            Some(v) => std::env::set_var("IVM_DATA_DIR", v),
            None => std::env::remove_var("IVM_DATA_DIR"),
        }
    }

    #[test]
    fn host_metrics_are_real_and_bounded() {
        let metrics = host_metrics();
        assert!(metrics.total_memory_mb > 0);
        assert!(metrics.used_memory_mb <= metrics.total_memory_mb);
        assert!((0.0..=100.0).contains(&metrics.cpu_percent));
        assert!(metrics.source.contains("host"));
    }

    #[test]
    fn diagnostics_report_includes_webview2_and_os() {
        let report = collect_diagnostics(vec![DiagnosticItem {
            name: "Connected Hosts".into(),
            status: DiagnosticStatus::Info,
            detail: "none".into(),
        }]);
        assert!(report.items.iter().any(|i| i.name == "WebView2 Runtime"));
        assert!(report.items.iter().any(|i| i.name == "Operating System"));
        assert!(report.items.iter().any(|i| i.name == "CPU Architecture"));
        assert!(report.items.iter().any(|i| i.name == "Connected Hosts"));
    }

    #[test]
    fn secret_store_round_trip_on_dev_host() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::new(dir.path());
        assert_eq!(store.get("key").unwrap(), None);
        store.set("key", "value").unwrap();
        assert_eq!(store.get("key").unwrap().as_deref(), Some("value"));
        store.delete("key").unwrap();
        assert_eq!(store.get("key").unwrap(), None);
    }
}
