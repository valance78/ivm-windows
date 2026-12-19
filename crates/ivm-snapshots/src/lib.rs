use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SnapshotKind {
    DataCopy,
    ConfigurationExport,
    DeviceClone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotMetadata {
    pub id: Uuid,
    pub name: String,
    pub kind: SnapshotKind,
    pub size_bytes: u64,
}

impl SnapshotMetadata {
    pub fn is_data_copy(&self) -> bool {
        matches!(self.kind, SnapshotKind::DataCopy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_copy() {
        let s = SnapshotMetadata {
            id: Uuid::new_v4(),
            name: "x".into(),
            kind: SnapshotKind::DataCopy,
            size_bytes: 1,
        };
        assert!(s.is_data_copy());
    }
}
