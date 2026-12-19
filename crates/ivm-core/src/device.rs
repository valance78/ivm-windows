use std::fmt;
use std::str::FromStr;

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{IvmError, IvmResult};

pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Lifecycle states of a virtual device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    Created,
    Provisioning,
    Stopped,
    Starting,
    Booting,
    Running,
    Paused,
    Suspended,
    Stopping,
    Error,
    Disconnected,
    Unsupported,
}

impl DeviceState {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            DeviceState::Starting
                | DeviceState::Booting
                | DeviceState::Running
                | DeviceState::Paused
                | DeviceState::Suspended
                | DeviceState::Stopping
        )
    }

    pub fn is_running(self) -> bool {
        matches!(
            self,
            DeviceState::Running | DeviceState::Paused | DeviceState::Suspended
        )
    }

    /// True when a transition from `self` to `next` is allowed.
    ///
    /// A state may always transition to itself, which makes repeated
    /// idempotent updates safe.
    pub fn can_transition_to(self, next: DeviceState) -> bool {
        use DeviceState::*;
        if self == next {
            return true;
        }
        match self {
            Created => matches!(next, Provisioning | Stopped | Error | Unsupported | Disconnected),
            Provisioning => matches!(next, Stopped | Error | Disconnected | Unsupported),
            Stopped => matches!(
                next,
                Starting | Provisioning | Error | Disconnected | Unsupported | Stopping
            ),
            Starting => matches!(next, Booting | Running | Error | Stopping | Disconnected),
            Booting => matches!(next, Running | Error | Stopping | Disconnected | Suspended),
            Running => matches!(
                next,
                Paused | Suspended | Stopping | Error | Disconnected | Booting
            ),
            Paused => matches!(next, Running | Stopping | Error | Disconnected),
            Suspended => matches!(next, Running | Stopping | Error | Disconnected),
            Stopping => matches!(next, Stopped | Error | Disconnected),
            Error => matches!(next, Starting | Stopping | Stopped | Disconnected | Provisioning),
            Disconnected => matches!(next, Starting | Stopped | Error | Disconnected),
            Unsupported => matches!(next, Provisioning | Stopped | Error | Disconnected),
        }
    }

    /// Returns an error if the transition is not permitted.
    pub fn ensure_transition(self, next: DeviceState) -> IvmResult<()> {
        if self.can_transition_to(next) {
            Ok(())
        } else {
            Err(IvmError::InvalidTransition {
                from: self.to_string(),
                to: next.to_string(),
            })
        }
    }
}

impl fmt::Display for DeviceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            DeviceState::Created => "Created",
            DeviceState::Provisioning => "Provisioning",
            DeviceState::Stopped => "Stopped",
            DeviceState::Starting => "Starting",
            DeviceState::Booting => "Booting",
            DeviceState::Running => "Running",
            DeviceState::Paused => "Paused",
            DeviceState::Suspended => "Suspended",
            DeviceState::Stopping => "Stopping",
            DeviceState::Error => "Error",
            DeviceState::Disconnected => "Disconnected",
            DeviceState::Unsupported => "Unsupported",
        };
        f.write_str(text)
    }
}

impl FromStr for DeviceState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let normalized = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        let state = match normalized.as_str() {
            "created" => DeviceState::Created,
            "provisioning" => DeviceState::Provisioning,
            "stopped" => DeviceState::Stopped,
            "starting" => DeviceState::Starting,
            "booting" => DeviceState::Booting,
            "running" | "booted" => DeviceState::Running,
            "paused" | "shutdown_pending" => DeviceState::Paused,
            "suspended" => DeviceState::Suspended,
            "stopping" => DeviceState::Stopping,
            "error" => DeviceState::Error,
            "disconnected" => DeviceState::Disconnected,
            "unsupported" => DeviceState::Unsupported,
            other => return Err(format!("unknown device state: {other}")),
        };
        Ok(state)
    }
}

/// Available execution backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeKind {
    RemoteXcode,
    PhysicalDevice,
    LegacyHle,
    LocalCompatibility,
}

