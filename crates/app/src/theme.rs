//! Design tokens. Lunar neutrals carry the screen; moonlight marks what can be
//! acted on; copper, the color of an eclipse, marks what cannot be undone.

use std::time::Duration;

use gpui::{Hsla, Pixels, Rgba, SpringConfig, Window, px};

const fn hex(value: u32) -> Rgba {
    Rgba {
        r: ((value >> 16) & 0xff) as f32 / 255.0,
        g: ((value >> 8) & 0xff) as f32 / 255.0,
        b: (value & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub const BACKGROUND: Rgba = hex(0x0B0B0C);
pub const SURFACE: Rgba = hex(0x131315);
pub const SURFACE_RAISED: Rgba = hex(0x1C1C1F);
pub const HAIRLINE: Rgba = hex(0x222225);
pub const CONTROL_EDGE: Rgba = hex(0x6B6862);

pub const TEXT: Rgba = hex(0xECE8DF);
pub const TEXT_SECONDARY: Rgba = hex(0xA8A49B);
pub const TEXT_MUTED: Rgba = hex(0x86827A);
/// The second line of a row, which may lie on moonlight.
pub const TEXT_ON_LIGHT: Rgba = hex(0x969288);

pub const MOONLIGHT: Rgba = hex(0xECE8DF);
pub const MOONLIGHT_HOVER: Rgba = hex(0xFFFDF6);
pub const MOONLIGHT_PRESSED: Rgba = hex(0xCFCABE);
pub const ON_MOONLIGHT: Rgba = hex(0x141311);

pub const COPPER: Rgba = hex(0xE3A27F);
pub const COPPER_HOVER: Rgba = hex(0xF0B596);
pub const DANGER: Rgba = hex(0xF08A7C);

/// Hover and selection are a veil of light, so they work on any surface.
pub fn veil(strength: f32) -> Hsla {
    gpui::white().opacity(strength)
}

pub const FONT: &str = "Geist";

pub const TEXT_SMALL: Pixels = px(12.0);
pub const TEXT_BODY: Pixels = px(13.0);
pub const TEXT_TITLE: Pixels = px(18.0);
pub const TEXT_DISPLAY: f32 = 60.0;

pub const RADIUS_CONTROL: Pixels = px(8.0);

pub const TITLEBAR_HEIGHT: Pixels = px(36.0);
pub const SIDEBAR_WIDTH: Pixels = px(168.0);
pub const ROW_HEIGHT: Pixels = px(46.0);
pub const GUTTER: Pixels = px(24.0);

/// The column of the moon and its number gives way to the list in a narrow window.
pub fn hero_width(window: &Window) -> Pixels {
    let shared = window.viewport_size().width - SIDEBAR_WIDTH;
    (shared * 0.41).clamp(px(312.0), px(520.0))
}

/// The moon and the number under it share this axis.
pub fn hero_center(window: &Window) -> Pixels {
    SIDEBAR_WIDTH + hero_width(window) / 2.0
}

/// Quick to answer, soft to land; for what follows the pointer or a click.
pub const SNAP: SpringConfig = SpringConfig::new(420.0, 34.0, 1.0);
/// For light and quantities, which drain and fill instead of jumping.
pub const FLOW: SpringConfig = SpringConfig::new(90.0, 19.0, 1.0);
pub const ARRIVAL: Duration = Duration::from_millis(420);
/// The camera moving between a folder and its parent on the disk map.
pub const FLIGHT: Duration = Duration::from_millis(480);
