//! Semantic theme tokens, motion tokens, and macOS Liquid Glass / backdrop helpers.
//!
//! All literal colors live strictly in this file so presentation code stays 100% token-driven.

use nsh_core::GlassEffect;
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;

/// Shared motion durations (milliseconds), per `DESIGN.md`.
pub struct Motion;

impl Motion {
    /// Hover wash, press scale, border highlight, color state change, a popup going.
    pub const INSTANT: f32 = 120.0;
    /// Switch thumb slide.
    pub const FAST: f32 = 160.0;
    /// Floating toolbar and select popup reveal.
    pub const BASE: f32 = 220.0;
    /// Modal / permission card entrance.
    pub const SLOW: f32 = 300.0;

    /// A surface that comes in over the content: it fades in and rises a little. With
    /// reduced motion it is there at once.
    pub fn rise() -> nsh_core::element::Motion {
        let motion = MotionSpec::new(KeyframeTiming::new(Self::BASE))
            .values(MotionChannel::Opacity, [0.0, 1.0])
            .values(MotionChannel::TranslateY, [4.0, 0.0]);
        nsh_core::element::motion().entering(motion)
    }
}

/// The type scale, in points, per `DESIGN.md`. Nothing is set smaller than `SMALL`.
pub struct TextSize;

impl TextSize {
    /// Toolbar and tab labels, readouts, badges, keycaps and the line under a setting.
    pub const SMALL: Points = px(12.0);
    /// Names of settings, section headings, values and standard buttons.
    pub const BODY: Points = px(13.0);
    /// The one headline of a dialog.
    pub const TITLE: Points = px(15.0);
}

/// App-level semantic tokens extending `nsh_base::theme()`.
#[derive(Clone, Copy)]
pub struct UiTokens {
    pub canvas: AdaptiveColor,
    pub surface: AdaptiveColor,
    pub surface_elevated: AdaptiveColor,
    pub toolbar_glass_tint: AdaptiveColor,
    pub foreground: AdaptiveColor,
    pub muted_foreground: AdaptiveColor,
    pub primary: AdaptiveColor,
    pub primary_foreground: AdaptiveColor,
    pub secondary: AdaptiveColor,
    pub secondary_hover: AdaptiveColor,
    pub ghost_hover: AdaptiveColor,
    pub border: AdaptiveColor,
    pub ring: AdaptiveColor,
    pub destructive: AdaptiveColor,
    pub destructive_foreground: AdaptiveColor,
    pub success: AdaptiveColor,
    pub success_tint: AdaptiveColor,
    pub warning: AdaptiveColor,
    pub warning_tint: AdaptiveColor,
    pub accent_tint: AdaptiveColor,
    pub switch_track_off: AdaptiveColor,
    pub switch_thumb: AdaptiveColor,
    /// Outline of a pinned image, over any picture.
    pub pin_border: AdaptiveColor,
    pub pin_border_hover: AdaptiveColor,
    // Over captured pictures, which do not follow the appearance: one color for both.
    /// Dims the frozen screen around the selection.
    pub capture_dim: AdaptiveColor,
    /// Outline and handles of the selection, and the edge that sets them off any picture.
    pub capture_accent: AdaptiveColor,
    pub capture_contrast: AdaptiveColor,
    pub capture_handle: AdaptiveColor,
    /// Readouts over the frozen screen: dark in both appearances, to read on any picture.
    pub hud: AdaptiveColor,
    pub hud_border: AdaptiveColor,
    pub hud_foreground: AdaptiveColor,
    pub hud_muted_foreground: AdaptiveColor,
    /// The magnifier's grid lines, and its cells beyond the edge of the screen.
    pub magnifier_grid: AdaptiveColor,
    pub magnifier_void: AdaptiveColor,
    pub radius_control: Points,
    pub radius_card: Points,
    pub radius_toolbar: Points,
    pub radius_hud: Points,
}