impl RuntimeKind {
    pub const ALL: [RuntimeKind; 4] = [
        RuntimeKind::RemoteXcode,
        RuntimeKind::PhysicalDevice,
        RuntimeKind::LegacyHle,
        RuntimeKind::LocalCompatibility,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            RuntimeKind::RemoteXcode => "remote-xcode",
            RuntimeKind::PhysicalDevice => "physical-device",
            RuntimeKind::LegacyHle => "legacy-hle",
            RuntimeKind::LocalCompatibility => "local-compatibility",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            RuntimeKind::RemoteXcode => "Remote Xcode Simulator",
            RuntimeKind::PhysicalDevice => "Authorized Physical Device",
            RuntimeKind::LegacyHle => "Legacy HLE Runtime (touchHLE)",
            RuntimeKind::LocalCompatibility => "Local Compatibility Runtime",
        }
    }
}

impl fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.slug())
    }
}

impl FromStr for RuntimeKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "remote-xcode" | "remote" | "xcode" => Ok(RuntimeKind::RemoteXcode),
            "physical-device" | "physical" => Ok(RuntimeKind::PhysicalDevice),
            "legacy-hle" | "legacy" | "touchhle" => Ok(RuntimeKind::LegacyHle),
            "local-compatibility" | "local" => Ok(RuntimeKind::LocalCompatibility),
            other => Err(format!("unknown runtime: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceCategory {
    IPhone,
    IPad,
    Custom,
}

impl fmt::Display for DeviceCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceCategory::IPhone => f.write_str("iPhone"),
            DeviceCategory::IPad => f.write_str("iPad"),
            DeviceCategory::Custom => f.write_str("Custom Device"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl Default for Orientation {
    fn default() -> Self {
        Orientation::Portrait
    }
}

impl fmt::Display for Orientation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Orientation::Portrait => f.write_str("portrait"),
            Orientation::Landscape => f.write_str("landscape"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    Unrestricted,
    Limited,
    Offline,
}

impl Default for NetworkMode {
    fn default() -> Self {
        NetworkMode::Unrestricted
    }
}

/// Visual hardware profile.
///
/// This describes the device shell and display geometry only. For remote
/// simulators the real device type and hardware settings are selected by
/// Xcode/CoreSimulator. `simctl_device_type` is a lookup hint, not a promise
/// that the type exists in a particular Xcode version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub id: String,
    pub name: String,
    pub category: DeviceCategory,
    pub screen_width: u32,
    pub screen_height: u32,
    pub logical_width: u32,
    pub logical_height: u32,
    pub pixel_ratio: f32,
    pub default_orientation: Orientation,
    pub screen_size_inches: f32,
    pub safe_area_top: u32,
    pub safe_area_bottom: u32,
    pub safe_area_left: u32,
    pub safe_area_right: u32,
    pub display_shape: String,
    pub cutout: String,
    pub simctl_device_type: Option<String>,
    pub notes: String,
}

/// Configuration properties controlled by iVM. For a remote runtime some of
/// these are informational only because CoreSimulator controls the hardware;
/// the UI marks them read-only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareConfig {
    pub cpu_cores: u32,
    pub ram_mb: u32,
    pub storage_gb: u32,
    pub graphics_backend: String,
    pub display_resolution: String,
    pub max_fps: u32,
    pub audio_input: bool,
    pub audio_output: bool,
    pub camera: String,
    pub network: NetworkMode,
    pub clipboard_sharing: bool,
    pub keyboard_layout: String,
    pub orientation: Orientation,
    pub scaling: f64,
    pub auto_start: bool,
}

impl Default for HardwareConfig {
    fn default() -> Self {
        Self {
            cpu_cores: 4,
            ram_mb: 4096,
            storage_gb: 32,
            graphics_backend: "runtime-default".into(),
            display_resolution: "profile-native".into(),
            max_fps: 30,
            audio_input: false,
            audio_output: true,
            camera: "none".into(),
            network: NetworkMode::Unrestricted,
            clipboard_sharing: false,
            keyboard_layout: "en-US".into(),
            orientation: Orientation::Portrait,
            scaling: 1.0,
            auto_start: false,
        }
    }
}

