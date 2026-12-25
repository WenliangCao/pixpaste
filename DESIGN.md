# Pixpaste Design System (`DESIGN.md`)

Pixpaste is a quiet, precision-first macOS screenshot and screen-pinning instrument built with Rust and Native Shell (NSH). Every surface is designed to stay out of the user's way while offering instantaneous visual clarity and pixel-exact feedback.

## 1. Visual Language & Targets

- **Primary target**: macOS desktop (Retina 1x / 2x / 3x, macOS 14+ with native Liquid Glass on macOS 26+ and `NSVisualEffectView` fallback on macOS 14–15).
- **Character**: Restrained native precision tool. Compact desktop density, tabular monospace numerals for pixel dimensions and color codes, crisp 1pt hairlines, and high-visibility cyan-blue selection accent (`#0A84FF` / `#007AFF`) that reads cleanly over both bright documents and dark code editors.

## 2. Semantic Theme Tokens

All presentation code consumes semantic tokens via `nsh_base::theme()` and `crate::ui::tokens::ui_tokens()` — never raw hex literals inside screens or widgets.

| Role | Light | Dark | Usage |
| --- | --- | --- | --- |
| `canvas` | `#FFFFFF` | `#282828` | Settings page, permission prompt |
| `sidebar` | `#F5F5F7` | `#242426` | Settings sidebar where there is no system material |
| `surface` | `#F9F9F9` | `#313131` | Grouped cards; they have no border |
| `separator` | `#EFEFEF` | `#3E3E3E` | Hairlines between rows and under the page title |
| `popover` | `#FFFFFF` (0.88α over glass) | `#2A2A2E` (0.84α over glass) | Floating capture action toolbar, selects, tooltips |
| `foreground` | `#1D1D1F` | `#F5F5F7` | Primary labels & headings |
| `muted_foreground` | `#6E6E73` | `#98989D` | Paths, version, the line under a setting |
| `primary` | system accent, else `#007AFF` | system accent, else `#0A84FF` | Primary actions (Copy), switches, the chosen page in the sidebar, focus |
| `primary_foreground` | `#FFFFFF` | `#FFFFFF` | Label/icon on primary fill |
| `secondary` | `#E9E9E9` | `#464646` | Secondary button, shortcut field, keycap |
| `border` | `#D8D8DF` | `#4A4A4E` | Edge of popups and the capture toolbar |
| `icon_tile`, `icon_tile_foreground` | `#8E8E93`, `#FFFFFF` | `#636366`, `#FFFFFF` | Icon tiles in the sidebar |
| `selection_inactive` | `#DCDCDC` | `#4A4A4A` | The chosen page while the window is in the background |
| `destructive` | `#D70015` | `#FF453A` | Destructive / cancel emphasis |
| `success` | `#1E8E3E` | `#30D158` | Granted permission pill |
| `warning` | `#B26A00` | `#FFD60A` | Missing optional permission (Accessibility) |

The capture overlay and pins lie over arbitrary pictures, so their tokens are the same in light and dark:

| Role | Value | Usage |
| --- | --- | --- |
| `capture_dim` | `#000000` 0.40α | Everything outside the selection |
| `capture_accent`, `capture_contrast`, `capture_handle` | `#0A84FF`, `#000000` 0.35α, `#FFFFFF` | Selection outline, its contrast line, resize handles |
| `hud_border`, `hud_foreground`, `hud_muted_foreground` | `#FFFFFF` 0.18α, `#F5F5FA`, `#A6A6B3` | Size badge and magnifier labels |
| `magnifier_grid`, `magnifier_void` | `#FFFFFF` 0.12α, `#1F1F24` | Magnifier grid, cells beyond the screen edge |
| `pin_border`, `pin_border_hover` | `#80808C` 0.25α, `#0A84FF` 0.85α | Hairline around a pinned image; a window cut out keeps its own rounded edge instead |

## 3. Typography, Spacing & Radius Scale

- **Typography**: System UI sans (`SF Pro` on macOS) for controls; system monospace (`SF Mono`, tabular numerals) for `W × H`, `X, Y`, `#RRGGBB`, and shortcut pills.
  - The scale has three steps, `TextSize` in `src/ui/tokens.rs`. Screens never write a size of their own, and nothing is smaller than 12pt:

  | Token | Size | Usage |
  | --- | --- | --- |
  | `SMALL` | `12pt` | Toolbar labels (Medium), size badge and magnifier, status badges, keycaps and shortcut hints (monospace), the value or prerequisite under a setting (`muted_foreground`) |
  | `BODY` | `13pt` | Setting names, sidebar, select and shortcut values, buttons (Regular), section headings (SemiBold) |
  | `TITLE` | `15pt` | The title of a settings page, the headline of a dialog (SemiBold) |

  - Settings have a name and a control, never a description
