//! Remote Xcode Simulator backend.
//!
//! The Windows side never talks to simctl directly. It uses the restricted
//! HTTPS/HTTP protocol of iVM Companion running on macOS. Every operation maps
//! to an allow-listed companion endpoint; there is no arbitrary command
//! execution endpoint.

use std::fs;
use std::path::Path;
use std::sync::RwLock;
use std::time::Duration;

use base64::Engine;
use ivm_core::{
    Capabilities, Capability, Device, DeviceState, IvmError, IvmResult, InstalledApp, RemoteDevice,
    RemoteRuntime, RuntimeBackend, RuntimeInfo, RuntimeKind,
};
use reqwest::blocking::Client;
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const REMOTE_UPLOAD_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct RemoteConfig {
    pub base_url: String,
    pub token: String,
    pub client_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub host_name: String,
    pub xcode_version: Option<String>,
    pub macos_version: Option<String>,
    pub companion_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairResponse {
    pub client_id: String,
    pub token: String,
    pub host_name: String,
    pub xcode_version: Option<String>,
    pub macos_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceTypeInfo {
    pub identifier: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
struct RuntimesResponse {
    runtimes: Vec<RemoteRuntime>,
}

#[derive(Debug, Deserialize)]
struct DevicesResponse {
    devices: Vec<RemoteDevice>,
}

#[derive(Debug, Deserialize)]
struct DeviceResponse {
    device: RemoteDevice,
}

#[derive(Debug, Deserialize)]
struct DeviceTypesResponse {
    device_types: Vec<DeviceTypeInfo>,
}

#[derive(Debug, Deserialize)]
struct StateResponse {
    state: String,
}

#[derive(Debug, Deserialize)]
struct RemoteApp {
    bundle_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    build_number: Option<String>,
    #[serde(default)]
    target_platform: Option<String>,
    #[serde(default)]
    installed_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AppsResponse {
    apps: Vec<RemoteApp>,
}

#[derive(Debug, Deserialize)]
struct ScreenshotResponse {
    png_base64: String,
}

#[derive(Debug, Deserialize)]
struct LogsResponse {
    lines: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct OkResponse {
    #[allow(dead_code)]
    ok: bool,
}

/// Validates and normalizes a companion base URL.
pub fn validate_base_url(input: &str) -> IvmResult<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(IvmError::InvalidConfiguration(
            "companion URL must not be empty".into(),
        ));
    }
    let url = Url::parse(trimmed)
        .map_err(|e| IvmError::InvalidConfiguration(format!("invalid companion URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(IvmError::InvalidConfiguration(
            "companion URL must use http:// or https://".into(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(IvmError::InvalidConfiguration(
            "credentials must not be embedded in the companion URL".into(),
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(IvmError::InvalidConfiguration(
            "companion URL must not contain a query or fragment".into(),
        ));
    }
    if url.host_str().is_none() {
        return Err(IvmError::InvalidConfiguration(
            "companion URL has no host".into(),
        ));
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

fn validate_segment(value: &str, what: &str) -> IvmResult<()> {
    if value.is_empty()
        || value.len() > 200
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(IvmError::InvalidConfiguration(format!(
            "invalid {what} identifier"
        )));
    }
    Ok(())
}

fn build_http_client() -> IvmResult<Client> {
    Client::builder()
        .timeout(Duration::from_secs(180))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("iVM/{}", ivm_core::APP_VERSION))
        .build()
        .map_err(|e| IvmError::Connection(format!("cannot create HTTP client: {e}")))
}

fn http_json<T: DeserializeOwned>(
    client: &Client,
    base_url: &str,
    token: Option<&str>,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> IvmResult<T> {
    let url = format!("{base_url}{path}");
    let mut request = client.request(method, &url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .map_err(|e| map_transport_error(&url, e))?;
    let status = response.status();
    let text = response
        .text()
        .map_err(|e| IvmError::Connection(format!("cannot read companion response: {e}")))?;
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.as_str())
                    .map(str::to_owned)
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    status
                        .canonical_reason()
                        .unwrap_or("unknown error")
                        .to_string()
                } else {
                    trimmed.chars().take(400).collect()
                }
            });
        return Err(match status.as_u16() {
            401 | 403 => IvmError::Connection(format!(
                "companion rejected authorization ({status}): {detail}"
            )),
            404 => IvmError::NotFound(format!("companion endpoint: {detail}")),
            _ => IvmError::Runtime(format!("companion error ({status}): {detail}")),
        });
    }
    if text.trim().is_empty() {
        return serde_json::from_str("{}").map_err(|e| IvmError::Connection(e.to_string()));
    }
    serde_json::from_str(&text).map_err(|e| {
        IvmError::Connection(format!("invalid JSON response from companion: {e}"))
    })
}

fn map_transport_error(url: &str, error: reqwest::Error) -> IvmError {
    if error.is_timeout() {
        IvmError::Connection(format!("connection timed out: {url}"))
    } else if error.is_connect() {
        IvmError::Connection(format!(
            "cannot reach companion at {url}. Check the URL, the SSH tunnel or the HTTPS listener."
        ))
    } else {
        IvmError::Connection(format!("transport error: {error}"))
    }
}

fn map_remote_state(state: &str) -> DeviceState {
    match state.trim().to_ascii_lowercase().as_str() {
        "creating" => DeviceState::Provisioning,
        "shutdown" | "shut down" => DeviceState::Stopped,
        "booting" => DeviceState::Starting,
        "booted" => DeviceState::Running,
        "shutting down" | "shuttingdown" => DeviceState::Stopping,
        "error" => DeviceState::Error,
        _ => DeviceState::Error,
    }
}

pub struct RemoteXcodeBackend {
    config: RwLock<Option<RemoteConfig>>,
    http: Client,
}

impl RemoteXcodeBackend {
    pub fn new() -> Self {
        Self {
            config: RwLock::new(None),
            http: build_http_client().expect("HTTP client construction should not fail"),
        }
    }

    pub fn set_config(&self, config: Option<RemoteConfig>) {
        *self.config.write().expect("runtime config lock poisoned") = config;
    }

    pub fn config_snapshot(&self) -> Option<RemoteConfig> {
        self.config.read().expect("runtime config lock poisoned").clone()
    }

    pub fn is_configured(&self) -> bool {
        self.config_snapshot().is_some()
    }

    fn require_config(&self) -> IvmResult<RemoteConfig> {
        self.config_snapshot().ok_or_else(|| {
            IvmError::RuntimeUnavailable(
                "No Mac companion is connected. Add a connection in Connections and pair it with iVM Companion."
                    .into(),
            )
        })
    }

    fn with_auth<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> IvmResult<T> {
        let config = self.require_config()?;
        http_json(&self.http, &config.base_url, Some(&config.token), method, path, body)
    }

    /// Exchanges a one-time pairing code for a client token.
    pub fn pair(base_url: &str, pairing_code: &str, client_name: &str) -> IvmResult<PairResponse> {
        let base = validate_base_url(base_url)?;
        let client = build_http_client()?;
        http_json(
            &client,
            &base,
            None,
            Method::POST,
            "/v1/pair",
            Some(json!({ "code": pairing_code.trim(), "client_name": client_name.trim() })),
        )
    }

    pub fn health(&self) -> IvmResult<HealthResponse> {
        self.with_auth(Method::GET, "/v1/health", None)
    }

    /// Asks the companion to revoke the current client token.
    pub fn revoke_current_client(&self) -> IvmResult<()> {
        let _: OkResponse = self.with_auth(Method::POST, "/v1/revoke", None)?;
        Ok(())
    }

    pub fn device_types(&self) -> IvmResult<Vec<DeviceTypeInfo>> {
        let response: DeviceTypesResponse = self.with_auth(Method::GET, "/v1/devicetypes", None)?;
        Ok(response.device_types)
    }

    fn device_path(udid: &str) -> IvmResult<String> {
        validate_segment(udid, "device")?;
        Ok(format!("/v1/devices/{udid}"))
    }
}

impl Default for RemoteXcodeBackend {
    fn default() -> Self {
        Self::new()
    }
}

pub fn remote_capabilities() -> Capabilities {
    [
        Capability::ListRuntimeDevices,
        Capability::ListRuntimes,
        Capability::CreateDevice,
        Capability::DeleteDevice,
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
        Capability::Screenshot,
        Capability::Logs,
    ]
    .into_iter()
    .collect()
}

impl RuntimeBackend for RemoteXcodeBackend {
    fn info(&self) -> RuntimeInfo {
        let configured = self.is_configured();
        RuntimeInfo {
            kind: RuntimeKind::RemoteXcode,
            name: RuntimeKind::RemoteXcode.display_name().into(),
            description: "Runs devices on a Mac through official Xcode Simulator tools (xcrun simctl) using iVM Companion."
                .into(),
            available: configured,
            runtime_version: None,
            reason: if configured {
                Some("Configured. Connection and installed runtimes are checked on each operation.".into())
            } else {
                Some("No companion connection is configured.".into())
            },
            transport: "HTTPS, or HTTP over a local SSH tunnel".into(),
            capabilities: remote_capabilities(),
        }
    }

    fn probe(&self) -> IvmResult<()> {
        self.health().map(|_| ())
    }

    fn list_runtimes(&self) -> IvmResult<Vec<RemoteRuntime>> {
        let response: RuntimesResponse = self.with_auth(Method::GET, "/v1/runtimes", None)?;
        Ok(response.runtimes)
    }

    fn list_remote_devices(&self) -> IvmResult<Vec<RemoteDevice>> {
        let response: DevicesResponse = self.with_auth(Method::GET, "/v1/devices", None)?;
        Ok(response.devices)
    }

    fn create_device(&self, device: &Device) -> IvmResult<Option<String>> {
        let profile = ivm_core::find_profile(&device.model_id).ok_or_else(|| {
            IvmError::InvalidConfiguration(format!("unknown device profile {}", device.model_id))
        })?;
        let device_type = profile.simctl_device_type.ok_or_else(|| {
            IvmError::InvalidConfiguration(
                "This profile has no Xcode device type mapping. Choose an iPhone or iPad profile for Remote Xcode."
                    .into(),
            )
        })?;
        let response: DeviceResponse = self.with_auth(
            Method::POST,
            "/v1/devices",
            Some(json!({
                "name": device.name,
                "device_type_identifier": device_type,
                "model_id": device.model_id
            })),
        )?;
        Ok(Some(response.device.udid))
    }

    fn delete_device(&self, runtime_ref: &str) -> IvmResult<()> {
        let path = Self::device_path(runtime_ref)?;
        let _: OkResponse = self.with_auth(Method::DELETE, &path, None)?;
        Ok(())
    }

    fn start_device(&self, runtime_ref: &str) -> IvmResult<()> {
        let path = format!("{}/start", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn stop_device(&self, runtime_ref: &str) -> IvmResult<()> {
        let path = format!("{}/shutdown", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn restart_device(&self, runtime_ref: &str) -> IvmResult<()> {
        let path = format!("{}/reboot", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn cold_boot_device(&self, runtime_ref: &str) -> IvmResult<()> {
        let path = format!("{}/cold-boot", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn reset_data(&self, runtime_ref: &str) -> IvmResult<()> {
        let path = format!("{}/erase", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn get_device_state(&self, runtime_ref: &str) -> IvmResult<DeviceState> {
        let path = format!("{}/state", Self::device_path(runtime_ref)?);
        let response: StateResponse = self.with_auth(Method::GET, &path, None)?;
        Ok(map_remote_state(&response.state))
    }

    fn install_application(
        &self,
        runtime_ref: &str,
        package_path: &Path,
        _bundle_id: &str,
    ) -> IvmResult<()> {
        let metadata = fs::metadata(package_path)?;
        if metadata.len() > REMOTE_UPLOAD_LIMIT {
            return Err(IvmError::Package(format!(
                "package is {} bytes; the remote upload limit is {} bytes",
                metadata.len(),
                REMOTE_UPLOAD_LIMIT
            )));
        }
        let file_name = package_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "package.ipa".into());
        let bytes = fs::read(package_path)?;
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let path = format!("{}/install", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(
            Method::POST,
            &path,
            Some(json!({ "file_name": file_name, "data_base64": data_base64 })),
        )?;
        Ok(())
    }

    fn uninstall_application(&self, runtime_ref: &str, bundle_id: &str) -> IvmResult<()> {
        validate_segment(bundle_id, "bundle")?;
        let path = format!("{}/apps/{bundle_id}", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::DELETE, &path, None)?;
        Ok(())
    }

    fn list_applications(&self, runtime_ref: &str) -> IvmResult<Vec<InstalledApp>> {
        let path = format!("{}/apps", Self::device_path(runtime_ref)?);
        let response: AppsResponse = self.with_auth(Method::GET, &path, None)?;
        Ok(response
            .apps
            .into_iter()
            .map(|app| InstalledApp {
                name: app.name.unwrap_or_else(|| app.bundle_id.clone()),
                bundle_id: app.bundle_id,
                version: app.version,
                build_number: app.build_number,
                target_platform: app.target_platform,
                installed_at: app.installed_at,
                source: "runtime".into(),
            })
            .collect())
    }

    fn launch_application(&self, runtime_ref: &str, bundle_id: &str) -> IvmResult<()> {
        validate_segment(bundle_id, "bundle")?;
        let path = format!("{}/apps/{bundle_id}/launch", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn terminate_application(&self, runtime_ref: &str, bundle_id: &str) -> IvmResult<()> {
        validate_segment(bundle_id, "bundle")?;
        let path = format!("{}/apps/{bundle_id}/terminate", Self::device_path(runtime_ref)?);
        let _: OkResponse = self.with_auth(Method::POST, &path, None)?;
        Ok(())
    }

    fn capture_screenshot(&self, runtime_ref: &str) -> IvmResult<Vec<u8>> {
        let path = format!("{}/screenshot", Self::device_path(runtime_ref)?);
        let response: ScreenshotResponse = self.with_auth(Method::GET, &path, None)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(response.png_base64.trim())
            .map_err(|e| IvmError::Runtime(format!("invalid screenshot base64: {e}")))?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(IvmError::Runtime(
                "companion returned data that is not a PNG image".into(),
            ));
        }
        Ok(bytes)
    }

    fn get_logs(&self, runtime_ref: &str, limit: usize) -> IvmResult<Vec<String>> {
        let capped = limit.clamp(1, 2000);
        let path = format!("{}/logs?limit={capped}", Self::device_path(runtime_ref)?);
        let response: LogsResponse = self.with_auth(Method::GET, &path, None)?;
        Ok(response.lines.into_iter().take(capped).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_validation_rejects_unsafe_forms() {
        assert_eq!(
            validate_base_url("https://mac.local:9443/").unwrap(),
            "https://mac.local:9443"
        );
        assert!(validate_base_url("ftp://mac.local").is_err());
        assert!(validate_base_url("https://user:pass@mac.local").is_err());
        assert!(validate_base_url("https://mac.local?x=1").is_err());
        assert!(validate_base_url("not a url").is_err());
    }

    #[test]
    fn segment_validation_blocks_path_injection() {
        assert!(validate_segment("ABCD-1234", "device").is_ok());
        assert!(validate_segment("../etc/passwd", "device").is_err());
        assert!(validate_segment("a/b", "device").is_err());
        assert!(validate_segment("", "device").is_err());
    }

    #[test]
    fn simctl_states_map_to_lifecycle_states() {
        assert_eq!(map_remote_state("Booted"), DeviceState::Running);
        assert_eq!(map_remote_state("Shutdown"), DeviceState::Stopped);
        assert_eq!(map_remote_state("Booting"), DeviceState::Starting);
        assert_eq!(map_remote_state("Shutting Down"), DeviceState::Stopping);
        assert_eq!(map_remote_state("Creating"), DeviceState::Provisioning);
    }

    #[test]
    fn unconfigured_backend_is_unavailable_and_never_fakes_ops() {
        let backend = RemoteXcodeBackend::new();
        let info = backend.info();
        assert!(!info.available);
        assert!(info.capabilities.supports(Capability::StartDevice));
        let error = backend.start_device("ABC-123").unwrap_err();
        assert!(matches!(error, IvmError::RuntimeUnavailable(_)));
    }
}
