use ivm_core::{Capabilities, DeviceState, RemoteDevice, RemoteRuntime, RuntimeBackend, RuntimeInfo, RuntimeKind};

/// A backend that honestly advertises an unavailable runtime.
///
/// Used for runtimes that iVM does not implement (physical iPhone deployment
/// and the experimental local compatibility layer). It never claims an
/// operation succeeded.
pub struct UnavailableBackend {
    kind: RuntimeKind,
    description: String,
    reason: String,
}

impl UnavailableBackend {
    pub fn physical_device() -> Self {
        Self {
            kind: RuntimeKind::PhysicalDevice,
            description: "Connect your own signed Apple test devices over USB using official Apple tooling."
                .into(),
            reason: "Not implemented in iVM 1.0.0. Deploying to a physical iPhone requires Xcode or another authorized Apple toolchain; iVM does not bypass code signing or device security."
                .into(),
        }
    }

    pub fn local_compatibility() -> Self {
        Self {
            kind: RuntimeKind::LocalCompatibility,
            description: "Long-term experimental layer for running own test apps locally on Windows without a Mac."
                .into(),
            reason: "No working local ARM64/Darwin/UIKit compatibility layer exists in this build. The runtime is hidden from execution and cannot start devices."
                .into(),
        }
    }

    pub fn unavailable_reason(&self) -> &str {
        &self.reason
    }
}

impl RuntimeBackend for UnavailableBackend {
    fn info(&self) -> RuntimeInfo {
        RuntimeInfo {
            kind: self.kind,
            name: self.kind.display_name().into(),
            description: self.description.clone(),
            available: false,
            runtime_version: None,
            reason: Some(self.reason.clone()),
            transport: "none".into(),
            capabilities: Capabilities::none(),
        }
    }

    fn list_runtimes(&self) -> ivm_core::IvmResult<Vec<RemoteRuntime>> {
        Ok(Vec::new())
    }

    fn list_remote_devices(&self) -> ivm_core::IvmResult<Vec<RemoteDevice>> {
        Ok(Vec::new())
    }

    fn get_device_state(&self, _runtime_ref: &str) -> ivm_core::IvmResult<DeviceState> {
        Err(ivm_core::IvmError::RuntimeUnavailable(self.reason.clone()))
    }
}
