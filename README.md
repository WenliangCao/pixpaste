# Pixpaste

**Pixpaste** is an ultra-lightweight, native, future-open-source screenshot and screen-pinning tool built with **Rust**, **Native Shell (NSH)**, and **macOS native frameworks** (`ScreenCaptureKit`, `CoreGraphics`, `CoreAnimation`, `ImageIO`, `Accessibility`).

Designed as a modern, open, first-principles alternative to Snipaste — preserving its effortless capture, smart auto-selection, and floating pin ergonomics while slashing idle memory footprint by **~11×** (`14 MB` vs Snipaste's `154–184 MB` on Apple Silicon).

## Phase 1 Features

- **Near-Instant Global Shortcut Capture**: Native Carbon global hotkey (`F1` default, customizable in Preferences) triggers parallel `ScreenCaptureKit` capture (`~29 ms` warm on `2940×1912` Retina) with zero-copy `CGImage → CALayer` presentation.
- **3-Tier Smart Auto-Selection** (no lag, works even without Accessibility permission):
  1. **Tier 1 (Windows)**: `< 1 ms` front-to-back `CGWindowList` snapshot with opaque occlusion solving.
  2. **Tier 2 (Accessibility UI Elements)**: Optional coalesced background-thread `AXUIElement` ancestor probe (never stalls 120Hz cursor tracking).
  3. **Tier 3 (Pure-Rust Visual Boundary Detector)**: Summed-Area Table (Integral Image) O(1) continuous-border detector (`~30 µs/query`) with 1px full-resolution edge snapping for cards, images, modals, buttons, and web/canvas regions.
  - Press `Tab` / `Shift+Tab` or scroll wheel while hovering to smoothly step across the candidate hierarchy (`Element ↔ Region ↔ Window ↔ Display`).
- **Precision Manual Selection & Pixel Magnifier**:
  - Click-and-drag selection (`Shift` for 1:1 square), move interior, 8-handle resize with seamless edge flipping.
  - 13×9 nearest-neighbor physical pixel magnifier (loupe) with live `X, Y`, `W × H`, and `#RRGGBB` / `RGB` color readout (`C` to copy color, `Shift` toggles format).
  - 1pt / 1-physical-pixel keyboard nudging (`Arrows` / `WASD`, `Option` for 1 physical pixel, `Shift` to resize).
- **Lossless Export & Clipboard**:
  - Hardware-accelerated `ImageIO` PNG / TIFF / JPEG saving and `NSPasteboard` lossless PNG + TIFF copy, preserving **Display P3 / sRGB ICC color profiles** and **Retina DPI metadata**.
- **Independent Always-On-Top Floating Pins (贴图)**:
  - Opens at exact captured screen coordinates (zero visual jump), native 120Hz OS dragging, scroll-to-zoom (`25%–500%`), `Option + Scroll` opacity (`20%–100%`), double-click / `Esc` / `⌘W` to close, and native right-click menu.
- **Extreme Efficiency**:
  - Pure Rust + NSH (`default-features = false`, zero JS VM, zero WebView, menu-bar accessory app).
  - **14 MB** idle physical footprint, **0.0%** idle CPU, immediate buffer reclamation after every capture or closed pin.

## Keyboard Shortcuts

| Context | Shortcut | Action |
| --- | --- | --- |
| Global | `F1` (configurable) | Start screenshot capture |
| Capture (Hover) | `Click` | Select highlighted smart region |
| Capture (Hover) | `Tab` / `Shift+Tab` / `Scroll` | Cycle smart detection hierarchy depth |
| Capture | `Arrows` / `WASD` | Move selection by 1pt (`Option` = 1 physical px, `Shift` = resize) |
| Capture | `C` (`Shift` toggles format) | Copy pixel color (`#RRGGBB` / `R, G, B`) |
| Capture | `Enter` / `⌘C` / Double-click | Copy selection losslessly to clipboard |
| Capture | `T` / `⌘T` / `F3` | Pin selection as always-on-top floating window |
| Capture | `⌘S` | Save selection to local file |
| Capture | `⌘A` | Select entire display |
| Capture | `Esc` / Right-click | Clear selection, or exit capture if no selection |
| Pinned Image | Drag / Scroll / `⌥+Scroll` | Move / Zoom (`25%–500%`) / Opacity (`20%–100%`) |
| Pinned Image | `0` / `+` / `-` | Reset 100% / Zoom in / Zoom out |
| Pinned Image | `⌘C` / `⌘S` | Copy / Save pinned image |
| Pinned Image | `Esc` / `⌘W` / Double-click | Close pin |

## Quick Start

### Prerequisites

- macOS 14.0+ (Apple Silicon or Intel; macOS 15.2+ / 26+ unlocks fastest single-call `SCScreenshotManager` path & Liquid Glass)
- Rust toolchain (`cargo` / `rustc`)
- Optional: [NSH CLI](https://nsh.dev) (`nsh`) for `.app` packaging

### Build, Run & Test

```sh
# Run all unit, macOS ImageIO, and NSH Headless UI integration tests
cargo test --workspace

# Run Pixpaste in release mode (menu bar resident)
cargo run --release

# Preview Settings window directly (supports --appearance light|dark)
cargo run --release -- --settings-preview

# Run reproducible benchmarks
cargo run --release -p pixpaste-core --example bench_core
cargo run --release -- --bench-capture
cargo run --release -- --bench-reclaim

# Package standalone macOS .app bundle via NSH
nsh package --target macos
```

## Documentation

- [`ARCHITECTURE.md`](ARCHITECTURE.md) — First-principles architecture, 3-tier smart detection, multi-DPI model, and Phase 2+ extensibility
- [`DESIGN.md`](DESIGN.md) — NSH Design System tokens, component layer (`src/ui/`), and Motion Inventory
- [`BENCHMARKS.md`](BENCHMARKS.md) — Reproducible benchmark methodology and measured Pixpaste vs Snipaste numbers

## License

MIT — see [`LICENSE`](LICENSE).
