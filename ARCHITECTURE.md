# Pixpaste Architecture (`ARCHITECTURE.md`)

Pixpaste is designed from first principles to deliver **Snipaste-caliber capture, smart region detection, and pinning UX** at a fraction of the memory footprint, CPU usage, and latency.

## 1. First-Principles Performance Model

Why do traditional cross-platform screenshot tools (such as Qt-based Snipaste, which idles around ~170–185 MB footprint on macOS) consume so much memory?

1. **Retained backing stores & heavyweight widget frameworks**: Qt / Electron keep large GPU `IOSurface` backing stores and framework allocations resident even when idle.
2. **Repeated full-screen pixel copies**: Capturing a Retina display (e.g. `2560 × 1664 × 4 ≈ 17 MB`, or `5120 × 2880 × 4 ≈ 59 MB` on 5K) and copying it into QImage -> QPixmap -> texture -> PNG buffer multiplies peak memory and adds tens of milliseconds of latency.
3. **Synchronous Accessibility IPC on mouse-move**: Calling `AXUIElementCopyElementAtPosition` on the UI thread stalls 120Hz cursor tracking whenever a target app (Electron, Chrome, IDE) responds slowly.

Pixpaste eliminates all three bottlenecks by design:

| Bottleneck | Pixpaste First-Principles Solution |
| --- | --- |
| Idle memory bloat | Pure Rust + NSH (`default-features = false`, zero JS VM, zero WebView, zero Qt). Resident menu-bar accessory process holds **zero open windows and zero image buffers** while idle. Settings window is created on demand and destroyed on close. |
| Idle CPU / energy | 100% event-driven (`NSApplication` runloop + Carbon `RegisterEventHotKey` via NSH). Zero polling timers, zero background threads running while idle. |
| Capture-to-photon latency | Every display is captured in parallel (`SCScreenshotManager`, by region, since a content filter leaves window shadows out; macOS before 15.2 falls back to a content filter), using display bounds read directly from `CGDisplay::active_displays` / `CGDisplayBounds`. The window list (`CGWindowListCopyWindowInfo`, ~0.35 ms warm) runs in parallel with pixel readback so windows are suggested on frame zero. The overlay is a non-activating panel, so the app in front stays as captured. Moving the pointer only re-binds the few small views over it. A granted permission is not asked for again before a capture (20 ms each time); a capture that fails asks. |
| Pixel reading cost | Core Graphics converts a capture to sRGB in strips, one per core. The edge detector and the export share the one buffer (`RgbaImage`, reference counted), and copying the whole picture shares it too. The picture shown is a copy whose first pixel is 254/255 opaque, so that NSH puts it in an `IOSurface`. The magnifier is that same picture, enlarged without smoothing and moved under its grid, so a move of the pointer draws nothing. |
| Encoding cost | PNG, JPEG and TIFF are encoded in strips on all cores and joined into one ordinary file (`encode.rs`). |
| Smart detection stalls | 3-tier hybrid architecture: window list taken right after the capture (Tier 1) + **pure-Rust visual boundary detector** (Tier 3, its index about 0.5 ms for a 2940 × 1912 display, built with the capture) + coalesced background-thread `AXUIElement` worker with spatial caching (Tier 2). Main thread never blocks. |
| Memory retention after capture | The overlay windows own the `CaptureSession`; closing them drops the pixels and the edge indexes. A pin's window owns only its cropped copy. There is no global registry of images. An opaque buffer would be shown as a `CGImage`, whose decoded copy Core Graphics keeps after the window closes (`RgbaImage::surface_pixels`). |
| Window edges | When the selection is exactly a window's frame, that window is captured again on its own (desktop-independent filter, no shadow, ~150 ms). Its clear corners and its outermost point replace the frozen pixels, which carry the desktop and the border the screen draws; the rest stays frozen. PNG and TIFF keep the alpha; JPEG puts it over white. If the window is gone, the frozen pixels are used. |
| Color accuracy | Pixels are converted to sRGB as they are read, which may round a channel by 1/255, so the magnifier's `#RRGGBB` is the value CSS and design tools use, and exports are tagged sRGB with Retina DPI (`72 * scale`). The cost: Display P3 colors outside sRGB are clipped. |
| Memory safety | No `unsafe` in the repository (`unsafe_code = "forbid"` in every crate). System services come from NSH or crates with safe interfaces: `screencapturekit`, `core-graphics`, `axuielement`, and the safe functions of `objc2-*`. |

## 2. Crate & Module Layout

