//! Colors and sizes shared by every view.

use gpui::{hsla, linear_color_stop, linear_gradient, px, rgb, rgba, Background, Hsla, Pixels, Rgba};

pub const BG: u32 = 0x0b0b12;
pub const SURFACE: u32 = 0x14141f;
pub const SURFACE_HIGH: u32 = 0x1c1c2b;
pub const SURFACE_HOVER: u32 = 0x24243a;
pub const BORDER: u32 = 0x2a2a40;
pub const TEXT: u32 = 0xf4f4fb;
pub const TEXT_MUTED: u32 = 0x9d9db8;
pub const TEXT_FAINT: u32 = 0x66667f;
pub const ACCENT: u32 = 0x8b5cf6;
pub const ACCENT_2: u32 = 0xec4899;
pub const CYAN: u32 = 0x22d3ee;
pub const SUCCESS: u32 = 0x22c55e;
pub const DANGER: u32 = 0xef4444;
pub const WARNING: u32 = 0xf59e0b;

pub const RADIUS: Pixels = px(14.);
pub const RADIUS_SM: Pixels = px(10.);

/// Breakpoint between the phone layout (bottom bar) and the wide layout (side rail).
pub const WIDE: Pixels = px(760.);

pub fn c(hex: u32) -> Rgba {
    rgb(hex)
}

/// `hex` with alpha 0..=1.
pub fn alpha(hex: u32, a: f32) -> Rgba {
    rgba((hex << 8) | ((a.clamp(0., 1.) * 255.) as u32))
}

pub fn accent_gradient() -> Background {
    linear_gradient(
        135.,
        linear_color_stop(rgb(ACCENT), 0.),
        linear_color_stop(rgb(ACCENT_2), 1.),
    )
}

pub fn difficulty_color(name: &str) -> u32 {
    match name.to_ascii_lowercase().as_str() {
        "easy" => SUCCESS,
        "medium" | "normal" => CYAN,
        "hard" => WARNING,
        "expert" => DANGER,
        _ => ACCENT,
    }
}

pub fn hex_hsla(hex: u32, a: f32) -> Hsla {
    let mut color: Hsla = rgb(hex).into();
    color.a = a;
    color
}

pub fn white(a: f32) -> Hsla {
    hsla(0., 0., 1., a)
}