/// Current semantic UI tokens adapting automatically to system Light / Dark mode.
pub fn ui_tokens() -> UiTokens {
    UiTokens {
        canvas: AdaptiveColor::new(rgb(0xf5f5f7), rgb(0x1c1c1e)),
        surface: AdaptiveColor::new(rgb(0xffffff), rgb(0x262629)),
        surface_elevated: AdaptiveColor::new(rgb(0xffffff), rgb(0x2c2c30)),
        toolbar_glass_tint: AdaptiveColor::new(
            rgb(0xffffff).opacity(0.88),
            rgb(0x222226).opacity(0.86),
        ),
        foreground: AdaptiveColor::new(rgb(0x1d1d1f), rgb(0xf5f5f7)),
        muted_foreground: AdaptiveColor::new(rgb(0x6e6e73), rgb(0x98989d)),
        primary: AdaptiveColor::new(rgb(0x007aff), rgb(0x0a84ff)),
        primary_foreground: AdaptiveColor::new(rgb(0xffffff), rgb(0xffffff)),
        secondary: AdaptiveColor::new(rgb(0xe8e8ed), rgb(0x34343a)),
        secondary_hover: AdaptiveColor::new(rgb(0xdcdce3), rgb(0x3e3e45)),
        ghost_hover: AdaptiveColor::new(rgb(0x000000).opacity(0.06), rgb(0xffffff).opacity(0.09)),
        border: AdaptiveColor::new(rgb(0xd8d8df), rgb(0x3a3a40)),
        ring: AdaptiveColor::new(rgb(0x007aff), rgb(0x0a84ff)),
        destructive: AdaptiveColor::new(rgb(0xd70015), rgb(0xff453a)),
        destructive_foreground: AdaptiveColor::new(rgb(0xffffff), rgb(0xffffff)),
        success: AdaptiveColor::new(rgb(0x1e8e3e), rgb(0x30d158)),
        success_tint: AdaptiveColor::new(rgb(0x1e8e3e).opacity(0.12), rgb(0x30d158).opacity(0.16)),
        warning: AdaptiveColor::new(rgb(0xb26a00), rgb(0xffd60a)),
        warning_tint: AdaptiveColor::new(rgb(0xb26a00).opacity(0.13), rgb(0xffd60a).opacity(0.15)),
        accent_tint: AdaptiveColor::new(rgb(0x007aff).opacity(0.12), rgb(0x0a84ff).opacity(0.18)),
        switch_track_off: AdaptiveColor::new(rgb(0xcfcfd6), rgb(0x48484f)),
        switch_thumb: AdaptiveColor::new(rgb(0xffffff), rgb(0xffffff)),
        pin_border: rgb(0x80808c).opacity(0.25).into(),
        pin_border_hover: rgb(0x0a84ff).opacity(0.85).into(),
        capture_dim: rgb(0x000000).opacity(0.4).into(),
        capture_accent: rgb(0x0a84ff).into(),
        capture_contrast: rgb(0x000000).opacity(0.35).into(),
        capture_handle: rgb(0xffffff).into(),
        hud: rgb(0x17171c).opacity(0.9).into(),
        hud_border: rgb(0xffffff).opacity(0.18).into(),
        hud_foreground: rgb(0xf5f5fa).into(),
        hud_muted_foreground: rgb(0xa6a6b3).into(),
        magnifier_grid: rgb(0xffffff).opacity(0.12).into(),
        magnifier_void: rgb(0x1f1f24).into(),
        radius_control: px(7.0),
        radius_card: px(10.0),
        radius_toolbar: px(11.0),
        radius_hud: px(6.0),
    }
}

/// The ring around the control that has the keyboard. The gap sets it off a control filled
/// with the accent.
pub fn focus_ring(s: StyleRefinement) -> StyleRefinement {
    s.outline(px(2.0))
        .outline_offset(px(1.0))
        .outline_color(move || ui_tokens().ring)
}

/// Apply cross-platform floating glass / blur material cleanly (macOS 26+ Liquid Glass,
/// macOS 14–15 blur fallback, opaque fallback elsewhere).
pub fn apply_floating_glass(el: View) -> View {
    let el = el
        .rounded(ui_tokens().radius_toolbar)
        .bg(move || ui_tokens().toolbar_glass_tint)
        .border_1()
        .border_color(move || ui_tokens().border)
        .shadow_lg();

    #[cfg(target_os = "macos")]
    {
        el.glass_effect(GlassEffect::Regular)
            .backdrop_blur(px(22.0))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = GlassEffect::Regular;
        el
    }
}
