//! Runs Pixpaste directly on the machine's native desktop backend (`cargo run`).
//!
//! Supports `--settings` to open the Preferences window immediately (useful for
//! first-run onboarding or visual inspection) and `--bench-capture` to run a
//! real end-to-end benchmark of capture, visual edge index and PNG encoding.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> std::process::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let args: Vec<String> = std::env::args().collect();

    #[cfg(target_os = "macos")]
    if args.iter().any(|a| a == "--bench-capture") {
        return run_macos_live_benchmark();
    }

    #[cfg(target_os = "macos")]
    if args.iter().any(|a| a == "--bench-reclaim") {
        return run_macos_reclaim_benchmark();
    }

    let open_settings_preview = args.iter().any(|a| a == "--settings-preview");

    let root = if open_settings_preview {
        platform::Root::of::<nsh_app_pixpaste::SettingsPreview>()
    } else {
        platform::Root::of::<nsh_app_pixpaste::App>()
    }
    .capabilities(nsh_app_pixpaste::capabilities());

    let mut options = platform::AppOptions {
        title: "Pixpaste".to_owned(),
        app_id: "io.pixpaste.app".to_owned(),
        size: (620, 580),
        ..Default::default()
    };

    #[cfg(target_os = "macos")]
    if let Some(pos) = args.iter().position(|a| a == "--appearance")
        && let Some(mode) = args.get(pos + 1).map(String::as_str)
    {
        options.appearance = match mode {
            "light" => platform::Appearance::Light,
            "dark" => platform::Appearance::Dark,
            _ => platform::Appearance::System,
        };
    }

    #[cfg(target_os = "macos")]
    if !open_settings_preview {
        options.activation_policy = platform::ActivationPolicy::Accessory;
        options.keep_alive_on_close = true;
    }

    platform::run_app(platform::AppSource::Rust(root), options)
}

