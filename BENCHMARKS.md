# Pixpaste Benchmarks & Snipaste Comparison (`BENCHMARKS.md`)

> **Superseded in part** by the [outside comparison of 2026-12-21](docs/benchmarks/2026-12-21-snipaste/README.md), which drives both released apps with the same input. Section 1 compares a fresh Pixpaste with a Snipaste that had been in use for days; freshly launched they take 14.5 MB and 37.7 MB. The numbers after optimizing are in the [comparison of 2026-12-22](docs/benchmarks/2026-12-22-optimized/README.md), and the latest in the [one after the rework](docs/benchmarks/2026-12-22-reworked/README.md). Section 2 was measured before that. Section 4 does not open the capture window and so missed the memory that real captures kept in 0.1.0.

All measurements below were collected on the **same machine under identical conditions**, with explicit separation between **measured results** and **unverified targets**.

## Test Environment

- **Hardware**: Apple M5 (8 GPU cores, arm64), Built-in Liquid Retina Display (`2560 × 1664` native / `2940 × 1912` scaled Retina backing buffer)
- **OS**: macOS 27.4 (`Build 26D5036g`)
- **Toolchain**: `rustc 1.100.1`, `cargo 1.102.0` (`huacnlee/cargo`), `nsh 0.10.1`
- **Build Profile**: `cargo build --release` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true`)
- **Comparison Target**: Snipaste (`/Applications/Snipaste.app`, resident idle process on the same host)

## 1. Idle Resource Usage: Pixpaste vs Snipaste (Measured)

| Metric | Pixpaste (Release, Idle) | Snipaste (Idle) | Improvement |
| --- | --- | --- | --- |
| **Physical Memory Footprint (`footprint`)**, before the first capture | **14 MB** | **154 MB – 184 MB** (`79 MB` IOSurface + `39 MB` Malloc Small + `26–55 MB` Malloc Large) | **~11× lower (~91% less RAM)** |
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
| **Window list** (ScreenCaptureKit + `xcap`) | 46.80 ms | **15.54 ms** | Also finds the displays to capture |
| **Screen capture** (`SCScreenshotManager`, to sRGB pixels) | 113.95 ms | **48.42 ms** | Without the cursor |
| **Visual edge index** (`VisualEdgeIndex::build`) | 4.48 ms | **4.05 ms** | In the background, adds nothing to the freeze |
| **3-tier smart query** | 66.4 µs | **54.3 µs** | |
| **Crop (`1280 × 800` px) + lossless PNG** | 5.62 ms | **5.11 ms** | 990 KiB |

Before `unsafe` code was removed, the same machine measured 29.20 ms for the capture, 0.76 ms for the window list and 18.16 ms for crop + PNG. The freeze is about 34 ms slower: ScreenCaptureKit's window query replaced a direct call, and the pixels are now copied and converted to sRGB. Encoding is faster.

## 3. Core Algorithm Micro-Benchmarks (`pixpaste-core`, Measured)

Command:

```sh
cargo run --release -p pixpaste-core --example bench_core
```

| Resolution | `VisualEdgeIndex::build` | Index Memory (Dropped on Exit) | 3-Tier Smart Query | 13×9 Magnifier Sample |
| --- | --- | --- | --- | --- |
| **2560 × 1664 @2x** (MacBook Liquid Retina) | **2.40 ms** | 0.25 MiB | **11.5 µs** | **0.26 µs** |
| **5120 × 2880 @2x** (5K Studio Display) | **5.12 ms** | 0.89 MiB | **10.5 µs** | **0.21 µs** |

## 4. Memory Reclamation Across Repeated Captures (Measured)

Command:

```sh
./target/release/nsh-app-pixpaste --bench-reclaim
```

- **Before the first capture (no UI windows)**: `2.3 MB` physical footprint
- **During a capture** (`2940 × 1912` pixels + edge index): `41 MB`
- **After 5, 10 and 15 captures, all closed**: `41 MB`, `41 MB`, `42 MB`. Nothing accumulates. The memory is macOS's allocator keeping freed blocks for reuse: with that cache off (`MallocLargeCache=0`) the same run ends at `6.5 MB`.

## 5. Clearly Distinguished: Not Yet Hardware-Verified Targets

The following items are implemented in code and covered by unit tests, but were **not yet physically verified on live hardware** during this single-display session:

- **Physical multi-monitor / mixed-DPI setup** (e.g., 1x external monitor + 2x Retina laptop with negative coordinates): coordinate transforms and clamping are verified by unit tests in `crates/pixpaste-core/src/geometry.rs`, but live multi-monitor capture requires plugging in a physical secondary display.
- **Snipaste internal capture latency**: Snipaste is closed-source and provides no programmatic latency counter, so capture latency is measured directly for Pixpaste rather than compared against Snipaste's internal timer.
- **Long-horizon energy impact (`powermetrics` / Activity Monitor 12hr Energy Impact)**: verified zero CPU delta over 5s idle window; multi-hour battery drain profiling remains a follow-up check.
