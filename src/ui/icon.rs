//! Single-family geometric SVG icon component (`assets/icons/*.svg`).
//!
//! Embedded as UTF-8 SVG data URIs so icons render identically in `cargo run`,
//! `nsh run`, packaged `.app` bundles, and headless tests with zero runtime file I/O.

use nsh_core::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconName {
    Capture,
    Copy,
    Pin,
    Save,
    Close,
    Settings,
    Shield,
    Sparkles,
    Keyboard,
    Check,
    ChevronDown,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconSize {
    Sm,
    Md,
    Lg,
}

impl IconSize {
    #[inline]
    pub const fn points(self) -> f32 {
        match self {
            Self::Sm => 14.0,
            Self::Md => 16.0,
            Self::Lg => 20.0,
        }
    }
}

/// Raw SVG source for the macOS menu bar tray icon (template-rendered by AppKit).
pub const TRAY_ICON_SVG: &str = include_str!("../../assets/icons/tray.svg");

fn raw_svg(name: IconName) -> &'static str {
    match name {
        IconName::Capture => include_str!("../../assets/icons/capture.svg"),
        IconName::Copy => include_str!("../../assets/icons/copy.svg"),
        IconName::Pin => include_str!("../../assets/icons/pin.svg"),
        IconName::Save => include_str!("../../assets/icons/save.svg"),
        IconName::Close => include_str!("../../assets/icons/close.svg"),
        IconName::Settings => include_str!("../../assets/icons/settings.svg"),
        IconName::Shield => include_str!("../../assets/icons/shield.svg"),
        IconName::Sparkles => include_str!("../../assets/icons/sparkles.svg"),
        IconName::Keyboard => include_str!("../../assets/icons/keyboard.svg"),
        IconName::Check => include_str!("../../assets/icons/check.svg"),
        IconName::ChevronDown => include_str!("../../assets/icons/chevron-down.svg"),
        IconName::Refresh => include_str!("../../assets/icons/refresh.svg"),
    }
}

/// Percent-encode minimal SVG characters for a `data:image/svg+xml` URI.
pub fn svg_data_uri(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len() + 32);
    out.push_str("data:image/svg+xml,");
    for ch in markup.chars() {
        match ch {
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '#' => out.push_str("%23"),
            '"' => out.push_str("%22"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Render a tinted single-family geometric icon from `assets/icons/`.
pub fn icon(
    name: IconName,
    size: IconSize,
    tint: impl Fn() -> AdaptiveColor + 'static,
) -> impl IntoElement {
    let dim = px(size.points());
    // `currentColor` in the markup is the text color.
    svg(svg_data_uri(raw_svg(name))).size(dim).text_color(tint)
}
