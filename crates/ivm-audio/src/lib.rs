use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub input: bool,
    pub output: bool,
}

impl AudioDevice {
    pub fn is_duplex(&self) -> bool {
        self.input && self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplex() {
        let d = AudioDevice { id: "1".into(), name: "Mic".into(), input: true, output: true };
        assert!(d.is_duplex());
    }
}