- **Spacing**: 4pt base grid (`4 / 8 / 12 / 16 / 20 / 24pt`). The settings window has the measures of a grouped SwiftUI `Form` on macOS 27, taken from one drawn by the system: title bar `52pt`, page inset `20pt`, rows `36pt` with a `10pt` inset, `10pt` between cards, sidebar `180pt` with `32pt` rows, buttons `24pt`, switches `36 × 16pt`.
- **Radii**:
  - Settings cards: `12pt`
  - Popups and the magnifier: `10pt`, `6pt` for the items inside by the `4pt` inset
  - Floating capture toolbar: `11pt` continuous
  - Controls (buttons, selects, inputs, sidebar rows): `6pt`
  - Pills / badges / switches: full pill (`999pt`)

## 4. Icons

Single-family geometric 16×16 stroke SVG icons (`stroke-width: 1.6`, round caps & joins) stored in `assets/icons/` and rendered exclusively through `crate::ui::icon::icon(...)`. Never raw Unicode symbols or emoji as GUI icons.

The menu bar icon and the app icon are one mark: a sticker with a corner peeling, solid, its fold told by a single curved gap. `assets/icons/tray.svg` is drawn on 18×18 for the menu bar, where macOS picks the color, so the gap is a real opening and never a white shape. `assets/AppIcon.icon` is the same shape as an Icon Composer document: dark ink on a light plate, and the reverse in the dark appearance. macOS draws its plate, glass and every size, so ship no `.icns` of our own.

## 5. App `ui` Layer (`src/ui/`)

All screens compose from `src/ui/` (which wraps `nsh_base` controls):

- `tokens`: Semantic theme roles, motion durations, macOS Liquid Glass / pre-26 backdrop helper.
- `icon`: Unified SVG icon renderer (`IconName`, `IconSize`).
- `button`: `Button` (`Primary`, `Secondary`, `Ghost`, `Danger`; `Sm`, `Md`) and `IconButton` wrapping `nsh_base::button()`; the toolbar's `toolbar_button`, and `toolbar_toggle` for a tool that is on or off, wrapping `nsh_base::toggle()`.
- `switch`: Styled `Switch` wrapping `nsh_base::switch()` with fully styled track & thumb parts.
- `select`: Styled `Select` wrapping `nsh_base::select()` with styled trigger and popup, a wash on the highlighted item and a check on the chosen one.
- `sidebar`: `sidebar`, the pages of a window as a column wrapping `nsh_base::tabs()`, on the system's sidebar material; `page_header`, the page's title in the window's title bar, wrapping `nsh_base::title_bar()`.
- `shortcut`: `shortcut_field` records a global shortcut from the keys pressed; `shortcut_label` writes one as the system does.
- `badge`: `StatusBadge` (`Success`, `Warning`, `Neutral`, `Accent`) and `Kbd` shortcut keycap.
- `surface`: `sections` and `section` (the only owners of the space between cards), `Card`, `SectionHeader`, `SettingRow` (optionally with a line for a value or prerequisite), `Separator`, `ErrorText`, `FloatingToolbarSurface`.
- `keys`: Physical key codes and focusing a view together with its window.

## 6. Motion Tokens

| Token | Duration | Easing | Usage |
| --- | --- | --- | --- |
| `INSTANT` | `120ms` | ease-out | Hover wash, press scale (`0.96` / `0.95` icon), border highlight, color state change, a popup going |
| `FAST` | `160ms` | soft settle | Switch thumb slide |
| `BASE` | `220ms` | ease-in-out | Floating toolbar and select popup reveal |
| `SLOW` | `300ms` | ease-out | Modal/sheet entrance, permission card reveal |

## 7. Motion Inventory (Per Screen)

### A. Capture Overlay & Floating Action Toolbar (`src/screens/capture_overlay.rs`)

| State Change | Tool & Tokens | Reduced Motion |
| --- | --- | --- |
| Hover on toolbar actions (Pin, Save, Copy, Cancel) | Transition `INSTANT` (120ms) translucent hover wash | Instant color change |
| Press on toolbar actions | Transition `INSTANT` (120ms), scale `0.96` + deepened wash | Color change only, scale stays `1.0` |
| Floating Action Toolbar appears when selection settles | `Motion::rise()`: opacity + 4pt rise (`BASE` 220ms). It leaves at once, and follows a moved selection without lag | Instant show/hide |
| Selection rect & magnifier tracking cursor | **No animation (deliberate)** — 1:1 raw 120Hz cursor lock; smoothing would add unacceptable latency to pixel-exact selection | N/A |
| Smart-detected candidate highlight changes | **No animation (deliberate)** — the outline jumps to the target for instant feedback | N/A |
| Mosaic tool turns on / off | Toggle background to the accent and icon / label tint swap, transition `INSTANT` (120ms) | Instant color change |
| Dragging out a mosaic area | **No animation (deliberate)** — its outline follows the pointer 1:1, as the selection does | N/A |
| Mosaic appears on release, goes on `⌘Z` | **No animation (deliberate)** — a fade would show what it covers | N/A |

### B. Settings / Preferences Window (`src/screens/settings.rs`)

