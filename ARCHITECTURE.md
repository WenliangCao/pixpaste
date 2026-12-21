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
| Capture-to-photon latency | Parallel `ScreenCaptureKit` (`SCScreenshotManager`) capture directly to `CGImage`, bound **zero-copy** to a hardware `CALayer` (`layer.setContents(cg_image)` with `contentsScale = backingScaleFactor`). |
| Pixel reading cost | Raw pixel access for the magnifier & visual edge detector borrows the `CGImage`'s immutable `CFData` (`CGDataProviderCopyData`) lazily — no extra full-frame RGB copy unless needed. |
| Smart detection stalls | 3-tier hybrid architecture: instant pre-snapshotted `CGWindowList` (Tier 1) + **pure-Rust integral-image visual boundary detector** (Tier 3, < 2 ms) + coalesced background-thread `AXUIElement` worker with spatial caching (Tier 2). Main thread never blocks. |
| Memory retention after capture | Dropping `CaptureSession` immediately releases all display `CGImage`s, `CFData` views, and integral tables. A pin retains only the cropped `CGImage` (`CGImageCreateWithImageInRect`). |
| Color accuracy | Full end-to-end `CGImage` pipeline preserves Display P3 / sRGB ICC color spaces and Retina DPI metadata (`72 * scale`) into both `NSPasteboard` (lossless PNG + TIFF) and `ImageIO` disk saves. |

## 2. Crate & Module Layout

```
Pixpaste/
├── crates/pixpaste-core/       # Platform-independent pure Rust domain & algorithms
│   ├── geometry.rs             # Multi-display logical/physical pixel coordinate math & HUD layout
│   ├── selection.rs            # Interactive selection state machine (hover/drag/move/8-handle resize/1px nudge)
│   ├── detect.rs               # 3-tier smart auto-detection (occlusion solver + integral-image visual edge detector)
│   ├── color.rs                # Pixel sampling, magnifier grid, HEX/RGB/HSL formatting
│   ├── config.rs               # Versioned persistent user configuration
│   └── platform.rs             # Cross-platform trait contracts for future Windows / Linux backends
└── src/                        # NSH Rust app crate (`nsh-app-pixpaste`)
    ├── lib.rs                  # NSH root, tray, global hotkeys, #[native_components(macos)] registration
    ├── state.rs                # Reactive AppStore + CaptureSession / PinRegistry
    ├── platform/macos/         # Native macOS backend (ScreenCaptureKit, CoreGraphics, ImageIO, AXUIElement, AppKit views)
    ├── ui/                     # App-owned NSH Design System styled components
    └── screens/                # Capture overlay + floating toolbar, Pin windows, Settings window
```

## 3. 3-Tier Smart Auto-Selection Algorithm

When capture begins, Pixpaste constructs a per-display detection context:

1. **Tier 1 — Window Hierarchy & Occlusion Solver (`CGWindowListCopyWindowInfo`)**
   - Snapshots all on-screen windows front-to-back in `< 1 ms`.
   - Filters out Pixpaste's own windows, invisible/0-alpha helpers, and desktop wallpaper.
   - Tracks front-to-back occlusion so clicking/hovering inside an unobstructed window selects it cleanly without occluded background windows leaking through.
2. **Tier 2 — Asynchronous Accessibility UI Elements (`AXUIElementCopyElementAtPosition`)**
   - When Accessibility permission is granted, a dedicated background worker queries the exact UI element under the cursor and walks `AXParent` up to the enclosing window to build a fine-grained element chain (button → toolbar → panel → window).
   - Coalesces rapid mouse moves so only the newest cursor coordinate is ever queried; results are memoized per capture session.
   - Gracefully disabled (zero errors, zero nags) when Accessibility permission is not granted.
3. **Tier 3 — Pure-Rust Summed-Area Table (Integral Image) Visual Boundary Detector**
   - Works on **every app, website, canvas, PDF, and image with zero extra permissions**.
   - Lazily computes a 2× downsampled horizontal edge energy table $S_h$ and vertical edge energy table $S_v$ from per-pixel color differences ($\max(|\Delta R|, |\Delta G|, |\Delta B|)$):
     $$S_h(x, y) = \sum_{i \le x, j \le y} E_h(i, j), \qquad S_v(x, y) = \sum_{i \le x, j \le y} E_v(i, j)$$
   - Evaluating the average edge strength along **any** horizontal or vertical segment takes **O(1)** (two table lookups).
   - From the cursor `(cx, cy)`, outward scans identify high-continuity enclosing top/bottom/left/right boundary lines across multiple scales (tight card/image → panel → outer container), verifies 4-sided visual coherence, and snaps each boundary to exact 1px full-resolution peak gradient.
4. **Unified Candidate Hierarchy**
   - Merges Tier 1 + Tier 2 + Tier 3 candidates containing the cursor, clips to display bounds, deduplicates rects within 3pt tolerance, and orders innermost-to-outermost.
   - Hover picks the highest-confidence tight candidate; `Tab` / `Shift+Tab` (or scroll wheel while hovering) smoothly traverses the hierarchy up to the full window or full display.

## 4. Multi-Display & Mixed-DPI Coordinate System

- All logical coordinates use **global screen points with top-left primary display origin (`y` growing downward)**, matching NSH's `displays()` and `CGWindowListCopyWindowInfo`.
- Each display owns a `DisplayInfo { id, bounds_pt, scale_factor, pixel_width, pixel_height }`.
- Converting a logical selection rect inside a display to physical capture pixels snaps outward/nearest cleanly to `[0..pixel_width, 0..pixel_height]` in `pixpaste-core::geometry`, guaranteeing **exact pixel-accurate crops** across 1x, 2x, and 3x displays, including displays with negative origins (left/above primary).
- AppKit bottom-left coordinate conversion (`primary_height - y - h`) is strictly isolated inside `src/platform/macos/`.

## 5. Future Extensibility (Phase 2+)

- **Annotations / Drawing**: Add a vector annotation layer (`pixpaste-core::annotations`) rendered inside `capture_surface` and composited onto `CGImage` on export without altering the capture or pin pipeline.
- **Cross-Platform (Windows / Linux)**: Implement `src/platform/windows/` (DXGI Desktop Duplication / Windows.Graphics.Capture + UI Automation) and `src/platform/linux/` (xdg-desktop-portal / Wayland screencopy) behind `pixpaste-core::platform` traits while reusing 100% of `pixpaste-core`, `src/ui/`, and `src/screens/`.
- **OCR / Scrolling Capture / History**: Plug directly into `CaptureSession` output actions in `src/screens/capture_overlay.rs`.
