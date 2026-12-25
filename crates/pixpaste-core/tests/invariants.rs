//! Counterexample regressions & property tests for `pixpaste-core` invariants.

use std::sync::Arc;

use pixpaste_core::color::{RgbColor, sample_pixel};
use pixpaste_core::config::{AppConfig, ImageFormat};
use pixpaste_core::detect::{
    CandidateSource, DetectionConfig, DisplayDetector, PixelBufferRef, PixelFormat,
    VisualEdgeIndex, WindowCandidate, window_framed_by,
};
use pixpaste_core::geometry::{
    DisplayInfo, PixelRect, Point2f, Rect2f, Size2f, display_under, place_magnifier,
    place_size_badge, place_toolbar,
};
use pixpaste_core::image::RgbaImage;
use pixpaste_core::mosaic::mosaic;
use pixpaste_core::overlay::OverlayState;
use pixpaste_core::pin::{MIN_SIDE, PinView, ScrollStep};
use pixpaste_core::selection::{SelectionMode, SelectionState};
use proptest::prelude::*;

fn display(w: f64, h: f64, pw: u32, ph: u32, scale: f64) -> DisplayInfo {
    DisplayInfo {
        id: 1,
        name: "Test".into(),
        bounds: Rect2f::new(0.0, 0.0, w, h),
        scale_factor: scale,
        pixel_width: pw,
        pixel_height: ph,
        is_primary: true,
    }
}

#[test]
fn counterexample_offscreen_rect_does_not_invent_a_pixel_crop() {
    let d = display(1280.0, 832.0, 2560, 1664, 2.0);
    let left_off = d.local_rect_to_pixels(Rect2f::new(-50.0, 10.0, 20.0, 20.0));
    assert!(left_off.is_empty(), "expected empty, got {left_off:?}");
    let right_off = d.local_rect_to_pixels(Rect2f::new(1300.0, 10.0, 20.0, 20.0));
    assert!(right_off.is_empty(), "expected empty, got {right_off:?}");
    let sliver = d.local_rect_to_pixels(Rect2f::new(1279.9, 10.0, 0.1, 10.0));
    assert!(
        !sliver.is_empty(),
        "sliver inside display should not be empty: {sliver:?}"
    );
    assert!(sliver.x + sliver.width <= d.pixel_width);
}

#[test]
fn counterexample_nudge_resize_at_edge_does_not_shift_origin() {
    let bounds = Rect2f::new(0.0, 0.0, 1280.0, 832.0);
    let mut st = SelectionState::new(bounds, 2.0, Point2f::new(1200.0, 100.0));
    st.selection = Some(Rect2f::new(1200.0, 100.0, 80.0, 100.0));
    st.mode = SelectionMode::Selected;

    st.nudge(10, 0, true, 1.0);
    let sel = st.selection.unwrap();
    assert_eq!(sel.x, 1200.0, "nudge(resize) shifted x to {}", sel.x);
    assert!(sel.right() <= bounds.right());
}

#[test]
fn counterexample_shift_square_lock_stays_square_near_display_edge() {
    let bounds = Rect2f::new(0.0, 0.0, 1280.0, 832.0);
    let mut st = SelectionState::new(bounds, 2.0, Point2f::new(1200.0, 100.0));
    st.on_mouse_down(Point2f::new(1200.0, 100.0), 1);
    st.on_mouse_move(Point2f::new(1250.0, 400.0), true);
    let sel = st.selection.unwrap();
    assert!(
        (sel.width - sel.height).abs() <= 1.0,
        "Shift-drag near edge broke square lock: {sel:?}"
    );
    assert!(sel.right() <= bounds.right() && sel.bottom() <= bounds.bottom());
}

#[test]
fn counterexample_snapped_selection_never_escapes_fractional_display_bounds() {
    let bounds = Rect2f::new(0.0, 0.0, 100.3, 100.3);
    let mut st = SelectionState::new(bounds, 2.0, Point2f::new(50.0, 50.0));
    st.on_mouse_down(Point2f::new(50.0, 50.0), 1);
    st.on_mouse_move(Point2f::new(100.3, 100.3), false);
    let sel = st.selection.unwrap();
    assert!(
        sel.left() >= bounds.left()
            && sel.top() >= bounds.top()
            && sel.right() <= bounds.right()
            && sel.bottom() <= bounds.bottom(),
        "selection escaped bounds: {sel:?} vs {bounds:?}"
    );
}

#[test]
fn counterexample_mosaic_draft_never_escapes_selection() {
    let d = display(200.0, 100.0, 200, 100, 1.0);
    let mut overlay = OverlayState::new(d, &[], Point2f::new(20.0, 20.0));
    let sel = Rect2f::new(10.0, 10.0, 50.3, 50.3);
    overlay.selection.selection = Some(sel);
    overlay.selection.mode = SelectionMode::Selected;
    overlay.toggle_mosaic_tool();
    assert!(overlay.begin_mosaic(Point2f::new(59.9, 59.9)));
    overlay.drag_mosaic(Point2f::new(60.3, 60.3));
    if let Some(draft) = overlay.mosaic_draft() {
        assert!(
            draft.left() >= sel.left()
                && draft.top() >= sel.top()
                && draft.right() <= sel.right()
                && draft.bottom() <= sel.bottom(),
            "mosaic draft escaped selection: {draft:?} vs {sel:?}"
        );
    }
}

