//! Shared appearance roles for the Windows client.
//! Trial roles align with the Tencent Video Windows PC 11.192 dark/light study.

use nsh_core::{
    element::{AdaptiveColor, FontWeight, Rgba, rgb, rgba},
    geometry::px,
    prelude::*,
};

/// The page behind everything (`#141414` dark / `#F5F6F8` light).
pub fn bg() -> AdaptiveColor {
    shared(rgb(0x0a0c10), 0xF5F6F8, 0x141414)
}
pub fn preview_bg() -> AdaptiveColor {
    shared(rgb(0x101116), 0xF5F6F8, 0x141414)
}
pub fn preview_sidebar() -> AdaptiveColor {
    shared(rgb(0x16181f), 0xFFFFFF, 0x141414)
}
pub fn preview_surface() -> AdaptiveColor {
    shared(rgb(0x20242c), 0xFFFFFF, 0x1E1E22)
}
pub fn preview_float() -> AdaptiveColor {
    shared(rgb(0x282d37), 0xFFFFFF, 0x262626)
}
pub fn preview_hover() -> AdaptiveColor {
    shared(rgb(0x303643), 0xE6E9EF, 0x3C3C3C)
}
pub fn preview_accent() -> AdaptiveColor {
    shared(rgb(0xc9b9f5), 0x009B9B, 0x00D1D1)
}
pub fn preview_focus() -> AdaptiveColor {
    shared(rgb(0xdcceff), 0x009B9B, 0x00D1D1)
}
/// The navigation column (`#141414` seamless dark / `#FFFFFF` light).
pub fn sidebar() -> AdaptiveColor {
    shared(rgb(0x0d1015), 0xFFFFFF, 0x141414)
}
/// A card or a panel.
pub fn surface() -> AdaptiveColor {
    shared(rgb(0x12161d), 0xFFFFFF, 0x1E1E22)
}
/// A control or search capsule (`#2C2C2C` dark / `#ECEEF2` light).
pub fn raised() -> AdaptiveColor {
    shared(rgb(0x171c24), 0xECEEF2, 0x2C2C2C)
}
/// A hovered control or active menu row (`#3C3C3C` dark).
pub fn hover() -> AdaptiveColor {
    shared(rgb(0x1d232d), 0xE2E5EC, 0x3C3C3C)
}
/// Borders of cards and controls.
pub fn border() -> AdaptiveColor {
    shared(rgb(0x252c37), 0xD8DCE5, 0x2E2E34)
}
/// Hairlines inside surfaces.
pub fn line() -> AdaptiveColor {
    shared(rgb(0x1b212b), 0xE8EBF0, 0x222226)
}
/// Primary text.
pub fn text_color() -> AdaptiveColor {
    shared(rgb(0xf2f4f8), 0x18181B, 0xF2F2F5)
}
/// Secondary text.
pub fn muted() -> AdaptiveColor {
    shared(rgb(0x9aa4b2), 0x5E6068, 0x9A9AA2)
}
/// Quiet text, placeholders, counters.
pub fn faint() -> AdaptiveColor {
    shared(rgb(0x66707e), 0x8C8E96, 0x686870)
}
/// Tencent cyan highlight (`#00D1D1` dark / `#009B9B` light).
pub fn accent() -> AdaptiveColor {
    shared(rgb(0xe9b872), 0x009B9B, 0x00D1D1)
}
/// A solid action fill with enough contrast for its label.
pub fn action() -> AdaptiveColor {
    shared(rgb(0xe9b872), 0x009B9B, 0x00D1D1)
}
/// The action fill on hover.
pub fn accent_bright() -> AdaptiveColor {
    shared(rgb(0xf5ce8f), 0x00B0B0, 0x1FE0E0)
}
/// Text on the accent fill.
pub fn on_accent() -> AdaptiveColor {
    shared(rgb(0x1b1307), 0xFFFFFF, 0x041E1E)
}
/// High-contrast badge fill (`#FF650F` dark / `#FF6400` light).
pub fn badge_fill() -> AdaptiveColor {
    shared(rgb(0xff650f), 0xFF6400, 0xFF650F)
}
/// Right rail surface (`#26262B` dark).
pub fn rail_bg() -> AdaptiveColor {
    shared(rgb(0x12161d), 0xF0F2F6, 0x26262B)
}
/// Episode container panel (`#37373C` dark).
pub fn rail_panel() -> AdaptiveColor {
    shared(rgb(0x171c24), 0xE4E7EE, 0x37373C)
}
/// Square episode cell (`#4A4A4F` dark).
pub fn ep_cell() -> AdaptiveColor {
    shared(rgb(0x1d232d), 0xFFFFFF, 0x4A4A4F)
}
/// Active square episode cell (`#31474C` dark).
pub fn ep_cell_active() -> AdaptiveColor {
    shared(rgb(0x25383c), 0xD8F3F3, 0x31474C)
}
/// Danger and destructive actions.
pub fn danger() -> AdaptiveColor {
    shared(rgb(0xf07b7b), 0xC42B1C, 0xFF6B7A)
}
/// Success and connected states.
pub fn success() -> AdaptiveColor {
    shared(rgb(0x62d6a3), 0x059669, 0x34D399)
}
/// Information.
pub fn info() -> AdaptiveColor {
    shared(rgb(0x86b4ff), 0x009B9B, 0x00D1D1)
}
/// The demo mode label background.
pub fn demo_tint() -> AdaptiveColor {
    shared(rgba(0xe9b87222), 0xDCF5F5, 0x1D3538)
}
/// A danger tint behind text.
pub fn danger_tint() -> AdaptiveColor {
    shared(rgba(0xf07b7b1f), 0xFFE4E6, 0x4B1119)
}
/// The accent tint behind text.
pub fn accent_tint() -> AdaptiveColor {
    shared(rgba(0xe9b8721f), 0xDCF5F5, 0x1D3538)
}
/// The success tint behind text.
pub fn success_tint() -> AdaptiveColor {
    shared(rgba(0x62d6a320), 0xD1FAE5, 0x06382A)
}
/// Pure black for the video stage.
pub const STAGE: Rgba = rgb(0x000000);

