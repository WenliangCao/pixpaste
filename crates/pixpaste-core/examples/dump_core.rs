//! Prints what the core answers to made-up input, to compare with the Blood version, whose
//! `blood/bench/dump.blood` prints the same:
//!
//! `cargo run --release -p pixpaste-core --example dump_core`

use std::fmt::Write;
use std::sync::Arc;

use pixpaste_core::color::sample_magnifier_grid;
use pixpaste_core::detect::{
    CandidateSource, DetectionConfig, DisplayDetector, PixelBufferRef, PixelFormat,
    VisualEdgeIndex, WindowCandidate,
};
use pixpaste_core::geometry::{
    DisplayInfo, PixelRect, Point2f, Rect2f, Size2f, place_magnifier, place_size_badge,
    place_toolbar,
};
use pixpaste_core::image::RgbaImage;
use pixpaste_core::mosaic::mosaic;
use pixpaste_core::pin::{PinView, ScrollStep};
use pixpaste_core::selection::{CursorHint, SelectionAction, SelectionMode, SelectionState};

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u32) -> u32 {
        (((self.next() >> 32) * u64::from(n)) >> 32) as u32
    }

    fn between(&mut self, low: i32, high: i32) -> f64 {
        f64::from(low) + f64::from(self.below(((high - low) * 100) as u32)) / 100.0
    }

    fn rect(&mut self, w: i32, h: i32) -> Rect2f {
        let x = self.between(-100, w);
        let y = self.between(-100, h);
        let width = self.between(1, w);
        Rect2f::new(x, y, width, self.between(1, h))
    }
}