impl HardwareConfig {
    pub fn validate(&self) -> IvmResult<()> {
        if !(1..=64).contains(&self.cpu_cores) {
            return Err(IvmError::InvalidConfiguration(
                "cpu_cores must be between 1 and 64".into(),
            ));
        }
        if !(512..=131_072).contains(&self.ram_mb) {
            return Err(IvmError::InvalidConfiguration(
                "ram_mb must be between 512 and 131072".into(),
            ));
        }
        if !(1..=4096).contains(&self.storage_gb) {
            return Err(IvmError::InvalidConfiguration(
                "storage_gb must be between 1 and 4096".into(),
            ));
        }
        if !(1..=120).contains(&self.max_fps) {
            return Err(IvmError::InvalidConfiguration(
                "max_fps must be between 1 and 120".into(),
            ));
        }
        if !(0.25..=3.0).contains(&self.scaling) {
            return Err(IvmError::InvalidConfiguration(
                "scaling must be between 0.25 and 3.0".into(),
            ));
        }
        if self.keyboard_layout.trim().is_empty() {
            return Err(IvmError::InvalidConfiguration(
                "keyboard_layout must not be empty".into(),
            ));
        }
        Ok(())
    }
}

/// A configured virtual device instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model_id: String,
    pub model_name: String,
    pub category: DeviceCategory,
    /// Catalog entry id, for example `ios-27`.
    pub os_version_id: String,
    /// Human-readable version, for example `27.3`.
    pub os_version: String,
    pub runtime: RuntimeKind,
    /// Runtime-owned identifier: simulator UDID for remote-xcode, device id
    /// for legacy-hle, absent for unavailable runtimes.
    pub runtime_ref: Option<String>,
    pub state: DeviceState,
    pub hardware: HardwareConfig,
    pub created_at: String,
    pub updated_at: String,
    pub last_started_at: Option<String>,
    pub last_error: Option<String>,
}

impl Device {
    pub fn validate(&self) -> IvmResult<()> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(IvmError::InvalidConfiguration(
                "device name must contain 1 to 64 characters".into(),
            ));
        }
        if self.model_id.trim().is_empty() || self.model_name.trim().is_empty() {
            return Err(IvmError::InvalidConfiguration(
                "device model must not be empty".into(),
            ));
        }
        if self.os_version_id.trim().is_empty() || self.os_version.trim().is_empty() {
            return Err(IvmError::InvalidConfiguration(
                "OS version must not be empty".into(),
            ));
        }
        uuid::Uuid::parse_str(&self.id)
            .map_err(|_| IvmError::InvalidConfiguration("device id must be a UUID".into()))?;
        self.hardware.validate()
    }
}

/// Application known to the manager or reported by a runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub bundle_id: String,
    pub name: String,
    pub version: Option<String>,
    pub build_number: Option<String>,
    pub target_platform: Option<String>,
    pub installed_at: Option<String>,
    /// `runtime`, `local-db` or another explicit origin.
    pub source: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_machine_allows_expected_flow() {
        let flow = [
            DeviceState::Created,
            DeviceState::Provisioning,
            DeviceState::Stopped,
            DeviceState::Starting,
            DeviceState::Booting,
            DeviceState::Running,
            DeviceState::Stopping,
            DeviceState::Stopped,
        ];
        for pair in flow.windows(2) {
            assert!(
                pair[0].can_transition_to(pair[1]),
                "{} -> {} must be allowed",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn state_machine_rejects_invalid_jump() {
        assert!(!DeviceState::Stopped.can_transition_to(DeviceState::Running));
        assert!(DeviceState::Stopped
            .ensure_transition(DeviceState::Running)
            .is_err());
        assert!(!DeviceState::Running.can_transition_to(DeviceState::Stopped));
    }

    #[test]
    fn state_round_trips_through_strings() {
        for state in [
            DeviceState::Created,
            DeviceState::Provisioning,
            DeviceState::Stopped,
            DeviceState::Starting,
            DeviceState::Booting,
            DeviceState::Running,
            DeviceState::Paused,
            DeviceState::Suspended,
            DeviceState::Stopping,
            DeviceState::Error,
            DeviceState::Disconnected,
            DeviceState::Unsupported,
        ] {
            let parsed: DeviceState = state.to_string().parse().unwrap();
            assert_eq!(state, parsed);
        }
    }

    #[test]
    fn hardware_validation_rejects_bad_values() {
        let mut cfg = HardwareConfig::default();
        assert!(cfg.validate().is_ok());
        cfg.scaling = 4.0;
        assert!(cfg.validate().is_err());
        cfg.scaling = 1.0;
        cfg.cpu_cores = 0;
        assert!(cfg.validate().is_err());
    }
}
