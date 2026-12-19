//! Runtime backends.
//!
//! * [`remote_xcode`] talks to the iVM Companion on a Mac, which uses official
//!   Xcode tools (`xcrun simctl`).
//! * [`legacy_hle`] launches a separately installed touchHLE executable for
//!   early 32-bit iPhone OS apps.
//! * [`unavailable`] reports physical-device and local-compatibility runtimes
//!   as unavailable with an explicit reason. No fake engine is provided.

pub mod legacy_hle;
pub mod remote_xcode;
pub mod unavailable;

pub use legacy_hle::LegacyHleBackend;
pub use remote_xcode::{
    HealthResponse, PairResponse, RemoteConfig, RemoteXcodeBackend, validate_base_url,
};
pub use unavailable::UnavailableBackend;
