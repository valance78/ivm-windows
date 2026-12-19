use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkProfile {
    pub latency_ms: u32,
    pub bandwidth_kbps: u32,
    pub connected: bool,
}

impl NetworkProfile {
    pub fn offline() -> Self {
        Self { latency_ms: 0, bandwidth_kbps: 0, connected: false }
    }
    pub fn is_usable(&self) -> bool {
        self.connected && self.bandwidth_kbps > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_not_usable() {
        assert!(!NetworkProfile::offline().is_usable());
    }
}
