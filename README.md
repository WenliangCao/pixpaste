# Pixpaste

**Pixpaste** is an ultra-lightweight, native, future-open-source screenshot and screen-pinning tool built with **Rust**, **Native Shell (NSH)**, and macOS system services (`ScreenCaptureKit`, Accessibility) reached only through safe interfaces: the repository contains no `unsafe` code, and `unsafe_code = "forbid"` keeps it that way.

Designed as a modern, open, first-principles alternative to Snipaste — preserving its effortless capture, smart auto-selection, and floating pin ergonomics with a smaller idle footprint (`14.5 MB` vs Snipaste's `37.7 MB`, both freshly launched on Apple Silicon; see the [comparison](docs/benchmarks/2026-12-21-snipaste/README.md) and the [one after optimizing](docs/benchmarks/2026-12-22-optimized/README.md)).

## Phase 1 Features

- **Near-Instant Global Shortcut Capture**: Native Carbon global hotkey (`F1` default, customizable in Preferences) freezes every display at once through `ScreenCaptureKit`; the first frame shows about `103 ms` after the key on one `2940×1912` Retina display (Snipaste: `116 ms`), and the app in front keeps the focus.
- **3-Tier Smart Auto-Selection** (no lag, works even without Accessibility permission):
  1. **Tier 1 (Windows)**: front-to-back window list with occlusion solving.
  2. **Tier 2 (Accessibility UI Elements)**: Optional coalesced background-thread `AXUIElement` ancestor probe (never stalls 120Hz cursor tracking).
  3. **Tier 3 (Pure-Rust Visual Boundary Detector)**: Summed-Area Table (Integral Image) O(1) continuous-border detector (`~54 µs/query`) with 1px full-resolution edge snapping for cards, images, modals, buttons, and web/canvas regions.
  - The window under the pointer is suggested first. Press `Tab` / `Shift+Tab` or scroll wheel while hovering to smoothly step across the candidate hierarchy (`Element ↔ Region ↔ Window ↔ Display`).
- **Precision Manual Selection & Pixel Magnifier**:
  - Click-and-drag selection (`Shift` for 1:1 square), move interior, 8-handle resize with seamless edge flipping.
  - 13×9 nearest-neighbor physical pixel magnifier (loupe) with live `X, Y`, `W × H`, and `#RRGGBB` / `RGB` color readout (`C` to copy color, `Shift` toggles format).
  - 1pt / 1-physical-pixel keyboard nudging (`Arrows` / `WASD`, `Option` for 1 physical pixel, `Shift` to resize).
- **Lossless Export & Clipboard**:
  - PNG / TIFF / JPEG saving and lossless PNG + TIFF copy in **sRGB**, with **Retina DPI metadata**. Colors only a wide-gamut (Display P3) screen can show are clipped to sRGB.
- **Independent Always-On-Top Floating Pins (贴图)**:
  - Opens at exact captured screen coordinates (zero visual jump), dragging by the system, scroll-to-zoom (`25%–500%`), `Option + Scroll` opacity (`20%–100%`), double-click / `Esc` / `⌘W` to close, and native right-click menu.
- **Extreme Efficiency**:
  - Pure Rust + NSH (`default-features = false`, zero JS VM, zero WebView, menu-bar accessory app).
  - **14 MB** idle physical footprint, **0.0%** idle CPU. After 20 captures it rests at 97 MB. In 0.1.0 each capture kept about 21 MB until the app quit.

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

- macOS 14.0+ (Apple Silicon or Intel; Liquid Glass on macOS 26+)
- Rust, with the [`huacnlee/cargo`](https://github.com/huacnlee/cargo) build of Cargo (`cargo -V` names it); see [`AGENTS.md`](AGENTS.md)
- Optional: [NSH CLI](https://nsh.dev) (`nsh`) for `.app` packaging

### Build, Run & Test

```sh
# Run the unit tests and the headless UI tests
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
