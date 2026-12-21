# Pixpaste Benchmarks & Snipaste Comparison (`BENCHMARKS.md`)

All measurements below were collected on the **same machine under identical conditions**, with explicit separation between **measured results** and **unverified targets**.

## Test Environment

- **Hardware**: Apple M5 (8 GPU cores, arm64), Built-in Liquid Retina Display (`2560 × 1664` native / `2940 × 1912` scaled Retina backing buffer)
- **OS**: macOS 27.4 (`Build 26D5036g`)
- **Toolchain**: `rustc 1.100.1`, `nsh 0.10.1`
- **Build Profile**: `cargo build --release` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true`)
- **Comparison Target**: Snipaste (`/Applications/Snipaste.app`, resident idle process on the same host)

## 1. Idle Resource Usage: Pixpaste vs Snipaste (Measured)

| Metric | Pixpaste (Release, Idle) | Snipaste (Idle) | Improvement |
| --- | --- | --- | --- |
| **Physical Memory Footprint (`footprint`)** | **14 MB** (`0 B` IOSurface, `7.6 MB` Malloc Small, `32 KB` CG Image) | **154 MB – 184 MB** (`79 MB` IOSurface + `39 MB` Malloc Small + `26–55 MB` Malloc Large) | **~11× lower (~91% less RAM)** |
| **Idle CPU (`ps` over 5s window)** | **0.0%** (`0.00s` CPU time delta over 5s; zero polling timers) | **0.0%** | Strictly event-driven |
| **Release Executable / App Size** | **16 MB** stripped native binary | **93 MB** (`/Applications/Snipaste.app`) | **~5.8× smaller** |

## 2. Live Native macOS Capture Pipeline (Measured, `2940 × 1912` Retina)

Command:

```sh
cargo build --release
./target/release/nsh-app-pixpaste --bench-capture
```

| Stage | Cold Run | Warm Avg (5 runs) | Notes |
| --- | --- | --- | --- |
| **ScreenCaptureKit Capture (`captureScreenshotWithRect:`)** | 60.45 ms | **29.20 ms** | Zero-copy `CGImage`, `showsCursor = false`, Display P3 / SDR |
| **Window Enumeration (`CGWindowListCopyWindowInfo`)** | 36.50 ms | **0.76 ms** | Cold includes first WindowServer Mach connection |
| **Visual Edge Index (`VisualEdgeIndex::build`)** | 5.99 ms | **4.88 ms** | Prewarmed on background thread (**0 ms** added to freeze!) |
| **3-Tier Smart Auto-Selection Query** | 64.5 µs | **30.6 µs** | **> 32,000 queries/sec** (270× faster than 120Hz frame budget) |
| **Crop (`1280 × 800` px) + Lossless PNG (`ImageIO`)** | 18.82 ms | **18.16 ms** | 819.2 KiB lossless PNG preserving ICC profile & Retina DPI |
| **Real-Desktop 5×5 Smart Detection Probe** | — | **25/25 windows, 16/25 visual sub-regions** | Measured on live desktop *without* Accessibility permission |

## 3. Core Algorithm Micro-Benchmarks (`pixpaste-core`, Measured)

Command:

```sh
cargo run --release -p pixpaste-core --example bench_core
```

| Resolution | `VisualEdgeIndex::build` | Temp SAT Memory (Dropped on Exit) | 3-Tier Smart Query | 13×9 Magnifier Sample |
| --- | --- | --- | --- | --- |
| **2560 × 1664 @2x** (MacBook Liquid Retina) | **4.94 ms** | 10.17 MiB | **4.9 µs** | **0.27 µs** |
| **5120 × 2880 @2x** (5K Studio Display) | **10.08 ms** | 35.19 MiB | **5.5 µs** | **0.23 µs** |

## 4. Memory Reclamation Across Repeated Captures (Measured)

Command:

```sh
./target/release/nsh-app-pixpaste --bench-reclaim
```

- **Baseline before first capture (no UI windows)**: `2.3 MB` physical footprint
- **Active capture (`2940 × 1912` frozen `CGImage` + lazy `CFData` + SAT)**: `18 MB`
- **After 5 consecutive full-screen captures & clears**: **`18 MB` flat** — zero cumulative growth, zero retained capture buffers (macOS ScreenCaptureKit / system allocator retains one warm ~15 MB internal pool after first invocation and never grows across subsequent sessions).

## 5. Clearly Distinguished: Not Yet Hardware-Verified Targets

The following items are implemented in code and covered by unit tests, but were **not yet physically verified on live hardware** during this single-display session:

- **Physical multi-monitor / mixed-DPI setup** (e.g., 1x external monitor + 2x Retina laptop with negative coordinates): coordinate transforms and clamping are verified by unit tests in `crates/pixpaste-core/src/geometry.rs`, but live multi-monitor capture requires plugging in a physical secondary display.
- **Tier 2 Accessibility (`AXUIElement`) live probing**: implemented with coalesced background worker (`src/platform/macos/accessibility.rs`), not yet live-exercised because Accessibility permission is currently `false` for the terminal runner on this host.
- **Snipaste internal capture latency**: Snipaste is closed-source and provides no programmatic latency counter, so capture latency is measured directly for Pixpaste rather than compared against Snipaste's internal timer.
- **Long-horizon energy impact (`powermetrics` / Activity Monitor 12hr Energy Impact)**: verified zero CPU delta over 5s idle window; multi-hour battery drain profiling remains a follow-up check.