/// `#rrggbb` at `alpha` (0..1).
pub const fn alpha(hex: u32, a: f32) -> AdaptiveColor {
    let color = rgba(hex << 8 | (a * 255.0 + 0.5) as u32).to_hsla();
    AdaptiveColor {
        light: color,
        dark: color,
    }
}

fn shared(legacy: Rgba, light: u32, dark: u32) -> AdaptiveColor {
    if !crate::visual_preview::modern_shell() {
        return legacy.into();
    }
    AdaptiveColor::rgb(light, dark)
}

pub fn selected() -> AdaptiveColor {
    shared(rgb(0x34304a), 0xDCF5F5, 0x31474C)
}

pub fn accent_border(opacity: f32) -> AdaptiveColor {
    accent().opacity(opacity)
}

pub fn danger_border(opacity: f32) -> AdaptiveColor {
    danger().opacity(opacity)
}

pub fn info_tint() -> AdaptiveColor {
    shared(rgba(0x86b4ff24), 0xDCF5F5, 0x1D3538)
}

pub fn sidebar_border() -> AdaptiveColor {
    if crate::visual_preview::modern_shell() {
        AdaptiveColor {
            light: rgba(0x0f172a14).to_hsla(),
            dark: rgba(0x00000000).to_hsla(),
        }
    } else {
        line()
    }
}

pub fn keyboard_focus(
    style: nsh_core::element::StyleRefinement,
) -> nsh_core::element::StyleRefinement {
    if crate::visual_preview::modern_shell() {
        style.ring(px(2.0)).ring_inset().ring_color(preview_focus())
    } else {
        style
    }
}

/// The background gradient pair a title's poster uses, chosen by a stable
/// hash of the title. These are title cards, not photographs.
pub fn poster_colors(title: &str) -> (Rgba, Rgba, Rgba) {
    let mut hash: u32 = 2166136261;
    for b in title.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    const SETS: [(u32, u32, u32); 6] = [
        (0x24384a, 0x0e1720, 0x8fb7d6),
        (0x3a2a22, 0x160f0b, 0xe0a878),
        (0x213a34, 0x0b1512, 0x86c7b6),
        (0x2e2a3e, 0x110f18, 0xb3a8dd),
        (0x3b2a31, 0x150d11, 0xd9a0ad),
        (0x2b3324, 0x10130c, 0xb8c98e),
    ];
    let (a, b, ink) = SETS[(hash as usize) % SETS.len()];
    (rgb(a), rgb(b), rgb(ink))
}

pub const RADIUS_CARD: f32 = 10.0;
pub const RADIUS_CONTROL: f32 = 8.0;
pub const SIDEBAR_W: f32 = 224.0;
pub fn sidebar_width() -> f32 {
    if crate::visual_preview::modern_shell() {
        156.0
    } else {
        SIDEBAR_W
    }
}
pub const TOPBAR_H: f32 = 64.0;
pub fn topbar_height() -> f32 {
    if crate::visual_preview::modern_shell() {
        54.0
    } else {
        TOPBAR_H
    }
}

/// A page's title.
pub fn h1(value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(27.0))
        .font_weight(FontWeight::BOLD)
        .text_color(text_color())
}

/// A section's title.
pub fn h2(value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(17.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text_color())
}

/// Secondary copy.
pub fn note(value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(13.0))
        .text_color(muted())
        .line_height(nsh_core::LineHeight::Multiple(1.55))
}

/// A one-line label above a value.
pub fn overline(value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(faint())
        .letter_spacing(px(0.8))
}
