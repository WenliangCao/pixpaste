//! Pixpaste styled UI foundation built on `nsh_base` and semantic Theme Tokens.
//!
//! Every screen composes exclusively from this module — zero raw hex colors,
//! consistent radii, typography, focus rings, and motion across Light & Dark modes.

pub mod badge;
pub mod button;
pub mod icon;
pub mod keys;
pub mod select;
pub mod shortcut;
pub mod sidebar;
pub mod surface;
pub mod switch;
pub mod tokens;

pub use badge::{BadgeTone, kbd, status_badge};
pub use button::{
    ButtonSize, ButtonVariant, action_button, icon_button, toolbar_button, toolbar_toggle,
};
pub use icon::{IconName, IconSize, icon};
pub use keys::{focus_with_window, key_code};
pub use select::select_field;
pub use shortcut::{shortcut_field, shortcut_label};
pub use sidebar::{page_header, sidebar, sidebar_title_bar};
pub use surface::{
    card, detail_text, error_text, floating_toolbar, section, section_header, sections, separator,
    setting_row, setting_row_with,
};
pub use switch::switch_control;
pub use tokens::{Motion, TextSize, UiTokens, ui_tokens};