#[test]
fn counterexample_pin_view_rejects_nan_and_infinity() {
    let mut pin = PinView::new(Size2f::new(200.0, 100.0));
    pin.zoom_by(f64::NAN);
    assert!(pin.zoom().is_finite(), "zoom poisoned by NaN");
    pin.zoom_by(f64::INFINITY);
    assert!(pin.zoom().is_finite() && pin.zoom() <= 5.0);
    pin.set_opacity(f64::NAN);
    assert!(pin.opacity().is_finite(), "opacity poisoned by NaN");
    pin.scroll_zoom(ScrollStep::Points(f64::NAN));
    assert!(pin.zoom().is_finite());
    pin.scroll_opacity(ScrollStep::Points(f64::NAN));
    assert!(pin.opacity().is_finite());
    let bad = PinView::new(Size2f::new(f64::NAN, -5.0));
    let frame = bad.frame_around(Point2f::new(100.0, 100.0));
    assert!(frame.width.is_finite() && !frame.is_empty());
}

#[test]
fn counterexample_crop_mosaic_and_cutout_handle_u32_overflow_without_panicking() {
    let img = RgbaImage::new(8, 8, vec![255; 8 * 8 * 4]).unwrap();
    assert!(img.crop(PixelRect::new(u32::MAX, 0, 1, 1)).is_err());
    assert!(img.crop(PixelRect::new(0, u32::MAX, 1, 1)).is_err());
    assert!(mosaic(&img, PixelRect::new(u32::MAX, 0, 1, 1), 4, 1).is_err());
    assert!(mosaic(&img, PixelRect::new(0, u32::MAX, 1, 1), 4, 1).is_err());
    let cut = img.cut_out(&img, u32::MAX).unwrap();
    assert_eq!((cut.width(), cut.height()), (8, 8));
    assert!(RgbaImage::new(u32::MAX, u32::MAX, Vec::new()).is_err());
}

#[test]
fn counterexample_draw_overlay_and_sampling_handle_overflow_without_panicking() {
    assert!(RgbaImage::draw(u32::MAX, u32::MAX, |_, _| Ok(())).is_err());

    let base = RgbaImage::new(4, 4, [1, 2, 3, 255].repeat(16)).unwrap();
    let patch = RgbaImage::new(2, 2, [4, 5, 6, 255].repeat(4)).unwrap();
    for (x, y) in [
        (i64::MIN, i64::MIN),
        (i64::MAX, i64::MAX),
        (i64::MAX, i64::MIN),
        (i64::MIN, i64::MAX),
    ] {
        assert_eq!(base.overlaid(&patch, x, y), base);
    }

    let data = [0_u8; 4];
    let buffer = PixelBufferRef {
        data: &data,
        width: 2,
        height: 2,
        bytes_per_row: usize::MAX,
        format: PixelFormat::Rgba8,
    };
    assert_eq!(sample_pixel(&buffer, 0, 1), None);
}

#[derive(Debug, Clone)]
enum SelOp {
    Down(f64, f64, u32),
    Move(f64, f64, bool),
    Up(f64, f64, bool),
    Nudge(i32, i32, bool, f64),
    SelectAll,
    Cancel,
}

fn sel_op_strategy() -> impl Strategy<Value = SelOp> {
    prop_oneof![
        (-100.0..1500.0, -100.0..1000.0, 1u32..=2).prop_map(|(x, y, c)| SelOp::Down(x, y, c)),
        (-100.0..1500.0, -100.0..1000.0, any::<bool>()).prop_map(|(x, y, s)| SelOp::Move(x, y, s)),
        (-100.0..1500.0, -100.0..1000.0, any::<bool>()).prop_map(|(x, y, s)| SelOp::Up(x, y, s)),
        (
            -20..=20,
            -20..=20,
            any::<bool>(),
            prop_oneof![Just(0.5), Just(1.0), Just(10.0)]
        )
            .prop_map(|(dx, dy, r, step)| SelOp::Nudge(dx, dy, r, step)),
        Just(SelOp::SelectAll),
        Just(SelOp::Cancel),
    ]
}

