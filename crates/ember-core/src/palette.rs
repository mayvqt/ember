//! The Obsidian palette, as RGB.

pub type Rgb = [u8; 3];

pub const SURFACE: Rgb = [0x14, 0x12, 0x1A];
pub const CARD: Rgb = [0x1D, 0x1A, 0x25];
pub const CONTAINER: Rgb = [0x2A, 0x26, 0x32];
pub const OUTLINE: Rgb = [0x6E, 0x68, 0x78];
pub const TEXT: Rgb = [0xF7, 0xF3, 0xEF];
pub const MUTED: Rgb = [0xB9, 0xB3, 0xC2];
pub const EMBER: Rgb = [0xD9, 0x77, 0x57];

pub const CPU: Rgb = [0x7F, 0xA2, 0xF5];
pub const GPU: Rgb = [0x7F, 0xD6, 0xA0];

pub const COOL: Rgb = [0x5C, 0xC8, 0xD0];
pub const WARM: Rgb = [0xF2, 0xC1, 0x4E];
pub const HOT: Rgb = [0xE8, 0x50, 0x6A];

/// Cool below 40 °C, through warm at 65 °C, to hot at 90 °C.
pub fn heat(celsius: f32) -> Rgb {
    if celsius < 65.0 {
        mix(COOL, WARM, (celsius - 40.0) / 25.0)
    } else {
        mix(WARM, HOT, (celsius - 65.0) / 25.0)
    }
}

pub fn mix(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    let t = amount.clamp(0.0, 1.0);
    std::array::from_fn(|i| {
        let (a, b) = (f32::from(from[i]), f32::from(to[i]));
        (a + (b - a) * t).round() as u8
    })
}
