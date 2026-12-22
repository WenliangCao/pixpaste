# Pixpaste

English | [简体中文](README.zh-CN.md)

Pixpaste takes screenshots on macOS and pins them on the screen. It lives in the menu bar, and is written in Rust with [Native Shell (NSH)](https://nsh.dev). The interface is in Chinese.

[Download the latest release](https://github.com/WenliangCao/pixpaste/releases/latest) · [Changes in 0.2.0](https://github.com/WenliangCao/pixpaste/releases/tag/v0.2.0)

## Install

Needs macOS 14 or later and a Mac with Apple silicon.

1. Download `Pixpaste-0.2.0-macos-arm64.zip`, unzip it and drag `Pixpaste.app` to Applications.
2. The app is signed with a development certificate and not notarized by Apple. If macOS blocks it, choose to open it anyway in `System Settings → Privacy & Security`.
3. Grant Screen Recording when you take the first screenshot, then open Pixpaste again. Accessibility is optional: with it, single controls are detected too.

Pixpaste has no Dock icon and no window at launch. Open the app again to show its preferences.

## Features

**Capture**

- Press `F1` in any app, and every display freezes. The app in front keeps the focus. The shortcut can be changed in the preferences.
- The window, control or area under the pointer is suggested; a click selects it. `Tab`, `Shift+Tab` or the scroll wheel go to a larger or smaller one. Without Accessibility, windows and areas of the picture are still detected.
- Drag to select freely (`Shift` for a square), then move the selection or resize it with its 8 handles or the keyboard.
- The magnifier shows the pixels, the position and the color under the pointer. `C` copies the color.
- `M` covers parts of the selection with a mosaic of random blocks, which keep nothing of the layout below.
- A whole window is captured with clear rounded corners, without what is behind it.

**Pins**

- `T` pins the selection where it was, above all other windows.
- Scroll to zoom from 25% to 500%. From 200% on the pixels stay sharp. `Option` + scroll changes the opacity.
- A double click closes a pin. Copy, save and more are in its context menu.

**Copy and save**

- Copies are lossless. Files are PNG, JPEG or TIFF, in sRGB and with the density of a Retina display. Colors outside sRGB (Display P3) are clipped to it.

## Keyboard shortcuts

| Where | Keys | Action |
| --- | --- | --- |
| Anywhere | `F1` (can be changed) | Take a screenshot |
| Capture | `Click` | Select what is suggested |
| Capture | `Tab` / `Shift+Tab` / Scroll | Suggest a larger or smaller area |
| Capture | Arrows / `WASD` | Move the selection by 1 pt (`Option`: 1 pixel, `Shift`: resize) |
| Capture | `⌘A` | Select the whole display |
| Capture | `C` | Copy the color (`Shift` switches between `#RRGGBB` and `RGB`) |
| Capture | `M` / `⌘Z` | Mosaic tool / undo a mosaic |
| Capture | `Enter` / `⌘C` / Double click | Copy |
| Capture | `T` / `F3` | Pin |
| Capture | `⌘S` | Save |
| Capture | `Esc` / Right click | Clear the selection, then leave |
| Pin | Drag / Scroll / `Option` + Scroll | Move / zoom / opacity |
| Pin | `+` / `-` / `0` | Zoom in / out / actual size |
| Pin | `⌘C` / `⌘S` | Copy / save |
| Pin | `Esc` / `⌘W` / Double click | Close |

A new pin hears the keyboard after a click on it.

## Compared with Snipaste

Medians on one Mac (Apple M5, macOS 27.4, 2940×1912, 60 Hz), measured on 2026-12-22 shortly before 0.2.0. The [full report](docs/benchmarks/2026-12-22-reworked/README.md) has the method, the limits and the raw data (in Chinese).

| | Pixpaste | Snipaste 2.11.3 |
| --- | ---: | ---: |
| Shortcut to capture window, 1–2 s apart | 74 ms | **71 ms** |
| Shortcut to capture window, in a row | **53 ms** | 72 ms |
| Copy 640×400 pt | **16 ms** | 35 ms |
| Copy the whole screen | **50 ms** | 207 ms |
| Save the whole screen as PNG | **56 ms** | 118 ms |
| Create a pin | 43 ms | **34 ms** |
| Memory, just launched | **15 MB** | 39 MB |
| Memory, 30 s after 20 captures | **51 MB** | 143 MB |

## Known limits

- Tried on macOS 27 with one display. Several displays, mixed scales and older versions of macOS have not been tried on real machines.
- Snipaste uses `F1` too. Change one of them if both run.

## Build

Needs Rust with the [`huacnlee/cargo`](https://github.com/huacnlee/cargo) build of Cargo (`cargo -V` names it), and the [NSH CLI](https://nsh.dev) for the app bundle. See [`AGENTS.md`](AGENTS.md) for the rules of this repository.

```sh
# Unit tests and headless UI tests
cargo test --workspace

# Run it
cargo run --release

# Package the app; a stable certificate keeps the permissions between builds
nsh package --target macos --sign "Apple Development"

# Benchmarks
cargo run --release -p pixpaste-core --example bench_core
cargo run --release -- --bench-capture
```

## Documentation

- [`ARCHITECTURE.md`](ARCHITECTURE.md): structure, detection and displays
- [`DESIGN.md`](DESIGN.md): tokens, components, motion and keyboard
- [`BENCHMARKS.md`](BENCHMARKS.md): how it is measured

The repository's own code contains no `unsafe`, which `unsafe_code = "forbid"` enforces.

## License

MIT, see [`LICENSE`](LICENSE).