| State Change | Tool & Tokens | Reduced Motion |
| --- | --- | --- |
| Sidebar row hover & press | Transition `INSTANT` (120ms): a wash, deeper while pressed; rows do not scale. The chosen row shows neither | Instant fill |
| Another page is chosen | One highlight slides to its row (`nsh_base`'s own spring); the label changes color, transition `INSTANT` (120ms) | The highlight jumps |
| The page changes | **No animation (deliberate)** — sibling pages change at once, and each opens at its top | N/A |
| The window goes to the background or comes back | The highlight turns gray or back to the accent, transition `INSTANT` (120ms) | Instant color change |
| An error appears | It comes in with `Motion::rise()` (`BASE` 220ms) above the page's first card and goes at once | Instant show/hide |
| Switch toggle (smart detection, pin options, launch at login) | `nsh_base::switch()` track color + thumb translate (`FAST` 160ms) | Instant position |
| Shortcut recording starts and ends | Border & text color transition (`INSTANT` 120ms); the keys held show at once | Instant color change |
| Select popup open/close (save format, save behavior) | `nsh_base::select()` popup fades in and rises 4pt (`BASE` 220ms), fades out (`INSTANT` 120ms) | Instant show/hide |
| Permission status badge refresh (Missing ↔ Granted) | Color & label transition (`BASE` 220ms) | Instant swap |
| Buttons (Open System Settings, Choose Folder, Reset Defaults) | Hover wash and press scale `0.96`, `INSTANT` (120ms) | Color change only |
| An update goes from one step to the next (check, found, downloading, ready) | What the step shows comes in with `Motion::rise()` (`BASE` 220ms), what it replaces goes at once | Instant swap |
| Download percentage counts up | **No animation (deliberate)** — the number is the feedback | N/A |

### C. Pinned Image Window (`src/screens/pin_window.rs`)

| State Change | Tool & Tokens | Reduced Motion |
| --- | --- | --- |
| Pin window opens at captured selection coordinates | **Zero-jump instant handoff** from frozen overlay to floating panel so the image never flickers or shifts | N/A |
| Overlay and pin windows open and close | **No animation (deliberate)** — AppKit's own fades are turned off; a capture must show, and a pin go, at once | N/A |
| Hover border reveal on pinned image | Subtle hairline border alpha change (`INSTANT` 120ms) | Instant border |
| Drag / Scroll Zoom / Opacity adjust | **No animation (deliberate)** — the window frame and the view's opacity follow the input 1:1; from 200% the pixels show as sharp squares | N/A |

## 8. Accessibility & Keyboard Contract

- Every toolbar and settings control uses `nsh_base` semantic primitives (`button`, `switch`, `select`, `tabs`) with explicit `accessibility_label` on icon-only controls and visible `focus_visible` ring (`focus_ring`: `2pt` of the accent, `1pt` off the control).
- Capture mode is 100% keyboard-operable:
  - `F1` (configurable): Start capture
  - `Tab` / `Shift+Tab` (or scroll wheel while hovering): Cycle smart-detected hierarchy (element ↔ container ↔ window ↔ screen)
  - `Arrow keys` / `WASD`: 1pt precision move (`Alt+Arrows` = 1 physical pixel; `Shift+Arrows` = resize)
  - `C`: Copy pixel color under cursor (`Shift` toggles `#HEX` / `RGB`)
  - `Enter` / `⌘C`: Copy selection to clipboard
  - `T` / `⌘T` / `F3`: Pin selection on screen
  - `⌘S`: Save selection to disk
  - `M`: Mosaic tool on / off; a drag in the selection then covers an area. `⌘Z` takes the last one away
  - `Esc`: Clear selection, or exit capture if no selection
- Pinned window keyboard shortcuts:
  - `Esc` / `⌘W`: Close focused pin
  - `⌘C`: Copy pinned image
  - `⌘S`: Save pinned image
  - `+` / `-` / `0` (or Scroll): Zoom in / out / reset 100%
  - `Alt + Scroll`: Adjust opacity

## 9. Finishing Checklist

The settings window, last run on 2026-12-25, macOS 27, one Retina display:

- [x] All four pages in light and dark, on screenshots of the packaged app
- [x] Sidebar hover, chosen page with the window in front and in the background, focus ring, select popup, shortcut recording and an error, on screenshots of the real AppKit window off screen; focus, popup and recording in light, the popup in dark too
- [x] Keyboard: Tab reaches the sidebar, then the controls of the page; arrows and Return change the page
- [x] Zero raw hex colors and `nsh_base` controls in `src/screens/`
- [ ] Reduced motion, and the 120ms between two states: only the states before and after were seen
- [ ] VoiceOver: only the roles and names in the accessibility tree were read

The capture overlay and pins, last run on 2026-12-22 (the drags on 2026-12-21):

- [x] Permission prompt and capture toolbar in light and dark; the prompt again on 2026-12-25, in light
- [x] Capture overlay: smart candidate, dimming, size badge and magnifier, checked on a real capture
- [x] The toolbar takes no keyboard focus: its actions have keys of their own
- [x] Mouse drag on the real overlay and on a real pin, and a double click that closes the pin
- [x] The real save dialog: cancelled, and a PNG saved
