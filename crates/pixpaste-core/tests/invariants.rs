//! Counterexample regressions & property tests for `pixpaste-core` invariants.

use pixpaste_core::color::RgbColor;
use pixpaste_core::config::{AppConfig, ImageFormat};
use pixpaste_core::detect::{CandidateSource, DetectionConfig, DisplayDetector, WindowCandidate};
use pixpaste_core::geometry::{
    DisplayInfo, PixelRect, Point2f, Rect2f, Size2f, place_magnifier, place_size_badge,
    place_toolbar,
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
    assert!(frame.width >= MIN_SIDE && frame.height >= MIN_SIDE);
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

#[derive(Debug, Clone)]
enum SelOp {
    Down(f64, f64, u32),
    Move(f64, f64, bool),
    Up(f64, f64),
    Nudge(i32, i32, bool, f64),
    SelectAll,
    Cancel,
}

fn sel_op_strategy() -> impl Strategy<Value = SelOp> {
    prop_oneof![
        (-100.0..1500.0, -100.0..1000.0, 1u32..=2).prop_map(|(x, y, c)| SelOp::Down(x, y, c)),
        (-100.0..1500.0, -100.0..1000.0, any::<bool>()).prop_map(|(x, y, s)| SelOp::Move(x, y, s)),
        (-100.0..1500.0, -100.0..1000.0).prop_map(|(x, y)| SelOp::Up(x, y)),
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
                SelOp::Up(x, y) => { st.on_mouse_up(Point2f::new(x, y)); }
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
                prop_assert!(sel.width >= 0.0 && sel.height >= 0.0);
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
        prop_assert!(frame.width >= MIN_SIDE && frame.height >= MIN_SIDE);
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
        let detector = DisplayDetector::new(d, &windows, None);
        let pos = Point2f::new(cx, cy);
        let cands = detector.query(pos, &[], None, DetectionConfig::default());
        prop_assert!(!cands.is_empty());
        // Sorted by non-decreasing area.
        for pair in cands.windows(2) {
            prop_assert!(pair[0].rect.area() <= pair[1].rect.area() + 1e-6);
        }
        // Every candidate contains the cursor.
        for c in &cands {
            prop_assert!(c.rect.contains(pos), "candidate {:?} does not contain {:?}", c.rect, pos);
        }
        // At most one Window candidate (frontmost unoccluded window wins).
        let win_count = cands.iter().filter(|c| c.source == CandidateSource::Window).count();
        prop_assert!(win_count <= 1);
    }
}
