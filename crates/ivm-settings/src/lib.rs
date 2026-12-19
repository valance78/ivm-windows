use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: String,
    pub language: String,
    pub background_devices: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { theme: "dark".into(), language: "en".into(), background_devices: false }
    }
}

impl AppSettings {
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_json() {
        let s = AppSettings::default();
        assert!(s.to_json().unwrap().contains("dark"));
    }
}
