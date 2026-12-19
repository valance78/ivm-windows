use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Every operation that a runtime backend may or may not support.
///
/// Capabilities are a contract: calling an operation that is not listed by a
/// backend returns `IvmError::UnsupportedCapability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    ListRuntimeDevices,
    ListRuntimes,
    CreateDevice,
    DeleteDevice,
    StartDevice,
    StopDevice,
    RestartDevice,
    ColdBoot,
    ResetData,
    PauseDevice,
    ResumeDevice,
    InstallApplication,
    UninstallApplication,
    ListApplications,
    LaunchApplication,
    TerminateApplication,
    Screenshot,
    VideoStream,
    ScreenRecording,
    SendInput,
    SendText,
    HomeButton,
    VolumeControl,
    RotateDisplay,
    Clipboard,
    SetLocation,
    SetAppearance,
    SetStatusBar,
    Camera,
    NetworkControl,
    Logs,
    Metrics,
    CreateSnapshot,
    RestoreSnapshot,
    DeleteSnapshot,
}

/// Set of capabilities declared by a backend.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Capabilities(BTreeSet<Capability>);

impl Capabilities {
    pub fn none() -> Self {
        Self(BTreeSet::new())
    }

    pub fn from_iter<I: IntoIterator<Item = Capability>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }

    pub fn insert(&mut self, capability: Capability) {
        self.0.insert(capability);
    }

    pub fn supports(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }

    pub fn to_vec(&self) -> Vec<Capability> {
        self.0.iter().copied().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<Capability> for Capabilities {
    fn from_iter<I: IntoIterator<Item = Capability>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl IntoIterator for Capabilities {
    type Item = Capability;
    type IntoIter = std::collections::btree_set::IntoIter<Capability>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
