use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }

impl Rgba {
    pub fn blend_over(self, background: Rgba) -> Rgba {
        let a = self.a as u32;
        let inv = 255 - a;
        Rgba {
            r: ((self.r as u32 * a + background.r as u32 * inv) / 255) as u8,
            g: ((self.g as u32 * a + background.g as u32 * inv) / 255) as u8,
            b: ((self.b as u32 * a + background.b as u32 * inv) / 255) as u8,
            a: 255,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blend() {
        let fg = Rgba { r: 255, g: 0, b: 0, a: 128 };
        let bg = Rgba { r: 0, g: 0, b: 0, a: 255 };
        let out = fg.blend_over(bg);
        assert!(out.r > 100);
    }
}
