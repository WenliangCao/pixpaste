//! Times the core's operations, as `blood/bench/ops.blood` on the branch `experiment/blood-rewrite`
//! does for the Blood version.
//!
//! `cargo run --release -p pixpaste-core --example bench_ops -- [WIDTH HEIGHT FILE]...`
//!
//! A file holds raw pixels, blue first.

use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use pixpaste_core::color::sample_magnifier_grid;
use pixpaste_core::config::ImageFormat;
use pixpaste_core::detect::{
    DetectionConfig, DisplayDetector, PixelBufferRef, PixelFormat, VisualEdgeIndex, WindowCandidate,
};
use pixpaste_core::geometry::{DisplayInfo, PixelRect, Point2f, Rect2f};
use pixpaste_core::image::RgbaImage;
use pixpaste_core::mosaic::mosaic;

fn report(name: &str, mut took: Vec<f64>) {
    took.sort_by(f64::total_cmp);
    println!("{name}\t{}\t{}", took[took.len() / 2], took[0]);
}

/// Prints the median and the least of `runs` in microseconds.
fn time<T>(name: &str, runs: usize, mut f: impl FnMut() -> T) {
    let took = (0..runs)
        .map(|_| {
            let start = Instant::now();
            black_box(f());
            start.elapsed().as_nanos() as f64 / 1000.0
        })
        .collect();
    report(name, took);
}

fn view(data: &[u8], width: u32, height: u32) -> PixelBufferRef<'_> {
    PixelBufferRef {
        data,
        width,
        height,
        bytes_per_row: width as usize * 4,
        format: PixelFormat::Bgra8,
    }
}

/// The desktop that `bench_core` draws.
fn desktop(w: u32, h: u32) -> Vec<u8> {
    let mut data = vec![0u8; (w * h * 4) as usize];
    let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, [r, g, b]: [u8; 3]| {
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                let at = (y * w + x) as usize * 4;
                data[at..at + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    };
    fill(0, 0, w, h, [28, 30, 36]);
    fill(0, 0, w / 5, h, [22, 24, 29]);
    fill(w / 5 + 40, 80, w - 60, h - 80, [40, 43, 52]);
    for col in 0..3 {
        let x0 = w / 5 + 80 + col * ((w * 3 / 5) / 3);
        fill(x0, 140, x0 + (w * 3 / 5) / 3 - 40, h / 2, [248, 249, 251]);
        fill(x0 + 24, h / 2 - 110, x0 + 220, h / 2 - 40, [10, 132, 255]);
    }
    data
}

fn synthetic(w: u32, h: u32) {
    let data = desktop(w, h);
    let pixels = view(&data, w, h);
    let size = format!("{w}x{h}");
    time(&format!("edges {size}"), 60, || {
        VisualEdgeIndex::build(&pixels, 2.0).memory_bytes()
    });
    let bounds = Rect2f::new(0.0, 0.0, f64::from(w) / 2.0, f64::from(h) / 2.0);
    let display = DisplayInfo {
        id: 1,
        name: String::new(),
        bounds,
        scale_factor: 2.0,
        pixel_width: w,
        pixel_height: h,
        is_primary: true,
    };
    let window = WindowCandidate {
        id: 1,
        owner_pid: 42,
        owner_name: String::new(),
        title: String::new(),
        bounds,
        layer: 0,
        alpha: 1.0,
    };
    let index = Arc::new(VisualEdgeIndex::build(&pixels, 2.0));
    let detector = DisplayDetector::new(display, &[window], Some(index));
    time(&format!("query x1000 {size}"), 60, || {
        (0..1000)
            .map(|i| {
                let at = Point2f::new(
                    bounds.width * 0.35 + f64::from(i % 7),
                    bounds.height * 0.32 + f64::from(i % 5),
                );
                detector
                    .query(at, &[], Some(&pixels), DetectionConfig::default())
                    .len()
            })
            .sum::<usize>()
    });
    time(&format!("magnifier x1000 {size}"), 60, || {
        (0..1000)
            .map(|i| {
                let grid = sample_magnifier_grid(&pixels, w / 2 + i % 16, h / 2 + i % 16, 13, 9);
                u64::from(black_box(grid).center_color.r)
            })
            .sum::<u64>()
    });
}

fn real(name: &str, w: u32, h: u32, data: &[u8]) -> Result<(), String> {
    let pixels = view(data, w, h);
    time(&format!("edges {name}"), 60, || {
        VisualEdgeIndex::build(&pixels, 2.0).memory_bytes()
    });
    let mut took = Vec::new();
    for _ in 0..60 {
        let copy = data.to_vec();
        let start = Instant::now();
        let image = RgbaImage::from_bgra(w, h, copy)?;
        took.push(start.elapsed().as_nanos() as f64 / 1000.0);
        black_box(image);
    }
    report(&format!("bgra-to-rgba {name}"), took);
    let shot = RgbaImage::from_bgra(w, h, data.to_vec())?;
    let area = PixelRect::new(w / 8, h / 8, 1600, 1200);
    time(&format!("crop {name}"), 60, || shot.crop(area));
    let part = shot.crop(area)?;
    time(&format!("mosaic {name}"), 60, || {
        mosaic(&part, PixelRect::new(0, 0, 1600, 1200), 16, 9)
    });
    for (format, label) in [
        (ImageFormat::Png, "png"),
        (ImageFormat::Jpeg, "jpeg"),
        (ImageFormat::Tiff, "tiff"),
    ] {
        time(&format!("{label} {name}"), 20, || {
            part.encode(format, 2.0, 92)
        });
        let bytes = part.encode(format, 2.0, 92)?.len();
        println!("{label}-bytes {name}\t{bytes}\t0");
    }
    Ok(())
}

fn main() -> Result<(), String> {
    synthetic(2560, 1664);
    synthetic(5120, 2880);
    let args: Vec<String> = std::env::args().skip(1).collect();
    for (i, [w, h, file]) in args.as_chunks::<3>().0.iter().enumerate() {
        let side = |s: &str| s.parse::<u32>().map_err(|e| e.to_string());
        let data = std::fs::read(file).map_err(|e| e.to_string())?;
        real(&format!("real{i}"), side(w)?, side(h)?, &data)?;
    }
    Ok(())
}
