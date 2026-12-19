//! Core domain types for iVM.
//!
//! This crate contains no OS-specific code and no runtime implementations.
//! It defines the shared vocabulary used by the device manager, storage,
//! package inspector, runtime backends, CLI and desktop application.

pub mod capability;
pub mod device;
pub mod diagnostics;
pub mod error;
pub mod os_catalog;
pub mod profiles;
pub mod runtime;

pub use capability::{Capabilities, Capability};
pub use device::{
    Device, DeviceCategory, DeviceProfile, DeviceState, HardwareConfig, InstalledApp,
    NetworkMode, Orientation, RuntimeKind,
};
pub use diagnostics::{DiagnosticItem, DiagnosticReport, DiagnosticStatus, HostMetrics};
pub use error::{IvmError, IvmResult};
pub use os_catalog::{OsAvailability, OsCatalogEntry};
pub use profiles::{find_profile, profiles};
pub use runtime::{
    DeviceMetrics, HistoryEntry, InputEvent, RemoteDevice, RemoteRuntime, RuntimeBackend,
    RuntimeInfo, RuntimeSnapshot, SnapshotKind, SnapshotRecord, unsupported,
};

pub const APP_NAME: &str = "iVM";
pub const APP_FULL_NAME: &str = "iOS Virtual Machine";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