```
Pixpaste/
├── crates/pixpaste-core/       # Platform-independent pure Rust domain & algorithms
│   ├── geometry.rs             # Multi-display logical/physical pixel coordinate math & HUD layout
│   ├── overlay.rs              # What one display's overlay shows: selection + smart candidates
│   ├── selection.rs            # Interactive selection state machine (hover/drag/move/8-handle resize/1px nudge)
│   ├── detect.rs               # 3-tier smart auto-detection (occlusion solver + bit-per-cell visual edge detector)
│   ├── image.rs                # Owned sRGB pixels: drawing in strips, crop, cut out, overlay
│   ├── encode.rs               # PNG / JPEG / TIFF, encoded in strips on all cores
│   ├── parallel.rs             # Work shared out to all cores
│   ├── pin.rs                  # Zoom and opacity of a pinned image
│   ├── color.rs                # Pixel sampling, HEX/RGB/HSL formatting
│   ├── config.rs               # Versioned persistent user configuration
│   └── platform.rs             # Permission status and capture metrics a backend reports
└── src/                        # NSH Rust app crate (`nsh-app-pixpaste`)
    ├── lib.rs                  # NSH root, tray, global hotkeys, capabilities
    ├── state.rs                # Reactive AppStore: capture and pin window lifecycle, export
    ├── session.rs              # CaptureSession: frozen displays and windows, crop, pin
    ├── update.rs               # Check, download (patch or whole app), install and restart, with `nsh-updater`
    ├── platform/macos/         # Capture, window list, Accessibility probe, permissions
    ├── ui/                     # App-owned NSH Design System styled components
    └── screens/                # Capture overlay + floating toolbar, Pin windows, Settings window
```

## 3. 3-Tier Smart Auto-Selection Algorithm

When capture begins, Pixpaste constructs a per-display detection context:

1. **Tier 1 — Window Hierarchy & Occlusion Solver**
   - `CGWindowListCopyWindowInfo` returns all on-screen windows atomically in front-to-back order (~0.35 ms warm; pre-warmed at launch) via safe `objc2-core-graphics` / `objc2-foundation` wrappers.
   - Filters out Pixpaste's own windows, non-shareable and `alpha <= 0.05` windows, tiny helpers, desktop wallpaper, and windows above the normal layer that cover a whole display (the Dock keeps a clear layer-20 full-display window whose `kCGWindowAlpha` is still `1.0`).
   - Tracks front-to-back occlusion so clicking/hovering inside an unobstructed window selects it cleanly without occluded background windows leaking through.
2. **Tier 2 — Asynchronous Accessibility UI Elements (`axuielement`)**
   - When Accessibility permission is granted, a dedicated background worker queries the exact UI element under the cursor and walks `AXParent` up to the enclosing window to build a fine-grained element chain (button → toolbar → panel → window).
   - Coalesces rapid mouse moves so only the newest cursor coordinate is ever queried; results are memoized per capture session.
   - Gracefully disabled (zero errors, zero nags) when Accessibility permission is not granted.
3. **Tier 3 — Pure-Rust Visual Boundary Detector**
   - Works on **every app, website, canvas, PDF, and image with zero extra permissions**.
   - Marks, on a 2× downsampled grid, the cells whose color differs from the one above ($E_h$) and from the one to the left ($E_v$) by 14 or more in a channel ($\max(|\Delta R|, |\Delta G|, |\Delta B|)$).
   - Keeps one bit per cell: $E_h$ row by row, $E_v$ column by column. The edge density along **any** horizontal or vertical segment is then the number of set bits in a few adjacent words. A 2940 × 1912 display takes 0.34 MiB. The loops take the channels apart in groups of 64 cells, which the compiler turns into SIMD without `unsafe`.
   - From the cursor `(cx, cy)`, outward scans identify high-continuity enclosing top/bottom/left/right boundary lines across multiple scales (tight card/image → panel → outer container), verifies 4-sided visual coherence, and snaps each boundary to exact 1px full-resolution peak gradient.
4. **Unified Candidate Hierarchy**
   - Merges Tier 1 + Tier 2 + Tier 3 candidates containing the cursor, clips to display bounds, deduplicates rects within 3pt tolerance, and orders innermost-to-outermost.
   - Hover picks the highest-confidence tight candidate; `Tab` / `Shift+Tab` (or scroll wheel while hovering) smoothly traverses the hierarchy up to the full window or full display.

## 4. Multi-Display & Mixed-DPI Coordinate System

- All logical coordinates use **global screen points with top-left primary display origin (`y` growing downward)**, matching NSH and ScreenCaptureKit.
- Each display owns a `DisplayInfo { id, bounds_pt, scale_factor, pixel_width, pixel_height }`.
- Converting a logical selection rect inside a display to physical capture pixels snaps outward/nearest cleanly to `[0..pixel_width, 0..pixel_height]` in `pixpaste-core::geometry`, guaranteeing **exact pixel-accurate crops** across 1x, 2x, and 3x displays, including displays with negative origins (left/above primary).

## 5. Future Extensibility (Phase 2+)

- **Annotations / Drawing**: Add a vector annotation layer (`pixpaste-core::annotations`) drawn over the frozen picture in `src/screens/capture_overlay.rs` and composited into `RgbaImage` on export without altering the capture or pin pipeline.
- **Cross-Platform (Windows / Linux)**: Implement `src/platform/windows/` (DXGI Desktop Duplication / Windows.Graphics.Capture + UI Automation) and `src/platform/linux/` (xdg-desktop-portal / Wayland screencopy) with the functions `src/platform/stub.rs` lists, reusing 100% of `pixpaste-core`, `src/ui/`, and `src/screens/`.
- **OCR / Scrolling Capture / History**: Plug directly into `CaptureSession` output actions in `src/screens/capture_overlay.rs`.
