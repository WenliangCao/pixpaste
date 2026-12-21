//! Reproducible micro-benchmarks for `pixpaste-core` at 2560x1664 (MacBook Liquid Retina)
//! and 5120x2880 (5K Retina) resolutions.
//!
//! Run with:
//! `cargo run --release -p pixpaste-core --example bench_core`

use std::hint::black_box;
use std::time::Instant;

use pixpaste_core::color::sample_magnifier_grid;
use pixpaste_core::detect::{
    DetectionConfig, DisplayDetector, PixelBufferRef, PixelFormat, VisualEdgeIndex,
    WindowCandidate,
};
use pixpaste_core::geometry::{DisplayInfo, Point2f, Rect2f};

fn build_realistic_frame(w: u32, h: u32) -> Vec<u8> {
    let mut data = vec![0u8; (w * h * 4) as usize];
    let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, r: u8, g: u8, b: u8| {
        for y in y0..y1.min(h) {
            let row = (y * w) as usize * 4;
            for x in x0..x1.min(w) {
                let off = row + x as usize * 4;
                data[off] = b;
                data[off + 1] = g;
                data[off + 2] = r;
                data[off + 3] = 255;
            }
        }
    };
    fill(0, 0, w, h, 28, 30, 36);
    // Sidebar
    fill(0, 0, w / 5, h, 22, 24, 29);
    // Main app card
    fill(w / 5 + 40, 80, w - 60, h - 80, 40, 43, 52);
    // Nested content cards
    for col in 0..3 {
        let cx0 = w / 5 + 80 + col * ((w * 3 / 5) / 3);
        let cx1 = cx0 + (w * 3 / 5) / 3 - 40;
        fill(cx0, 140, cx1, h / 2, 248, 249, 251);
        fill(cx0 + 24, h / 2 - 110, cx0 + 220, h / 2 - 40, 10, 132, 255);
    }
    data
}

fn bench_resolution(label: &str, w: u32, h: u32, scale: f64) {
    let data = build_realistic_frame(w, h);
    let buf = PixelBufferRef {
        data: &data,
        width: w,
        height: h,
        bytes_per_row: (w * 4) as usize,
        format: PixelFormat::Bgra8,
    };

    // 1. Integral-image visual index build (10 iterations)
    let iters_build = 10;
    let t0 = Instant::now();
    let mut index = VisualEdgeIndex::build(&buf, scale);
    for _ in 1..iters_build {
        index = black_box(VisualEdgeIndex::build(&buf, scale));
    }
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters_build as f64;

    let display = DisplayInfo {
        id: 1,
        name: label.to_owned(),
        bounds: Rect2f::new(0.0, 0.0, w as f64 / scale, h as f64 / scale),
        scale_factor: scale,
        pixel_width: w,
        pixel_height: h,
        is_primary: true,
    };
    let windows = vec![WindowCandidate {
        id: 1,
        owner_pid: 42,
        owner_name: "DemoApp".into(),
        title: "Workspace".into(),
        bounds: Rect2f::new(0.0, 0.0, w as f64 / scale, h as f64 / scale),
        layer: 0,
        alpha: 1.0,
    }];
    let detector = DisplayDetector::new(display.clone(), &windows, Some(index));

    // 2. Per-cursor 3-tier smart query (1000 iterations)
    let probe = Point2f::new(
        (w as f64 / scale) * 0.35,
        (h as f64 / scale) * 0.32,
    );
    let iters_query = 1000;
    let t1 = Instant::now();
    let mut found = 0usize;
    for i in 0..iters_query {
        let p = Point2f::new(probe.x + (i % 7) as f64, probe.y + (i % 5) as f64);
        let cands = detector.query(p, &[], Some(&buf), DetectionConfig::default());
        found = black_box(cands.len());
    }
    let query_us = t1.elapsed().as_secs_f64() * 1_000_000.0 / iters_query as f64;

    // 3. Magnifier 13x9 pixel grid sampling (10,000 iterations)
    let iters_loupe = 10_000;
    let t2 = Instant::now();
    for i in 0..iters_loupe {
        let g = sample_magnifier_grid(&buf, (w / 2) + (i % 16), (h / 2) + (i % 16), 13, 9);
        black_box(g.center_color);
    }
    let loupe_us = t2.elapsed().as_secs_f64() * 1_000_000.0 / iters_loupe as f64;

    let sat_bytes = detector
        .visual_index
        .as_ref()
        .map(|i| {
            (i.sat_h.capacity() + i.sat_v.capacity()) * size_of::<u32>()
                + (i.edge_h.capacity() + i.edge_v.capacity())
        })
        .unwrap_or(0);

    println!(
        "{label} ({w}x{h} @{scale}x):\n  \
         VisualEdgeIndex::build : {build_ms:.2} ms (temp mem: {:.2} MiB)\n  \
         Smart query (3-tier)   : {query_us:.1} µs ({found} candidates)\n  \
         Magnifier 13x9 sample  : {loupe_us:.2} µs",
        sat_bytes as f64 / (1024.0 * 1024.0)
    );
}

fn main() {
    println!("=== Pixpaste Core Benchmarks ===");
    bench_resolution("MacBook Liquid Retina", 2560, 1664, 2.0);
    bench_resolution("Studio Display 5K", 5120, 2880, 2.0);
}
