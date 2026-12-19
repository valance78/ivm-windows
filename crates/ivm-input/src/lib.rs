use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyMap {
    pub bindings: BTreeMap<String, String>,
}

impl Default for KeyMap {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        bindings.insert("Ctrl+N".into(), "create_device".into());
        bindings.insert("Ctrl+P".into(), "screenshot".into());
        Self { bindings }
    }
}

impl KeyMap {
    pub fn action_for(&self, shortcut: &str) -> Option<&str> {
        self.bindings.get(shortcut).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_binding() {
        let km = KeyMap::default();
        assert_eq!(km.action_for("Ctrl+N"), Some("create_device"));
    }
}
