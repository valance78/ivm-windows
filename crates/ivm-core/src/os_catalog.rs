use serde::{Deserialize, Serialize};

use crate::device::RuntimeKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsAvailability {
    /// An official Apple runtime can be used through a connected Xcode host.
    RemoteRuntimeRequired,
    /// Only early 32-bit iPhone OS versions can run, through touchHLE.
    LegacyHleOnly,
    /// No known legal execution path is available to iVM.
    NotAvailable,
}

/// Catalog entry describing an OS version and the only legal path to run it.
///
/// Entries are a knowledge snapshot, not a claim that a runtime is installed.
/// Installed runtimes are always discovered from the connected backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub major_version: String,
    pub exact_version: String,
    pub build_number: Option<String>,
    pub release_date: Option<String>,
    pub availability: OsAvailability,
    pub engine: RuntimeKind,
    pub supported_devices: String,
    pub requirements: String,
    pub incompatibility_reason: Option<String>,
    pub download_size_bytes: Option<u64>,
    pub official_source: String,
    pub notes: String,
}

const APPLE_RELEASES: &str = "https://developer.apple.com/news/releases/";
const APPLE_SIMCTL: &str = "https://developer.apple.com/documentation/xcode-release-notes/xcode-27-release-notes";

/// Returns the OS catalog verified on 2026-12-19.
///
/// Apple released iOS 27.3 (24C69) and Xcode 27.3 (27C47) on 2026-12-14.
/// Xcode 27.3 requires macOS Tahoe 26.6 or later and supports Simulator
/// runtimes for iOS 17 and later. Older runtimes require a matching Xcode.
pub fn os_catalog() -> Vec<OsCatalogEntry> {
    vec![
        OsCatalogEntry {
            id: "ios-27".into(),
            display_name: "iOS 27".into(),
            major_version: "27".into(),
            exact_version: "27.3".into(),
            build_number: Some("24C69".into()),
            release_date: Some("2026-12-14".into()),
            availability: OsAvailability::RemoteRuntimeRequired,
            engine: RuntimeKind::RemoteXcode,
            supported_devices: "iPhone 11 and later; iPad models supported by iPadOS 27.3".into(),
            requirements: "Mac with macOS Tahoe 26.6+, Xcode 27.3 and an official iOS 27.3 Simulator runtime. Use the iVM Companion.".into(),
            incompatibility_reason: Some("No local iOS 27 emulation exists on Windows. Apple's runtime and frameworks require a Mac with Xcode.".into()),
            download_size_bytes: None,
            official_source: APPLE_RELEASES.into(),
            notes: "Exact version and build from Apple's release list (2026-12-14). No download is offered by iVM; install runtimes in Xcode.".into(),
        },
        OsCatalogEntry {
            id: "ios-26".into(),
            display_name: "iOS 26".into(),
            major_version: "26".into(),
            exact_version: "26.7.4".into(),
            build_number: None,
            release_date: Some("2026-12-14".into()),
            availability: OsAvailability::RemoteRuntimeRequired,
            engine: RuntimeKind::RemoteXcode,
            supported_devices: "Depends on the installed Xcode Simulator runtime.".into(),
            requirements: "Mac with Xcode 26 or later and an official iOS 26 Simulator runtime.".into(),
            incompatibility_reason: Some("Requires a Mac with an installed iOS 26 Simulator runtime.".into()),
            download_size_bytes: None,
            official_source: APPLE_RELEASES.into(),
            notes: "Apple lists iOS 26.7.4 as released on 2026-12-14. Build number is shown only when reported by a connected runtime.".into(),
        },
        OsCatalogEntry {
            id: "ios-18".into(),
            display_name: "iOS 18".into(),
            major_version: "18".into(),
            exact_version: "18.x".into(),
            build_number: None,
            release_date: None,
            availability: OsAvailability::RemoteRuntimeRequired,
            engine: RuntimeKind::RemoteXcode,
            supported_devices: "Depends on the installed Xcode Simulator runtime.".into(),
            requirements: "Mac with Xcode 16 or later and the official iOS 18 Simulator runtime.".into(),
            incompatibility_reason: Some("Requires a Mac with an installed iOS 18 Simulator runtime.".into()),
            download_size_bytes: None,
            official_source: APPLE_RELEASES.into(),
            notes: "Exact installed version and build are read from the connected runtime list.".into(),
        },
        OsCatalogEntry {
            id: "ios-17".into(),
            display_name: "iOS 17".into(),
            major_version: "17".into(),
            exact_version: "17.x".into(),
            build_number: None,
            release_date: None,
            availability: OsAvailability::RemoteRuntimeRequired,
            engine: RuntimeKind::RemoteXcode,
            supported_devices: "Depends on the installed Xcode Simulator runtime.".into(),
            requirements: "Mac with Xcode 15 or later and the official iOS 17 Simulator runtime. Xcode 27.3 still supports the iOS 17 simulator.".into(),
            incompatibility_reason: Some("Requires a Mac with an installed iOS 17 Simulator runtime.".into()),
            download_size_bytes: None,
            official_source: APPLE_SIMCTL.into(),
            notes: "Minimum Simulator runtime supported by Xcode 27.3 according to Apple's support table.".into(),
        },
        OsCatalogEntry {
            id: "ios-16".into(),
            display_name: "iOS 16".into(),
            major_version: "16".into(),
            exact_version: "16.x".into(),
            build_number: None,
            release_date: None,
            availability: OsAvailability::RemoteRuntimeRequired,
            engine: RuntimeKind::RemoteXcode,
            supported_devices: "Depends on the installed Xcode Simulator runtime.".into(),
            requirements: "Mac with a matching older Xcode (Xcode 14/15 era) and the official iOS 16 Simulator runtime.".into(),
            incompatibility_reason: Some("Requires an older Xcode with an installed iOS 16 Simulator runtime; Xcode 27.3 supports Simulator runtimes from iOS 17.".into()),
            download_size_bytes: None,
            official_source: APPLE_SIMCTL.into(),
            notes: "Only offered when a connected Mac reports an iOS 16 runtime installed.".into(),
        },
        OsCatalogEntry {
            id: "legacy-ios".into(),
            display_name: "Legacy iOS".into(),
            major_version: "2-4".into(),
            exact_version: "iPhone OS 2.x, 3.x and iOS 4.0.x".into(),
            build_number: None,
            release_date: None,
            availability: OsAvailability::LegacyHleOnly,
            engine: RuntimeKind::LegacyHle,
            supported_devices: "32-bit iPhone/iPod touch/iPad apps built for iPhone OS 2.x-3.x and iOS 4.0.x only.".into(),
            requirements: "User-supplied touchHLE executable (v0.3.0 or compatible). Not bundled with iVM. 64-bit iOS is never supported by touchHLE.".into(),
            incompatibility_reason: Some("Not a modern iOS runtime. Most early apps do not work; 64-bit apps and iOS 4.1+ are not supported.".into()),
            download_size_bytes: None,
            official_source: "https://github.com/touchHLE/touchHLE/releases".into(),
            notes: "High-level emulation of early iPhone OS. Source is MPL-2.0; binaries are GPL-3.0-or-later. iVM only launches a separately installed copy.".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_no_fake_local_modern_ios() {
        for entry in os_catalog() {
            if entry.major_version == "2-4" {
                assert_eq!(entry.availability, OsAvailability::LegacyHleOnly);
                assert_eq!(entry.engine, RuntimeKind::LegacyHle);
            } else {
                assert_eq!(entry.availability, OsAvailability::RemoteRuntimeRequired);
                assert_eq!(entry.engine, RuntimeKind::RemoteXcode);
                assert!(entry.incompatibility_reason.is_some());
            }
        }
    }

    #[test]
    fn ios_27_entry_has_verified_release_data() {
        let ios27 = os_catalog()
            .into_iter()
            .find(|e| e.id == "ios-27")
            .expect("ios-27 entry");
        assert_eq!(ios27.exact_version, "27.3");
        assert_eq!(ios27.build_number.as_deref(), Some("24C69"));
        assert_eq!(ios27.release_date.as_deref(), Some("2026-12-14"));
    }
}