proptest! {
    /// `local_rect_to_pixels` never escapes backing pixels, never overflows, and is empty iff
    /// the rectangle does not intersect the display.
    #[test]
    fn prop_local_rect_to_pixels_bounds(
        origin_x in -3000.0..3000.0f64,
        origin_y in -2000.0..2000.0f64,
        bw in 100.0..2560.0f64,
        bh in 100.0..1600.0f64,
        pw in 100u32..=5120,
        ph in 100u32..=2880,
        rx in -500.0..3000.0f64,
        ry in -500.0..2000.0f64,
        rw in -50.0..3000.0f64,
        rh in -50.0..2000.0f64,
    ) {
        let d = DisplayInfo {
            id: 1,
            name: "D".into(),
            bounds: Rect2f::new(origin_x, origin_y, bw, bh),
            scale_factor: (f64::from(pw) / bw).max(1.0),
            pixel_width: pw,
            pixel_height: ph,
            is_primary: false,
        };
        let local = Rect2f::new(rx, ry, rw, rh);
        let px = d.local_rect_to_pixels(local);
        prop_assert!(px.x.checked_add(px.width).is_some_and(|r| r <= pw));
        prop_assert!(px.y.checked_add(px.height).is_some_and(|b| b <= ph));
        let intersects = local.intersect(d.local_bounds()).is_some();
        prop_assert_eq!(!px.is_empty(), intersects);
        prop_assert_eq!(
            d.local_rect_to_pixels(d.local_bounds()),
            PixelRect::new(0, 0, pw, ph)
        );
        let (center_x, center_y) = d.local_point_to_pixel(Point2f::new(bw * 0.5, bh * 0.5));
        prop_assert!(center_x < pw && center_y < ph);
    }

    /// Global <-> local point transforms are exact inverses (within float rounding) even for
    /// negative multi-display origins.
    #[test]
    fn prop_global_local_point_roundtrip(
        ox in -4000.0..4000.0f64,
        oy in -4000.0..4000.0f64,
        px in -4000.0..4000.0f64,
        py in -4000.0..4000.0f64,
    ) {
        let d = DisplayInfo {
            id: 2,
            name: "Ext".into(),
            bounds: Rect2f::new(ox, oy, 1920.0, 1080.0),
            scale_factor: 2.0,
            pixel_width: 3840,
            pixel_height: 2160,
            is_primary: false,
        };
        let g = Point2f::new(px, py);
        let round = d.local_to_global_point(d.global_to_local_point(g));
        prop_assert!((round.x - g.x).abs() < 1e-9);
        prop_assert!((round.y - g.y).abs() < 1e-9);
    }

    /// HUD placement helpers always place elements fully inside display bounds when they fit.
    #[test]
    fn prop_hud_stays_inside_display(
        bw in 400.0..2560.0f64,
        bh in 300.0..1600.0f64,
        sx in 0.0..2560.0f64,
        sy in 0.0..1600.0f64,
        sw in 10.0..2560.0f64,
        sh in 10.0..1600.0f64,
        cx in 0.0..2560.0f64,
        cy in 0.0..1600.0f64,
    ) {
        let bounds = Rect2f::new(0.0, 0.0, bw, bh);
        let sel = Rect2f::new(sx, sy, sw, sh).clamp_inside(bounds);
        let tb = Size2f::new(300.0, 40.0);
        let tb_pos = place_toolbar(sel, tb, bounds);
        prop_assert!(tb_pos.x >= bounds.left() && tb_pos.x + tb.width <= bounds.right() + 1e-9);
        prop_assert!(tb_pos.y >= bounds.top() && tb_pos.y + tb.height <= bounds.bottom() + 1e-9);

        let badge = Size2f::new(120.0, 24.0);
        let b_pos = place_size_badge(sel, badge, bounds);
        prop_assert!(b_pos.x >= bounds.left() && b_pos.x + badge.width <= bounds.right() + 1e-9);
        prop_assert!(b_pos.y >= bounds.top() && b_pos.y + badge.height <= bounds.bottom() + 1e-9);

        let loupe = Size2f::new(143.0, 145.0);
        let cursor = Point2f::new(cx.clamp(0.0, bw), cy.clamp(0.0, bh));
        let l_pos = place_magnifier(cursor, loupe, bounds);
        prop_assert!(l_pos.x >= bounds.left() && l_pos.x + loupe.width <= bounds.right() + 1e-9);
        prop_assert!(l_pos.y >= bounds.top() && l_pos.y + loupe.height <= bounds.bottom() + 1e-9);
    }

    /// Any sequence of pointer and keyboard events preserves all `SelectionState` invariants.
    #[test]
    fn prop_selection_state_machine_invariants(
        bw in 100.0..1600.0f64,
        bh in 100.0..1000.0f64,
        scale in prop_oneof![Just(1.0), Just(1.5), Just(2.0), Just(3.0)],
        ops in prop::collection::vec(sel_op_strategy(), 1..40),
    ) {
        let bounds = Rect2f::new(0.0, 0.0, bw, bh);
        let mut st = SelectionState::new(bounds, scale, Point2f::new(bw * 0.5, bh * 0.5));
        for op in ops {
            match op {
                SelOp::Down(x, y, clicks) => { st.on_mouse_down(Point2f::new(x, y), clicks); }
                SelOp::Move(x, y, shift) => { st.on_mouse_move(Point2f::new(x, y), shift); }
                SelOp::Up(x, y, shift) => { st.on_mouse_up(Point2f::new(x, y), shift); }
                SelOp::Nudge(dx, dy, resize, step) => {
                    let prev = st.selection;
                    st.nudge(dx, dy, resize, step);
                    if resize && let (Some(before), Some(after)) = (prev, st.selection) {
                        // Resizing right/bottom must not push left/top backward.
                        prop_assert!(after.x >= before.x - (1.0 / scale) - 1e-9);
                        prop_assert!(after.y >= before.y - (1.0 / scale) - 1e-9);
                    }
                }
                SelOp::SelectAll => { st.select_all(); }
                SelOp::Cancel => { st.on_cancel(); }
            }
            prop_assert!(st.cursor.x >= bounds.left() && st.cursor.x <= bounds.right());
            prop_assert!(st.cursor.y >= bounds.top() && st.cursor.y <= bounds.bottom());
            if let Some(sel) = st.selection {
                prop_assert!(!sel.is_empty(), "nothing is selected: {sel:?}");
                prop_assert!(sel.left() >= bounds.left() - 1e-9);
                prop_assert!(sel.top() >= bounds.top() - 1e-9);
                prop_assert!(sel.right() <= bounds.right() + 1e-9);
                prop_assert!(sel.bottom() <= bounds.bottom() + 1e-9);
            }
        }
    }

    /// `PinView` keeps zoom/opacity clamped & finite and preserves center across arbitrary ops.
    #[test]
    fn prop_pin_view_invariants(
        bw in -100.0..2000.0f64,
        bh in -100.0..2000.0f64,
        cx in -2000.0..2000.0f64,
        cy in -2000.0..2000.0f64,
        factors in prop::collection::vec(-10.0..10.0f64, 1..20),
        opacities in prop::collection::vec(-2.0..3.0f64, 1..10),
    ) {
        let mut pin = PinView::new(Size2f::new(bw, bh));
        for f in factors {
            pin.zoom_by(f);
            prop_assert!((0.25..=5.0).contains(&pin.zoom()));
        }
        for o in opacities {
            pin.set_opacity(o);
            prop_assert!((0.2..=1.0).contains(&pin.opacity()));
        }
        let center = Point2f::new(cx, cy);
        let frame = pin.frame_around(center);
        if bw > 0.0 && bh > 0.0 {
            // The proportions stay, and no side gets small that was not.
            prop_assert!((frame.width * bh - frame.height * bw).abs() < 1e-6 * bw * bh);
            prop_assert!(frame.width >= MIN_SIDE.min(bw) - 1e-9);
            prop_assert!(frame.height >= MIN_SIDE.min(bh) - 1e-9);
        }
        prop_assert!(!frame.is_empty());
        prop_assert!((frame.center().x - center.x).abs() < 1e-9);
        prop_assert!((frame.center().y - center.y).abs() < 1e-9);
    }

    /// `RgbColor::to_hsl` and `luma` stay within mathematical ranges for every RGB triple.
    #[test]
    fn prop_rgb_hsl_and_luma_bounds(r in any::<u8>(), g in any::<u8>(), b in any::<u8>()) {
        let c = RgbColor::new(r, g, b);
        let (h, s, l) = c.to_hsl();
        prop_assert!(h < 360);
        prop_assert!(s <= 100);
        prop_assert!(l <= 100);
        prop_assert!((0.0..=1.0).contains(&c.luma()));
    }

    /// `ImageFormat::from_path` always round-trips `AppConfig::default_filename`.
    #[test]
    fn prop_default_filename_roundtrips_format(idx in 0usize..3) {
        let format = ImageFormat::ALL[idx];
        let cfg = AppConfig { image_format: format, ..AppConfig::default() };
        let name = cfg.default_filename("2026-12-22_12-00-00");
        prop_assert_eq!(ImageFormat::from_path(std::path::Path::new(&name)), Some(format));
    }

    /// `RgbaImage::crop` and `mosaic` never panic on arbitrary rectangles and preserve exact pixel geometry.
    #[test]
    fn prop_crop_and_mosaic_bounds(
        w in 4u32..=64,
        h in 4u32..=64,
        rx in 0u32..=80,
        ry in 0u32..=80,
        rw in 0u32..=80,
        rh in 0u32..=80,
        block in 0u32..=24,
        seed in any::<u64>(),
    ) {
        let img = RgbaImage::new(w, h, [120, 140, 160, 255].repeat((w * h) as usize)).unwrap();
        let rect = PixelRect::new(rx, ry, rw, rh);
        let valid = rw > 0 && rh > 0 && rx.checked_add(rw).is_some_and(|r| r <= w)
            && ry.checked_add(rh).is_some_and(|b| b <= h);
        let cropped = img.crop(rect);
        prop_assert_eq!(cropped.is_ok(), valid);
        if let Ok(c) = cropped {
            prop_assert_eq!((c.width(), c.height()), (rw, rh));
        }
        let m = mosaic(&img, rect, block, seed);
        prop_assert_eq!(m.is_ok(), valid);
        if let Ok(m) = m {
            prop_assert_eq!((m.width(), m.height()), (rw, rh));
            // Flat input color stays flat under random patch averaging.
            prop_assert!(!m.has_alpha());
            prop_assert!(m.to_rgba_bytes().as_chunks::<4>().0.iter().all(|p| *p == [120, 140, 160, 255]));
        }
    }

    /// With windows, elements and visual regions at once, candidates are sorted by area, no
    /// two are nearly the same, and the window under the pointer is one of them.
    #[test]
    fn prop_merged_candidates_are_sorted_and_distinct(
        inner in (12u32..60, 12u32..60, 40u32..120, 40u32..120),
        elements in prop::collection::vec(
            (-6i32..=6, -6i32..=6, -6i32..=6, -6i32..=6),
            0..5,
        ),
    ) {
        let (x, y, w, h) = inner;
        let frame = Rect2f::new(8.0, 8.0, 184.0, 184.0);
        let (image, detector) = boxed_display(PixelRect::new(x, y, w, h), frame);
        // Elements around the box, so that some merge with it and some with each other.
        let elements: Vec<_> = elements
            .into_iter()
            .map(|(l, t, r, b)| {
                let at = |v: u32, by: i32| f64::from(v) + f64::from(by);
                let from = Point2f::new(at(x, l), at(y, t));
                let to = Point2f::new(at(x + w, r), at(y + h, b));
                (Rect2f::from_points(from, to), None)
            })
            .collect();
        let at = Point2f::new(f64::from(x + w / 2), f64::from(y + h / 2));
        let buffer = image.as_buffer();
        let found = detector.query(at, &elements, Some(&buffer), DetectionConfig::default());
        for (i, c) in found.iter().enumerate() {
            for later in &found[i + 1..] {
                prop_assert!(c.rect.area() <= later.rect.area(), "{found:?}");
                prop_assert!(!c.rect.approx_eq(later.rect, 3.0), "{found:?}");
            }
        }
        prop_assert!(found.iter().any(|c| c.source == CandidateSource::Window));
    }

    /// `DisplayDetector::query` always returns candidates sorted ascending by area, containing
    /// the cursor, with the frontmost window winning occlusion and display always present.
    #[test]
    fn prop_detector_occlusion_and_ordering(
        cx in 1.0..1279.0f64,
        cy in 1.0..831.0f64,
        w1_x in 0.0..800.0f64,
        w1_y in 0.0..500.0f64,
        w1_w in 50.0..500.0f64,
        w1_h in 50.0..350.0f64,
        w2_x in 0.0..800.0f64,
        w2_y in 0.0..500.0f64,
        w2_w in 50.0..500.0f64,
        w2_h in 50.0..350.0f64,
    ) {
        let d = display(1280.0, 832.0, 2560, 1664, 2.0);
        let windows = vec![
            WindowCandidate {
                id: 1, owner_pid: 1, owner_name: "Front".into(), title: String::new(),
                bounds: Rect2f::new(w1_x, w1_y, w1_w, w1_h), layer: 0, alpha: 1.0,
            },
            WindowCandidate {
                id: 2, owner_pid: 2, owner_name: "Back".into(), title: String::new(),
                bounds: Rect2f::new(w2_x, w2_y, w2_w, w2_h), layer: 0, alpha: 1.0,
            },
        ];
        let detector = DisplayDetector::new(d.clone(), &windows, None);
        let pos = Point2f::new(cx, cy);
        let cands = detector.query(pos, &[], None, DetectionConfig::default());
        prop_assert!(!cands.is_empty());
        // Sorted by non-decreasing area.
        for pair in cands.windows(2) {
            prop_assert!(pair[0].rect.area() <= pair[1].rect.area() + 1e-6);
        }
        // Every candidate contains the cursor, give or take the half pixel its edges may move
        // when they snap to the pixel grid.
        let slack = 0.5 / d.scale_factor + 1e-9;
        for c in &cands {
            let r = c.rect;
            let reach = Rect2f::new(r.x - slack, r.y - slack, r.width + 2.0 * slack, r.height + 2.0 * slack);
            prop_assert!(reach.contains(pos), "candidate {:?} does not contain {:?}", r, pos);
        }
        // At most one Window candidate (frontmost unoccluded window wins).
        let window_candidates: Vec<_> = cands
            .iter()
            .filter(|c| c.source == CandidateSource::Window)
            .collect();
        prop_assert!(window_candidates.len() <= 1);
        let frontmost = windows.iter().find_map(|window| {
            let local = d.global_to_local_rect(window.bounds)?;
            (local.width >= 12.0 && local.height >= 12.0 && local.contains(pos)).then_some(local)
        });
        match frontmost {
            Some(local) => {
                prop_assert_eq!(window_candidates.len(), 1);
                let expected = local.snap_to_pixel_grid(d.scale_factor);
                prop_assert!(window_candidates[0].rect.approx_eq(expected, 1e-9));
            }
            None => prop_assert!(window_candidates.is_empty()),
        }
        let display_bounds = d.local_bounds();
        for candidate in &cands {
            prop_assert!(candidate.rect.left() >= display_bounds.left() - 1e-6);
            prop_assert!(candidate.rect.top() >= display_bounds.top() - 1e-6);
            prop_assert!(candidate.rect.right() <= display_bounds.right() + 1e-6);
            prop_assert!(candidate.rect.bottom() <= display_bounds.bottom() + 1e-6);
        }
    }

    /// `sample_pixel` honours declared dimensions, stride and truncation, even when the
    /// row offset or pixel bounds are large enough to overflow `usize`.
    #[test]
    fn prop_sample_pixel_bounds_and_overflow(
        width in 0u32..=32,
        height in 0u32..=32,
        x in 0u32..=40,
        y in 0u32..=40,
        bytes_per_row in prop_oneof![Just(usize::MAX), Just(usize::MAX - 3), 0usize..256],
        len in 0usize..=128,
        format in prop_oneof![
            Just(PixelFormat::Bgra8),
            Just(PixelFormat::Rgba8),
            Just(PixelFormat::Argb8),
        ],
        seed in any::<u8>(),
    ) {
        let data: Vec<u8> = (0..len)
            .map(|index| seed.wrapping_add((index as u8).wrapping_mul(17)))
            .collect();
        let buffer = PixelBufferRef {
            data: &data,
            width,
            height,
            bytes_per_row,
            format,
        };
        let expected = if x >= width || y >= height {
            None
        } else {
            (|| {
                let offset = (y as usize)
                    .checked_mul(bytes_per_row)?
                    .checked_add((x as usize).checked_mul(4)?)?;
                let pixel = data.get(offset..offset.checked_add(4)?)?;
                Some(match format {
                    PixelFormat::Bgra8 => RgbColor::new(pixel[2], pixel[1], pixel[0]),
                    PixelFormat::Rgba8 => RgbColor::new(pixel[0], pixel[1], pixel[2]),
                    PixelFormat::Argb8 => RgbColor::new(pixel[1], pixel[2], pixel[3]),
                })
            })()
        };
        prop_assert_eq!(sample_pixel(&buffer, x, y), expected);
    }

    /// `overlaid` clips any signed offset, preserves the base alpha, and never leaks the
    /// opaque sentinel into logical pixels.
    #[test]
    fn prop_overlaid_clips_any_offset(
        bw in 1u32..=8,
        bh in 1u32..=8,
        pw in 1u32..=8,
        ph in 1u32..=8,
        x in prop_oneof![Just(i64::MIN), Just(i64::MAX), -20i64..20],
        y in prop_oneof![Just(i64::MIN), Just(i64::MAX), -20i64..20],
        base_opaque in any::<bool>(),
        patch_opaque in any::<bool>(),
    ) {
        let base_data: Vec<u8> = (0..bw * bh)
            .flat_map(|index| {
                let alpha = if base_opaque { 255 } else { (index % 251) as u8 };
                [index as u8, (index * 3) as u8, (index * 7) as u8, alpha]
            })
            .collect();
        let patch_data: Vec<u8> = (0..pw * ph)
            .flat_map(|index| {
                let alpha = if patch_opaque { 255 } else { (index % 249) as u8 };
                [(index * 5) as u8, (index * 11) as u8, (index * 13) as u8, alpha]
            })
            .collect();
        let base = RgbaImage::new(bw, bh, base_data).unwrap();
        let patch = RgbaImage::new(pw, ph, patch_data).unwrap();
        let overlaid = base.overlaid(&patch, x, y);

        let mut expected = base.to_rgba_bytes();
        let patch_bytes = patch.to_rgba_bytes();
        let left = i128::from(x).max(0).min(i128::from(bw));
        let right = (i128::from(x) + i128::from(pw)).clamp(0, i128::from(bw));
        let top = i128::from(y).max(0).min(i128::from(bh));
        let bottom = (i128::from(y) + i128::from(ph)).clamp(0, i128::from(bh));
        for row in top..bottom {
            for column in left..right {
                let to = ((row as usize * bw as usize) + column as usize) * 4;
                let from = (((row - i128::from(y)) as usize * pw as usize)
                    + (column - i128::from(x)) as usize)
                    * 4;
                expected[to..to + 3].copy_from_slice(&patch_bytes[from..from + 3]);
            }
        }
        prop_assert_eq!(overlaid.to_rgba_bytes(), expected);
        prop_assert_eq!(overlaid.has_alpha(), base.has_alpha());
    }

    /// Every mosaic block is flat, opaque, within the source colors, and repeatable for a seed.
    #[test]
    fn prop_mosaic_blocks_are_uniform_opaque_and_repeatable(
        width in 1u32..=24,
        height in 1u32..=24,
        area_x in 0u32..=32,
        area_y in 0u32..=32,
        area_w in 0u32..=32,
        area_h in 0u32..=32,
        block in 0u32..=12,
        seed in any::<u64>(),
        opaque in any::<bool>(),
    ) {
        let data: Vec<u8> = (0..width * height)
            .flat_map(|index| {
                let alpha = if opaque { 255 } else { (index % 250) as u8 };
                [
                    (index.wrapping_mul(37).wrapping_add(seed as u32)) as u8,
                    (index.wrapping_mul(73).wrapping_add(11)) as u8,
                    (index.wrapping_mul(19).wrapping_add(29)) as u8,
                    alpha,
                ]
            })
            .collect();
        let source = RgbaImage::new(width, height, data).unwrap();
        let area = PixelRect::new(area_x, area_y, area_w, area_h);
        let valid = area_w > 0
            && area_h > 0
            && area_x.checked_add(area_w).is_some_and(|right| right <= width)
            && area_y.checked_add(area_h).is_some_and(|bottom| bottom <= height);
        let result = mosaic(&source, area, block, seed);
        prop_assert_eq!(result.is_ok(), valid);
        let Ok(out) = result else {
            return Ok(());
        };
        prop_assert_eq!((out.width(), out.height()), (area_w, area_h));
        prop_assert!(!out.has_alpha());
        prop_assert!(out.to_rgba_bytes().as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        prop_assert_eq!(&mosaic(&source, area, block, seed).unwrap(), &out);

        let mut min = [255_u8; 3];
        let mut max = [0_u8; 3];
        for row in area_y..area_y + area_h {
            for column in area_x..area_x + area_w {
                let pixel = source.pixel(column, row).unwrap();
                for (channel, (low, high)) in min.iter_mut().zip(max.iter_mut()).enumerate() {
                    *low = (*low).min(pixel[channel]);
                    *high = (*high).max(pixel[channel]);
                }
            }
        }

        let block = block.max(1) as usize;
        for top in (0..area_h as usize).step_by(block) {
            for left in (0..area_w as usize).step_by(block) {
                let first = out.pixel(left as u32, top as u32).unwrap();
                prop_assert!(first[..3]
                    .iter()
                    .zip(min.iter().zip(&max))
                    .all(|(value, (low, high))| low <= value && value <= high));
                for row in top..(top + block).min(area_h as usize) {
                    for column in left..(left + block).min(area_w as usize) {
                        prop_assert_eq!(out.pixel(column as u32, row as u32), Some(first));
                    }
                }
            }
        }
    }
}

fn window(id: u32, bounds: Rect2f) -> WindowCandidate {
    WindowCandidate {
        id,
        owner_pid: 1,
        owner_name: format!("App {id}"),
        title: String::new(),
        bounds,
        layer: 0,
        alpha: 1.0,
    }
}

#[test]
fn counterexample_a_selection_one_pixel_off_a_window_is_not_the_window() {
    let d = display(400.0, 300.0, 800, 600, 2.0);
    let bounds = Rect2f::new(40.0, 30.0, 220.0, 140.0);
    let windows = [window(7, bounds)];
    let framed = |rect| window_framed_by(&windows, &d, rect);
    assert_eq!(framed(bounds), Some(7));
    for (dx, dy) in [(0.5, 0.0), (-0.5, 0.0), (0.0, 0.5), (0.0, -0.5), (1.0, 0.0)] {
        assert_eq!(
            framed(bounds.translate(dx, dy)),
            None,
            "moved by {dx}, {dy}"
        );
    }
    let wider = Rect2f::new(40.0, 30.0, 220.5, 140.0);
    assert_eq!(framed(wider), None);
}

#[test]
fn a_window_is_framed_by_its_suggestion_wherever_it_lies() {
    // On another display, between two pixels, and in front of one with the same frame.
    let mut d = display(400.0, 300.0, 800, 600, 2.0);
    d.bounds = Rect2f::new(-400.0, 100.0, 400.0, 300.0);
    let bounds = Rect2f::new(-360.2, 130.3, 219.9, 140.1);
    let windows = [window(7, bounds), window(8, bounds)];
    let detector = DisplayDetector::new(d.clone(), &windows, None);
    let suggested = &detector.query(
        Point2f::new(100.0, 80.0),
        &[],
        None,
        DetectionConfig::default(),
    )[0];
    assert_eq!(suggested.source, CandidateSource::Window);
    assert_eq!(window_framed_by(&windows, &d, suggested.rect), Some(7));

    // Of a window that reaches over the edge, only a part is selected.
    let over = [window(9, Rect2f::new(-440.0, 130.0, 200.0, 100.0))];
    let part = Rect2f::new(0.0, 30.0, 160.0, 100.0);
    assert_eq!(window_framed_by(&over, &d, part), None);
}

#[test]
fn counterexample_a_region_flush_with_its_window_takes_no_pixels_from_outside() {
    let d = display(400.0, 300.0, 800, 600, 2.0);
    // The window is 500 x 400 px at (100, 100); a black box touches one of its sides, and
    // beyond that side a gray line gives the stronger edge.
    let bounds = Rect2f::new(50.0, 50.0, 250.0, 200.0);
    let boxes = [
        (
            "left",
            PixelRect::new(100, 200, 300, 200),
            PixelRect::new(98, 100, 2, 400),
        ),
        (
            "right",
            PixelRect::new(300, 200, 300, 200),
            PixelRect::new(600, 100, 2, 400),
        ),
        (
            "top",
            PixelRect::new(200, 100, 200, 200),
            PixelRect::new(100, 98, 500, 2),
        ),
        (
            "bottom",
            PixelRect::new(200, 300, 200, 200),
            PixelRect::new(100, 500, 500, 2),
        ),
    ];
    let within = |r: PixelRect, x, y| {
        (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
    };
    for (side, inner, line) in boxes {
        let mut pixels = Vec::with_capacity(800 * 600 * 4);
        for (y, x) in (0..600).flat_map(|y| (0..800).map(move |x| (y, x))) {
            let shade = match () {
                () if within(inner, x, y) => 0,
                () if within(line, x, y) => 30,
                () => 255,
            };
            pixels.extend_from_slice(&[shade, shade, shade, 255]);
        }
        let image = RgbaImage::new(800, 600, pixels).unwrap();
        let index = Arc::new(VisualEdgeIndex::build(&image.as_buffer(), d.scale_factor));
        let detector = DisplayDetector::new(d.clone(), &[window(7, bounds)], Some(index));
        let middle = Point2f::new(
            f64::from(inner.x + inner.width / 2) / 2.0,
            f64::from(inner.y + inner.height / 2) / 2.0,
        );
        let found = detector.query(
            middle,
            &[],
            Some(&image.as_buffer()),
            DetectionConfig::default(),
        );
        assert_eq!(found[0].source, CandidateSource::VisualRegion);
        assert_eq!(d.local_rect_to_pixels(found[0].rect), inner, "{side}");
    }
}

#[test]
fn counterexample_a_selection_resized_to_nothing_at_an_edge_keeps_a_pixel() {
    let d = display(400.0, 300.0, 800, 600, 2.0);
    for (corner, to) in [
        // The top left corner, to the right edge and to the bottom one.
        (Point2f::new(200.0, 150.0), Point2f::new(415.0, 150.0)),
        (Point2f::new(200.0, 150.0), Point2f::new(200.0, 315.0)),
    ] {
        let mut st = SelectionState::new(d.local_bounds(), d.scale_factor, corner);
        st.selection = Some(Rect2f::new(200.0, 150.0, 200.0, 150.0));
        st.mode = SelectionMode::Selected;
        st.on_mouse_down(corner, 1);
        st.on_mouse_move(to, false);
        st.on_mouse_up(to, false);
        let pixels = d.local_rect_to_pixels(st.selection.unwrap());
        assert!(!pixels.is_empty(), "{:?} has no pixels", st.selection);
    }
}

/// A white display of 200 x 200 pixels with a black box, one window, and the index of both.
fn boxed_display(inner: PixelRect, frame: Rect2f) -> (RgbaImage, DisplayDetector) {
    let mut pixels = vec![255; 200 * 200 * 4];
    for y in inner.y..inner.y + inner.height {
        for x in inner.x..inner.x + inner.width {
            pixels[(y as usize * 200 + x as usize) * 4..][..3].fill(0);
        }
    }
    let image = RgbaImage::new(200, 200, pixels).unwrap();
    let index = Arc::new(VisualEdgeIndex::build(&image.as_buffer(), 1.0));
    let display = display(200.0, 200.0, 200, 200, 1.0);
    let detector = DisplayDetector::new(display, &[window(7, frame)], Some(index));
    (image, detector)
}

#[test]
fn counterexample_merged_candidates_stay_in_order_of_size() {
    let frame = Rect2f::new(10.0, 10.0, 140.0, 140.0);
    let (image, detector) = boxed_display(PixelRect::new(23, 23, 94, 94), frame);
    let elements = [
        (Rect2f::new(20.0, 20.0, 90.0, 100.0), None),
        (Rect2f::new(20.0, 20.0, 100.0, 100.0), None),
    ];
    let found = detector.query(
        Point2f::new(60.0, 60.0),
        &elements,
        Some(&image.as_buffer()),
        DetectionConfig::default(),
    );
    let areas: Vec<_> = found.iter().map(|c| c.rect.area()).collect();
    assert_eq!(areas, [9000.0, 10000.0, 19600.0, 40000.0]);
}

#[test]
fn a_window_is_not_replaced_by_what_nearly_fills_it() {
    let frame = Rect2f::new(20.0, 20.0, 120.0, 120.0);
    // What is drawn starts a pixel inside, and so does the element in it.
    let (image, detector) = boxed_display(PixelRect::new(21, 21, 118, 118), frame);
    let element = [(Rect2f::new(21.0, 21.0, 118.0, 118.0), None)];
    for elements in [&[][..], &element] {
        let found = detector.query(
            Point2f::new(60.0, 60.0),
            elements,
            Some(&image.as_buffer()),
            DetectionConfig::default(),
        );
        assert_eq!(found[0].source, CandidateSource::Window);
        assert_eq!(found[0].rect, frame);
        assert_eq!(found.len(), 2);
    }
}

#[test]
fn counterexample_the_window_suggested_has_the_pixel_under_the_pointer() {
    let d = display(400.0, 300.0, 800, 600, 2.0);
    // Side by side, the left one in front, and both down to the bottom of the display.
    let windows = [
        window(1, Rect2f::new(20.0, 30.0, 160.0, 270.0)),
        window(2, Rect2f::new(180.0, 30.0, 220.0, 270.0)),
    ];
    let detector = DisplayDetector::new(d.clone(), &windows, None);
    for (x, id) in [
        (20.0, 1),
        (179.5, 1),
        (179.9, 1),
        (180.0, 2),
        (180.5, 2),
        // The edge of the display, where a drag beyond it leaves the pointer.
        (400.0, 2),
    ] {
        for y in [30.0, 100.0, 300.0] {
            let at = Point2f::new(x, y);
            let found = detector.query(at, &[], None, DetectionConfig::default());
            assert_eq!(
                window_framed_by(&windows, &d, found[0].rect),
                Some(id),
                "{at:?}"
            );
            let (column, row) = d.local_point_to_pixel(at);
            let area = d.local_rect_to_pixels(found[0].rect);
            assert!((area.x..area.x + area.width).contains(&column), "{at:?}");
            assert!((area.y..area.y + area.height).contains(&row), "{at:?}");
        }
    }
}

#[test]
fn the_pointer_is_on_exactly_one_display() {
    // A small display on the right of a larger one, and one above it.
    let mut displays = vec![display(400.0, 300.0, 800, 600, 2.0); 3];
    displays[1].bounds = Rect2f::new(400.0, 0.0, 200.0, 100.0);
    displays[2].bounds = Rect2f::new(0.0, -200.0, 400.0, 200.0);
    let on = |x, y| display_under(&displays, Point2f::new(x, y)).unwrap();
    assert_eq!(on(399.5, 80.0), (0, Point2f::new(399.5, 80.0)));
    assert_eq!(on(400.0, 80.0), (1, Point2f::new(0.0, 80.0)));
    assert_eq!(on(100.0, 0.0), (0, Point2f::new(100.0, 0.0)));
    assert_eq!(on(100.0, -0.5), (2, Point2f::new(100.0, 199.5)));
    // The outer edges.
    assert_eq!(on(600.0, 50.0), (1, Point2f::new(199.5, 50.0)));
    assert_eq!(on(100.0, 300.0), (0, Point2f::new(100.0, 299.5)));
    assert_eq!(on(400.0, 300.0), (0, Point2f::new(399.5, 299.5)));
    assert_eq!(display_under(&[], Point2f::default()), None);
}