struct Frame {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Frame {
    fn fill(&mut self, [x0, y0, x1, y1]: [u32; 4], [r, g, b]: [u8; 3]) {
        for y in y0..y1.min(self.height) {
            for x in x0..x1.min(self.width) {
                let at = (y * self.width + x) as usize * 4;
                self.data[at..at + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    }

    fn scramble(d: &mut Dice, width: u32, height: u32) -> Self {
        let data = vec![0; (width * height * 4) as usize];
        let mut frame = Self {
            width,
            height,
            data,
        };
        let back = [(); 3].map(|()| d.below(256) as u8);
        frame.fill([0, 0, width, height], back);
        for _ in 0..30 {
            let x = d.below(width);
            let y = d.below(height);
            let right = x + 8 + d.below(width / 2);
            let bottom = y + 8 + d.below(height / 2);
            let shade = d.below(236);
            let color = [(); 3].map(|()| (shade + d.below(20)) as u8);
            frame.fill([x, y, right, bottom], color);
        }
        frame
    }

    fn pixels(&self) -> PixelBufferRef<'_> {
        PixelBufferRef {
            data: &self.data,
            width: self.width,
            height: self.height,
            bytes_per_row: self.width as usize * 4,
            format: PixelFormat::Bgra8,
        }
    }
}

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The bits, with one zero for both.
fn real(v: f64) -> u64 {
    (v + 0.0).to_bits()
}

fn rect(r: Rect2f) -> String {
    format!(
        "{} {} {} {}",
        real(r.x),
        real(r.y),
        real(r.width),
        real(r.height)
    )
}

fn detection(o: &mut String, seed: u64) {
    let d = &mut Dice(seed);
    let w = 640 + d.below(300);
    let h = 480 + d.below(200);
    let scale = if d.below(3) == 0 { 1.0 } else { 2.0 };
    let frame = Frame::scramble(d, w, h);
    let (pw, ph) = (f64::from(w) / scale, f64::from(h) / scale);
    let display = DisplayInfo {
        id: 1,
        name: String::new(),
        bounds: Rect2f::new(-20.0, 30.0, pw, ph),
        scale_factor: scale,
        pixel_width: w,
        pixel_height: h,
        is_primary: true,
    };
    let windows: Vec<_> = (0..3)
        .map(|id| WindowCandidate {
            id,
            owner_pid: 1,
            owner_name: String::new(),
            title: String::new(),
            bounds: d.rect(pw as i32, ph as i32),
            layer: 0,
            alpha: 1.0,
        })
        .collect();
    let index = VisualEdgeIndex::build(&frame.pixels(), scale);
    let _ = writeln!(
        o,
        "frame {} {} {}",
        index.grid_w,
        index.grid_h,
        index.memory_bytes()
    );
    let detector = DisplayDetector::new(display, &windows, Some(Arc::new(index)));
    for _ in 0..24 {
        let elements = [(); 2].map(|()| (d.rect(pw as i32, ph as i32), None));
        let at = Point2f::new(d.between(0, pw as i32), d.between(0, ph as i32));
        let all = DetectionConfig::default();
        for c in detector.query(at, &elements, Some(&frame.pixels()), all) {
            let source = match c.source {
                CandidateSource::AccessibilityElement => 0,
                CandidateSource::VisualRegion => 1,
                CandidateSource::Window => 2,
                CandidateSource::Display => 3,
            };
            let confidence = c.confidence.to_bits();
            let _ = writeln!(o, "candidate {source} {} {confidence}", rect(c.rect));
        }
        let (x, y) = (d.below(w), d.below(h));
        let loupe = sample_magnifier_grid(&frame.pixels(), x, y, 13, 9);
        let c = loupe.center_color;
        let mut seen = vec![c.r, c.g, c.b];
        for c in loupe.pixels {
            match c {
                Some(c) => seen.extend([c.r, c.g, c.b]),
                None => seen.push(1),
            }
        }
        let _ = writeln!(o, "loupe {}", checksum(&seen));
    }
}

fn selecting(o: &mut String, seed: u64) {
    let d = &mut Dice(seed);
    let bounds = Rect2f::new(0.0, 0.0, 400.0, 300.0);
    let scale = if d.below(2) == 0 { 1.0 } else { 2.0 };
    let mut s = SelectionState::new(bounds, scale, Point2f::new(5.0, 5.0));
    for _ in 0..300 {
        let x = d.between(-10, 410);
        let mut p = Point2f::new(x, d.between(-10, 310));
        if let Some(r) = s.selection
            && d.below(3) == 0
        {
            let x = r.x + d.between(-8, 9);
            p = Point2f::new(x, r.bottom() + d.between(-8, 9));
        }
        let action = match d.below(9) {
            0 => {
                let rect = (d.below(4) != 0).then(|| d.rect(400, 300));
                s.set_smart_candidate(rect);
                SelectionAction::None
            }
            1 | 2 => s.on_mouse_down(p, 1 + d.below(2)),
            3..=5 => s.on_mouse_move(p, d.below(3) == 0),
            6 | 7 => s.on_mouse_up(p),
            _ => match d.below(6) {
                0 => s.on_cancel(),
                1 => s.select_all(),
                _ => {
                    let dx = d.below(3) as i32 - 1;
                    let dy = d.below(3) as i32 - 1;
                    let resize = d.below(2) == 0;
                    s.nudge(dx, dy, resize, if d.below(2) == 0 { 0.5 } else { 10.0 })
                }
            },
        };
        let action = match action {
            SelectionAction::None => 0,
            SelectionAction::Redraw => 1,
            SelectionAction::QuickCopy => 2,
            SelectionAction::ExitCapture => 3,
        };
        let mode = match s.mode {
            SelectionMode::Hovering => 0,
            SelectionMode::DraggingNew { .. } => 1,
            SelectionMode::Selected => 2,
            SelectionMode::Moving { .. } => 3,
            SelectionMode::Resizing { .. } => 4,
        };
        let cursor = match s.cursor_hint() {
            CursorHint::Crosshair => 0,
            CursorHint::Move => 1,
            CursorHint::ResizeNwSe => 2,
            CursorHint::ResizeNeSw => 3,
            CursorHint::ResizeNs => 4,
            CursorHint::ResizeEw => 5,
        };
        let _ = writeln!(
            o,
            "select {action} {mode} {cursor} {} {} {} {}",
            u8::from(s.show_toolbar()),
            s.active_rect().map_or("-".to_owned(), rect),
            real(s.cursor.x),
            real(s.cursor.y)
        );
    }
}

fn placing(o: &mut String, seed: u64) {
    let d = &mut Dice(seed);
    let bounds = Rect2f::new(0.0, 0.0, 400.0, 300.0);
    for _ in 0..200 {
        let r = d.rect(400, 300).clamp_inside(bounds);
        let width = d.between(10, 300);
        let size = Size2f::new(width, d.between(10, 60));
        let x = d.between(0, 400);
        let at = Point2f::new(x, d.between(0, 300));
        let _ = write!(o, "place");
        for p in [
            place_toolbar(r, size, bounds),
            place_size_badge(r, size, bounds),
            place_magnifier(at, size, bounds),
        ] {
            let _ = write!(o, " {} {}", real(p.x), real(p.y));
        }
        o.push('\n');
    }
    let width = d.between(1, 400);
    let mut v = PinView::new(Size2f::new(width, d.between(1, 300)));
    for _ in 0..200 {
        let by = d.between(-60, 60);
        match d.below(5) {
            0 => v.scroll_zoom(ScrollStep::Points(by)),
            1 => v.scroll_zoom(ScrollStep::Lines(by)),
            2 => v.scroll_opacity(ScrollStep::Points(by)),
            3 => v.scroll_opacity(ScrollStep::Lines(by)),
            _ => v.zoom_by(by),
        }
        let frame = v.frame_around(Point2f::new(200.0, 100.0));
        let _ = writeln!(o, "pin {} {}", real(v.opacity()), rect(frame));
    }
}

fn picture(o: &mut String, name: &str, p: &RgbaImage) {
    let _ = writeln!(
        o,
        "{name} {} {} {} {}",
        p.width(),
        p.height(),
        u8::from(!p.has_alpha()),
        checksum(&p.to_rgba_bytes())
    );
}

fn pictures(o: &mut String, seed: u64) -> Result<(), String> {
    let d = &mut Dice(seed);
    let w = 300 + d.below(400);
    let h = 300 + d.below(400);
    let frame = Frame::scramble(d, w, h);
    let mut rgba = frame.data;
    for p in rgba.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let shot = RgbaImage::new(w, h, rgba)?;
    picture(o, "bgra", &shot);
    let x = d.below(w / 2);
    let y = d.below(h / 2);
    let width = 1 + d.below(w / 2);
    let area = PixelRect::new(x, y, width, 1 + d.below(h / 2));
    picture(o, "crop", &shot.crop(area)?);
    let covered = mosaic(&shot, area, 1 + d.below(20), seed)?;
    picture(o, "mosaic", &covered);
    let mut alone = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..w * h {
        let a = if d.below(8) == 0 { d.below(256) } else { 255 };
        for _ in 0..3 {
            alone.push(d.below(a + 1) as u8);
        }
        alone.push(a as u8);
    }
    let window = RgbaImage::from_premultiplied(w, h, alone)?;
    picture(o, "premultiplied", &window);
    let cut = shot.cut_out(&window, 3)?;
    picture(o, "cut", &cut);
    let laid = cut.overlaid(&covered, i64::from(x) - 20, i64::from(y) + 30);
    picture(o, "laid", &laid);
    Ok(())
}

fn main() -> Result<(), String> {
    let mut o = String::new();
    (0..150).for_each(|seed| detection(&mut o, seed));
    (0..150).for_each(|seed| selecting(&mut o, seed));
    (0..20).for_each(|seed| placing(&mut o, seed));
    (0..12).try_for_each(|seed| pictures(&mut o, seed))?;
    print!("{o}");
    Ok(())
}
