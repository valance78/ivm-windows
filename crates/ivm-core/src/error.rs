use serde::{Serialize, Serializer};
use thiserror::Error;

use crate::capability::Capability;

/// Typed errors returned by every iVM component.
#[derive(Debug, Error)]
pub enum IvmError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid configuration: {0}")]
    InvalidConfiguration(String),
    #[error("invalid state transition: {from} -> {to}")]
    InvalidTransition { from: String, to: String },
    #[error("unsupported capability: {0:?}")]
    UnsupportedCapability(Capability),
    #[error("runtime unavailable: {0}")]
    RuntimeUnavailable(String),
    #[error("runtime error: {0}")]
    Runtime(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("package error: {0}")]
    Package(String),
    #[error("connection error: {0}")]
    Connection(String),
    #[error("not supported on this host: {0}")]
    UnsupportedPlatform(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type IvmResult<T> = Result<T, IvmError>;

impl IvmError {
    /// Stable machine-readable code used by the CLI and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            IvmError::NotFound(_) => "not_found",
            IvmError::InvalidConfiguration(_) => "invalid_configuration",
            IvmError::InvalidTransition { .. } => "invalid_transition",
            IvmError::UnsupportedCapability(_) => "unsupported_capability",
            IvmError::RuntimeUnavailable(_) => "runtime_unavailable",
            IvmError::Runtime(_) => "runtime_error",
            IvmError::Storage(_) => "storage_error",
            IvmError::Package(_) => "package_error",
            IvmError::Connection(_) => "connection_error",
            IvmError::UnsupportedPlatform(_) => "unsupported_platform",
            IvmError::Io(_) => "io_error",
            IvmError::Json(_) => "json_error",
        }
    }

    /// CLI exit code. 0 is success and 2 is reserved by clap for usage errors.
    pub fn exit_code(&self) -> i32 {
        match self {
            IvmError::NotFound(_) => 3,
            IvmError::UnsupportedCapability(_) => 4,
            IvmError::Runtime(_) | IvmError::RuntimeUnavailable(_) | IvmError::Connection(_) => 5,
            _ => 1,
        }
    }
}

impl Serialize for IvmError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("IvmError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}