#[cfg(target_os = "macos")]
fn run_macos_live_benchmark() -> std::process::ExitCode {
    use nsh_app_pixpaste::platform;
    use nsh_app_pixpaste::session::CaptureSession;
    use pixpaste_core::config::ImageFormat;
    use pixpaste_core::detect::{DetectionConfig, DisplayDetector};
    use pixpaste_core::geometry::{Point2f, Rect2f};
    use std::sync::Arc;
    use std::time::Instant;

    let perms = platform::check_permissions();
    println!("=== Pixpaste Live macOS Native Benchmark ===");
    println!(
        "Permissions: screen_recording={}, accessibility={}",
        perms.screen_recording, perms.accessibility
    );
    if !perms.screen_recording {
        eprintln!("Screen Recording permission is required for live capture benchmark.");
        return std::process::ExitCode::FAILURE;
    }

    // Warm + 5 measured runs of full end-to-end ScreenCaptureKit + window enumeration + visual index + crop + PNG encode.
    let mut capture_times = Vec::new();
    let mut win_times = Vec::new();
    let mut sat_times = Vec::new();
    let mut query_times_us = Vec::new();
    let mut crop_png_times = Vec::new();
    let mut last_dims = (0u32, 0u32);
    let mut last_png_kb = 0.0f64;

    for run in 0..6 {
        let started = Instant::now();
        let session = match CaptureSession::capture(false) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Capture failed: {e}");
                return std::process::ExitCode::FAILURE;
            }
        };
        let capture_ms = started.elapsed().as_secs_f64() * 1000.0;
        let display_bounds: Vec<Rect2f> = session.displays.iter().map(|d| d.info.bounds).collect();
        let started = Instant::now();
        let windows = platform::list_windows(&display_bounds).unwrap_or_default();
        let windows_ms = started.elapsed().as_secs_f64() * 1000.0;

        let disp = &session.displays[0];
        last_dims = (disp.info.pixel_width, disp.info.pixel_height);

        let t_sat = Instant::now();
        let idx = Arc::clone(disp.build_visual_index());
        let sat_ms = t_sat.elapsed().as_secs_f64() * 1000.0;

        let detector = DisplayDetector::new(disp.info.clone(), &windows, Some(idx));
        let buf = Some(disp.image.as_buffer());
        let center = Point2f::new(disp.info.bounds.width * 0.5, disp.info.bounds.height * 0.5);
        let t_q = Instant::now();
        let cands = detector.query(center, &[], buf.as_ref(), DetectionConfig::default());
        let q_us = t_q.elapsed().as_secs_f64() * 1_000_000.0;

        if run == 0 {
            let mut visual_hits = 0usize;
            let mut win_hits = 0usize;
            for gy in 1..=5 {
                for gx in 1..=5 {
                    let pt = Point2f::new(
                        disp.info.bounds.width * (gx as f64 / 6.0),
                        disp.info.bounds.height * (gy as f64 / 6.0),
                    );
                    let cs = detector.query(pt, &[], buf.as_ref(), DetectionConfig::default());
                    if cs
                        .iter()
                        .any(|c| c.source == pixpaste_core::CandidateSource::VisualRegion)
                    {
                        visual_hits += 1;
                    }
                    if cs
                        .iter()
                        .any(|c| c.source == pixpaste_core::CandidateSource::Window)
                    {
                        win_hits += 1;
                    }
                }
            }
            println!(
                "Real-desktop 5x5 probe grid: window_hits={win_hits}/25, visual_region_hits={visual_hits}/25"
            );
        }

        // Crop a 640x400 logical (1280x800 physical @2x) region and encode lossless PNG.
        let crop_rect = Rect2f::new(
            (disp.info.bounds.width * 0.25).max(0.0),
            (disp.info.bounds.height * 0.25).max(0.0),
            640.0_f64.min(disp.info.bounds.width),
            400.0_f64.min(disp.info.bounds.height),
        );
        let t_png = Instant::now();
        let cropped = disp.crop(crop_rect, None, &[]).unwrap();
        let png_bytes = cropped
            .encode(ImageFormat::Png, disp.info.scale_factor, 100)
            .unwrap();
        let png_ms = t_png.elapsed().as_secs_f64() * 1000.0;
        last_png_kb = png_bytes.len() as f64 / 1024.0;

        if run == 0 {
            println!(
                "Cold run: capture={:.2}ms, windows={} ({:.2}ms), visual_index={:.2}ms, query={:.1}µs ({} cands), crop+PNG={:.2}ms",
                capture_ms,
                windows.len(),
                windows_ms,
                sat_ms,
                q_us,
                cands.len(),
                png_ms
            );
        } else {
            capture_times.push(capture_ms);
            win_times.push(windows_ms);
            sat_times.push(sat_ms);
            query_times_us.push(q_us);
            crop_png_times.push(png_ms);
        }
    }

    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!(
        "Display: {}x{} px | Warm avg (5 runs):\n  \
         ScreenCaptureKit capture : {:.2} ms\n  \
         Window enumeration       : {:.2} ms\n  \
         VisualEdgeIndex build    : {:.2} ms\n  \
         3-Tier Smart Query       : {:.1} µs\n  \
         Crop + Lossless PNG      : {:.2} ms ({:.1} KiB)",
        last_dims.0,
        last_dims.1,
        avg(&capture_times),
        avg(&win_times),
        avg(&sat_times),
        avg(&query_times_us),
        avg(&crop_png_times),
        last_png_kb,
    );

    std::process::ExitCode::SUCCESS
}

#[cfg(target_os = "macos")]
fn run_macos_reclaim_benchmark() -> std::process::ExitCode {
    use nsh_app_pixpaste::session::CaptureSession;
    let pid = std::process::id();
    let sample_footprint = |label: &str| {
        let out = std::process::Command::new("footprint")
            .arg(pid.to_string())
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let line = out
            .lines()
            .find(|l| l.contains("Footprint:"))
            .unwrap_or("Footprint: (unavailable)");
        println!("[{label}] {line}");
    };

    sample_footprint("1. Baseline (before capture)");
    for i in 0..15 {
        let session = match CaptureSession::capture(false) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Capture {i} failed: {e}");
                return std::process::ExitCode::FAILURE;
            }
        };
        session.displays[0].build_visual_index();
        if i == 0 {
            sample_footprint("2. Active (frozen 2940x1912 pixels + edge index)");
        }
        drop(session);
        // Flat from one sample to the next: nothing of a closed capture is kept.
        if i % 5 == 4 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            sample_footprint(&format!("3. After {} captures, all closed", i + 1));
        }
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!(
    "Run this binary on macOS, Windows or Linux; use the TSX entry with nsh run for iOS and Android."
);
