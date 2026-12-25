//! Interactive screenshot selection state machine (Snipaste-grade ergonomics).
//!
//! Supports:
//! - Smart-detected hover highlight with single-click instant selection
//! - Freeform click-and-drag selection (with `Shift` square lock)
//! - Dragging inside the selection to move it smoothly within display bounds
//! - 8-handle resize (4 corners + 4 edges) with seamless flipping across opposite edges
//! - Precision keyboard nudging (`1pt`, `1px` physical, or `10pt`) and resize (`Shift+Arrows`)
//! - Right-click / `Esc` two-step dismissal: clears active selection first, then exits capture

use crate::geometry::{Point2f, Rect2f};

/// The 8 interactive resize handles around an active selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

/// Recommended pointer cursor for the current hover / drag state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorHint {
    Crosshair,
    Move,
    ResizeNwSe,
    ResizeNeSw,
    ResizeNs,
    ResizeEw,
}

impl ResizeHandle {
    #[inline]
    pub const fn cursor(self) -> CursorHint {
        match self {
            Self::TopLeft | Self::BottomRight => CursorHint::ResizeNwSe,
            Self::TopRight | Self::BottomLeft => CursorHint::ResizeNeSw,
            Self::Top | Self::Bottom => CursorHint::ResizeNs,
            Self::Left | Self::Right => CursorHint::ResizeEw,
        }
    }
}

/// Current mode of the capture overlay interaction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SelectionMode {
    /// Hovering before any selection exists; smart-detected candidate is highlighted.
    Hovering,
    /// User pressed mouse and is dragging a new selection (or hasn't crossed drag threshold yet).
    DraggingNew {
        anchor: Point2f,
        has_dragged: bool,
        smart_fallback: Option<Rect2f>,
    },
    /// Selection is settled; floating Action Toolbar is visible.
    Selected,
    /// User is dragging the interior of the selection to translate it.
    Moving {
        drag_start: Point2f,
        initial_rect: Rect2f,
    },
    /// User is dragging one of the 8 resize handles.
    Resizing {
        handle: ResizeHandle,
        /// Fixed anchor edges that stay pinned unless flipped.
        initial_rect: Rect2f,
    },
}

/// High-level action produced by an input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionAction {
    None,
    /// Visual state changed; overlay should redraw.
    Redraw,
    /// User double-clicked inside the selection (trigger default quick copy).
    QuickCopy,
    /// User pressed Escape or right-clicked with no active selection -> exit capture.
    ExitCapture,
}

/// Full interactive selection state for one display.
#[derive(Debug, Clone)]
pub struct SelectionState {
    pub display_bounds: Rect2f,
    pub scale_factor: f64,
    pub mode: SelectionMode,
    /// Active settled or in-progress selection rect in display-local points.
    pub selection: Option<Rect2f>,
    /// Currently hovered smart-detected rect (only used when `mode == Hovering`).
    pub smart_candidate: Option<Rect2f>,
    /// Current cursor position in display-local points.
    pub cursor: Point2f,
    /// Hovered resize handle while in `Selected` mode.
    pub hovered_handle: Option<ResizeHandle>,
}

/// Hit radius around each corner/edge handle in logical points.
const HANDLE_HIT_RADIUS: f64 = 7.0;
/// Minimum pointer travel in points to distinguish drag-to-select from click-smart-rect.
const DRAG_THRESHOLD_SQ: f64 = 9.0; // 3pt

impl SelectionState {
    pub fn new(display_bounds: Rect2f, scale_factor: f64, initial_cursor: Point2f) -> Self {
        Self {
            display_bounds,
            scale_factor: scale_factor.max(1.0),
            mode: SelectionMode::Hovering,
            selection: None,
            smart_candidate: None,
            cursor: initial_cursor,
            hovered_handle: None,
        }
    }

    /// The rectangle that should currently be cut out of the dim mask.
    #[inline]
    pub fn active_rect(&self) -> Option<Rect2f> {
        match self.mode {
            SelectionMode::Hovering => self.smart_candidate,
            SelectionMode::DraggingNew {
                has_dragged: false,
                smart_fallback,
                ..
            } => smart_fallback,
            _ => self.selection,
        }
    }

    /// Whether the floating Action Toolbar should be displayed.
    #[inline]
    pub fn show_toolbar(&self) -> bool {
        matches!(self.mode, SelectionMode::Selected)
            && self
                .selection
                .is_some_and(|r| r.width >= 2.0 && r.height >= 2.0)
    }

    /// Whether the pixel magnifier (loupe) should be displayed.
    #[inline]
    pub fn show_magnifier(&self) -> bool {
        matches!(
            self.mode,
            SelectionMode::Hovering
                | SelectionMode::DraggingNew { .. }
                | SelectionMode::Resizing { .. }
        )
    }

    /// Current pointer cursor hint.
    pub fn cursor_hint(&self) -> CursorHint {
        match self.mode {
            SelectionMode::Hovering | SelectionMode::DraggingNew { .. } => CursorHint::Crosshair,
            SelectionMode::Moving { .. } => CursorHint::Move,
            SelectionMode::Resizing { handle, .. } => handle.cursor(),
            SelectionMode::Selected => {
                if let Some(h) = self.hovered_handle {
                    h.cursor()
                } else if self.selection.is_some_and(|r| r.contains(self.cursor)) {
                    CursorHint::Move
                } else {
                    CursorHint::Crosshair
                }
            }
        }
    }

    /// Update the hovered smart candidate (when in `Hovering` mode).
    pub fn set_smart_candidate(&mut self, rect: Option<Rect2f>) -> bool {
        if self.smart_candidate != rect {
            self.smart_candidate = rect;
            true
        } else {
            false
        }
    }

    /// Hit-test the 8 resize handles around `rect` at point `p`.
    ///
    /// They reach `HANDLE_HIT_RADIUS` outwards, and inwards at most a third of the side, so
    /// that a small selection keeps the middles of its edges and an inside to move it by.
    pub fn hit_test_handle(rect: Rect2f, p: Point2f) -> Option<ResizeHandle> {
        /// Whether `at` is by the start of a side, by its end, and anywhere along it.
        fn along(at: f64, start: f64, end: f64) -> (bool, bool, bool) {
            let outwards = HANDLE_HIT_RADIUS;
            let inwards = outwards.min((end - start) / 3.0);
            (
                (start - outwards..=start + inwards).contains(&at),
                (end - inwards..=end + outwards).contains(&at),
                (start - outwards..=end + outwards).contains(&at),
            )
        }
        let (left, right, in_x) = along(p.x, rect.left(), rect.right());
        let (top, bottom, in_y) = along(p.y, rect.top(), rect.bottom());

        // Corners have priority over edges, which are grabbed along the full side (much
        // easier than only at their middles).
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeHandle::TopLeft),
            (_, true, true, _) => Some(ResizeHandle::TopRight),
            (true, _, _, true) => Some(ResizeHandle::BottomLeft),
            (_, true, _, true) => Some(ResizeHandle::BottomRight),
            (_, _, true, _) if in_x => Some(ResizeHandle::Top),
            (_, _, _, true) if in_x => Some(ResizeHandle::Bottom),
            (true, ..) if in_y => Some(ResizeHandle::Left),
            (_, true, ..) if in_y => Some(ResizeHandle::Right),
            _ => None,
        }
    }

    /// Handle pointer press (`click_count == 2` for double-click).
    pub fn on_mouse_down(&mut self, pos: Point2f, click_count: u32) -> SelectionAction {
        let pos = self.clamp_point(pos);
        self.cursor = pos;

        if self.mode == SelectionMode::Selected
            && let Some(sel) = self.selection
        {
            if click_count >= 2 && sel.contains(pos) {
                return SelectionAction::QuickCopy;
            }
            if let Some(handle) = Self::hit_test_handle(sel, pos) {
                self.mode = SelectionMode::Resizing {
                    handle,
                    initial_rect: sel,
                };
                self.hovered_handle = Some(handle);
                return SelectionAction::Redraw;
            }
            if sel.contains(pos) {
                self.mode = SelectionMode::Moving {
                    drag_start: pos,
                    initial_rect: sel,
                };
                return SelectionAction::Redraw;
            }
        }

        // Start a brand-new selection (or prepare to commit smart candidate on plain click).
        let smart_fallback = if self.mode == SelectionMode::Hovering {
            self.smart_candidate
        } else {
            None
        };
        self.mode = SelectionMode::DraggingNew {
            anchor: pos,
            has_dragged: false,
            smart_fallback,
        };
        SelectionAction::Redraw
    }

    /// Handle pointer move (while hovering or dragging). `shift` locks 1:1 aspect ratio when dragging new.
    pub fn on_mouse_move(&mut self, pos: Point2f, shift: bool) -> SelectionAction {
        let pos = self.clamp_point(pos);
        self.cursor = pos;

        match self.mode {
            SelectionMode::Hovering => SelectionAction::Redraw,
            SelectionMode::Selected => {
                self.hovered_handle = self
                    .selection
                    .and_then(|sel| Self::hit_test_handle(sel, pos));
                SelectionAction::Redraw
            }
            SelectionMode::DraggingNew {
                anchor,
                mut has_dragged,
                smart_fallback,
            } => {
                if !has_dragged && anchor.distance_sq(pos) >= DRAG_THRESHOLD_SQ {
                    has_dragged = true;
                    self.mode = SelectionMode::DraggingNew {
                        anchor,
                        has_dragged: true,
                        smart_fallback,
                    };
                }
                if has_dragged {
                    let target = if shift {
                        let dx = pos.x - anchor.x;
                        let dy = pos.y - anchor.y;
                        let sx = dx.signum();
                        let sy = dy.signum();
                        let max_x = if sx >= 0.0 {
                            (self.display_bounds.right() - anchor.x).max(0.0)
                        } else {
                            (anchor.x - self.display_bounds.left()).max(0.0)
                        };
                        let max_y = if sy >= 0.0 {
                            (self.display_bounds.bottom() - anchor.y).max(0.0)
                        } else {
                            (anchor.y - self.display_bounds.top()).max(0.0)
                        };
                        let side = dx.abs().max(dy.abs()).min(max_x.min(max_y));
                        Point2f::new(anchor.x + side * sx, anchor.y + side * sy)
                    } else {
                        pos
                    };
                    let rect = self
                        .snap_inside_bounds(Rect2f::from_points(anchor, self.clamp_point(target)));
                    self.selection = Some(rect);
                }
                SelectionAction::Redraw
            }
            SelectionMode::Moving {
                drag_start,
                initial_rect,
            } => {
                let dx = pos.x - drag_start.x;
                let dy = pos.y - drag_start.y;
                let moved = self.snap_inside_bounds(
                    initial_rect
                        .translate(dx, dy)
                        .clamp_inside(self.display_bounds),
                );
                self.selection = Some(moved);
                SelectionAction::Redraw
            }
            SelectionMode::Resizing {
                handle,
                initial_rect,
            } => {
                let resized = self.snap_inside_bounds(
                    Self::apply_resize(handle, initial_rect, pos).clamp_inside(self.display_bounds),
                );
                self.selection = Some(resized);
                SelectionAction::Redraw
            }
        }
    }

    /// Handle pointer release. `shift` is as for [`Self::on_mouse_move`].
    pub fn on_mouse_up(&mut self, pos: Point2f, shift: bool) -> SelectionAction {
        let pos = self.clamp_point(pos);
        // The last stretch may come with the release alone. A press that did not move stays
        // a click, also beside the exact edge of a handle.
        if pos != self.cursor {
            self.on_mouse_move(pos, shift);
        }

        match self.mode {
            SelectionMode::DraggingNew {
                has_dragged,
                smart_fallback,
                ..
            } => {
                if !has_dragged {
                    if let Some(smart) = smart_fallback {
                        self.selection = Some(smart.clamp_inside(self.display_bounds));
                        self.mode = SelectionMode::Selected;
                    } else {
                        self.selection = None;
                        self.mode = SelectionMode::Hovering;
                    }
                } else if self
                    .selection
                    .is_some_and(|r| r.width >= 2.0 && r.height >= 2.0)
                {
                    self.mode = SelectionMode::Selected;
                } else {
                    self.selection = None;
                    self.mode = SelectionMode::Hovering;
                }
                self.hovered_handle = self
                    .selection
                    .and_then(|sel| Self::hit_test_handle(sel, pos));
                SelectionAction::Redraw
            }
            SelectionMode::Moving { .. } | SelectionMode::Resizing { .. } => {
                self.mode = SelectionMode::Selected;
                self.hovered_handle = self
                    .selection
                    .and_then(|sel| Self::hit_test_handle(sel, pos));
                SelectionAction::Redraw
            }
            _ => SelectionAction::None,
        }
    }

    /// Handle Escape or Right-Click:
    /// - If a selection is active -> clear back to `Hovering` (Snipaste muscle memory!)
    /// - If already hovering -> exit capture.
    pub fn on_cancel(&mut self) -> SelectionAction {
        match self.mode {
            SelectionMode::Hovering => SelectionAction::ExitCapture,
            _ => {
                self.selection = None;
                self.hovered_handle = None;
                self.mode = SelectionMode::Hovering;
                SelectionAction::Redraw
            }
        }
    }

    /// Keyboard precision nudge (`dx`, `dy` in steps of 1):
    /// - `resize == false`: moves selection (or moves cursor in `Hovering` mode).
    /// - `resize == true`: adjusts selection width/height from bottom/right edge.
    /// - `step_points`: `1.0` for 1pt, `1.0 / scale` for 1 physical pixel, `10.0` for fast jump.
    pub fn nudge(&mut self, dx: i32, dy: i32, resize: bool, step_points: f64) -> SelectionAction {
        let sx = dx as f64 * step_points;
        let sy = dy as f64 * step_points;
        if let Some(sel) = self.selection {
            let next = if resize {
                let min_step = 1.0 / self.scale_factor;
                let max_w = (self.display_bounds.right() - sel.x).max(0.0);
                let max_h = (self.display_bounds.bottom() - sel.y).max(0.0);
                Rect2f::new(
                    sel.x,
                    sel.y,
                    (sel.width + sx).clamp(min_step.min(max_w), max_w),
                    (sel.height + sy).clamp(min_step.min(max_h), max_h),
                )
            } else {
                sel.translate(sx, sy).clamp_inside(self.display_bounds)
            };
            self.selection = Some(self.snap_inside_bounds(next));
            SelectionAction::Redraw
        } else {
            // From pixel to pixel: the edge itself, where the mouse can be, is past the last.
            let from = self.clamp_to_pixels(self.cursor);
            self.cursor = self.clamp_to_pixels(Point2f::new(from.x + sx, from.y + sy));
            SelectionAction::Redraw
        }
    }

    /// Immediately select the entire display (`Cmd+A`).
    pub fn select_all(&mut self) -> SelectionAction {
        self.selection = Some(self.display_bounds);
        self.mode = SelectionMode::Selected;
        SelectionAction::Redraw
    }

    /// Compute resized rectangle with seamless flipping when dragged past the opposite edge.
    fn apply_resize(handle: ResizeHandle, init: Rect2f, cursor: Point2f) -> Rect2f {
        let (x0, x1) = match handle {
            ResizeHandle::TopLeft | ResizeHandle::Left | ResizeHandle::BottomLeft => {
                (cursor.x, init.right())
            }
            ResizeHandle::TopRight | ResizeHandle::Right | ResizeHandle::BottomRight => {
                (init.left(), cursor.x)
            }
            ResizeHandle::Top | ResizeHandle::Bottom => (init.left(), init.right()),
        };
        let (y0, y1) = match handle {
            ResizeHandle::TopLeft | ResizeHandle::Top | ResizeHandle::TopRight => {
                (cursor.y, init.bottom())
            }
            ResizeHandle::BottomLeft | ResizeHandle::Bottom | ResizeHandle::BottomRight => {
                (init.top(), cursor.y)
            }
            ResizeHandle::Left | ResizeHandle::Right => (init.top(), init.bottom()),
        };
        Rect2f::from_points(Point2f::new(x0, y0), Point2f::new(x1, y1))
    }

    /// Snap edges to physical pixel grid while staying strictly within `display_bounds`.
    /// At least one pixel stays: an empty rect at the right or bottom edge takes the last.
    #[inline]
    fn snap_inside_bounds(&self, rect: Rect2f) -> Rect2f {
        let snapped = rect.snap_to_pixel_grid(self.scale_factor);
        snapped
            .intersect(self.display_bounds)
            .unwrap_or_else(|| snapped.clamp_inside(self.display_bounds))
    }

    /// The nearest point of the display that is on one of its pixels.
    fn clamp_to_pixels(&self, p: Point2f) -> Point2f {
        let pixel = 1.0 / self.scale_factor;
        let bounds = self.display_bounds;
        let p = self.clamp_point(p);
        Point2f::new(
            p.x.min(bounds.right() - pixel).max(bounds.left()),
            p.y.min(bounds.bottom() - pixel).max(bounds.top()),
        )
    }

    #[inline]
    fn clamp_point(&self, p: Point2f) -> Point2f {
        let x = if p.x.is_finite() {
            p.x
        } else {
            self.display_bounds.left()
        };
        let y = if p.y.is_finite() {
            p.y
        } else {
            self.display_bounds.top()
        };
        Point2f::new(
            x.clamp(self.display_bounds.left(), self.display_bounds.right()),
            y.clamp(self.display_bounds.top(), self.display_bounds.bottom()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Rect2f {
        Rect2f::new(0.0, 0.0, 1280.0, 832.0)
    }

    #[test]
    fn click_commits_smart_candidate_and_cancel_clears_then_exits() {
        let mut st = SelectionState::new(bounds(), 2.0, Point2f::new(100.0, 100.0));
        let smart = Rect2f::new(50.0, 60.0, 300.0, 200.0);
        st.set_smart_candidate(Some(smart));

        st.on_mouse_down(Point2f::new(100.0, 100.0), 1);
        st.on_mouse_up(Point2f::new(101.0, 101.0), false);
        assert_eq!(st.mode, SelectionMode::Selected);
        assert_eq!(st.selection, Some(smart));
        assert!(st.show_toolbar());

        // First cancel clears selection back to Hovering.
        assert_eq!(st.on_cancel(), SelectionAction::Redraw);
        assert_eq!(st.mode, SelectionMode::Hovering);
        assert_eq!(st.selection, None);

        // Second cancel exits capture.
        assert_eq!(st.on_cancel(), SelectionAction::ExitCapture);
    }

    #[test]
    fn resize_flips_cleanly_past_opposite_edge() {
        let mut st = SelectionState::new(bounds(), 2.0, Point2f::new(200.0, 200.0));
        st.selection = Some(Rect2f::new(200.0, 200.0, 100.0, 100.0));
        st.mode = SelectionMode::Selected;

        // Grab BottomRight handle at (300, 300) and drag past TopLeft to (150, 140).
        st.on_mouse_down(Point2f::new(300.0, 300.0), 1);
        st.on_mouse_move(Point2f::new(150.0, 140.0), false);
        st.on_mouse_up(Point2f::new(150.0, 140.0), false);

        assert_eq!(st.selection, Some(Rect2f::new(150.0, 140.0, 50.0, 60.0)));
    }

    /// What a drag along `path` selects, with a window under it. The pointer goes down at
    /// the first point and up at the last, which no move event reports if `silent`.
    fn dragged(path: &[(f64, f64)], shift: bool, silent: bool) -> Option<Rect2f> {
        let points: Vec<_> = path.iter().map(|&(x, y)| Point2f::new(x, y)).collect();
        let mut st = SelectionState::new(bounds(), 2.0, points[0]);
        st.set_smart_candidate(Some(Rect2f::new(40.0, 30.0, 500.0, 400.0)));
        st.on_mouse_down(points[0], 1);
        let moves = if silent {
            1..points.len() - 1
        } else {
            1..points.len()
        };
        for to in &points[moves] {
            st.on_mouse_move(*to, shift);
        }
        st.on_mouse_up(points[points.len() - 1], shift);
        st.selection
    }

    #[test]
    fn a_drag_ends_where_the_button_goes_up() {
        let small = [(200.0, 150.0), (202.0, 152.0), (203.0, 152.0)];
        assert_eq!(
            dragged(&small, false, true),
            Some(Rect2f::new(200.0, 150.0, 3.0, 2.0))
        );
        let large = [(200.0, 150.0), (260.0, 190.0), (280.0, 210.0)];
        for path in [&small, &large] {
            for shift in [false, true] {
                assert_eq!(dragged(path, shift, true), dragged(path, shift, false));
            }
        }
    }

    #[test]
    fn a_resize_and_a_move_end_where_the_button_goes_up() {
        let start = Rect2f::new(100.0, 100.0, 200.0, 150.0);
        let mut st = SelectionState::new(bounds(), 2.0, Point2f::new(0.0, 0.0));
        st.selection = Some(start);
        st.mode = SelectionMode::Selected;
        st.on_mouse_down(Point2f::new(200.0, 170.0), 1);
        st.on_mouse_up(Point2f::new(210.0, 175.0), false);
        assert_eq!(st.selection, Some(start.translate(10.0, 5.0)));
        assert_eq!(st.mode, SelectionMode::Selected);

        // A click on a handle, off the edge, moves nothing.
        st.on_mouse_down(Point2f::new(314.0, 258.0), 1);
        st.on_mouse_up(Point2f::new(314.0, 258.0), false);
        assert_eq!(st.selection, Some(start.translate(10.0, 5.0)));
        st.on_mouse_down(Point2f::new(310.0, 255.0), 1);
        st.on_mouse_up(Point2f::new(330.0, 265.0), false);
        assert_eq!(st.selection, Some(Rect2f::new(110.0, 105.0, 220.0, 160.0)));
    }

    #[test]
    fn every_handle_shown_is_the_one_grabbed() {
        use ResizeHandle::*;
        // From the smallest selection that shows handles on.
        for (width, height) in [(12.0, 12.0), (100.0, 14.0), (14.0, 100.0), (300.0, 200.0)] {
            let rect = Rect2f::new(50.0, 60.0, width, height);
            for (x, y, handle) in [
                (0.0, 0.0, TopLeft),
                (0.5, 0.0, Top),
                (1.0, 0.0, TopRight),
                (1.0, 0.5, Right),
                (1.0, 1.0, BottomRight),
                (0.5, 1.0, Bottom),
                (0.0, 1.0, BottomLeft),
                (0.0, 0.5, Left),
            ] {
                let dot = Point2f::new(50.0 + x * width, 60.0 + y * height);
                assert_eq!(
                    SelectionState::hit_test_handle(rect, dot),
                    Some(handle),
                    "{width} x {height}"
                );
            }
            // Between them the selection is moved.
            assert_eq!(SelectionState::hit_test_handle(rect, rect.center()), None);
        }
        // They are grabbed from the outside as far as ever.
        let rect = Rect2f::new(50.0, 60.0, 100.0, 14.0);
        let outside = Point2f::new(43.0, 53.0);
        assert_eq!(
            SelectionState::hit_test_handle(rect, outside),
            Some(TopLeft)
        );
    }

    #[test]
    fn every_key_press_moves_the_pointer_a_pixel_at_the_edges_too() {
        let mut st = SelectionState::new(bounds(), 2.0, Point2f::new(1279.0, 831.0));
        let mut pixel_after = |dx, dy| {
            st.nudge(dx, dy, false, 0.5);
            (st.cursor.x * 2.0, st.cursor.y * 2.0)
        };
        assert_eq!(pixel_after(1, 1), (2559.0, 1663.0));
        // The last pixel of each side.
        assert_eq!(pixel_after(1, 1), (2559.0, 1663.0));
        assert_eq!(pixel_after(-1, -1), (2558.0, 1662.0));

        // The mouse can leave the pointer on the edge itself.
        st.on_mouse_move(Point2f::new(1280.0, 832.0), false);
        st.nudge(-1, -1, false, 0.5);
        assert_eq!(st.cursor, Point2f::new(1279.0, 831.0));
    }

    #[test]
    fn physical_pixel_nudge_on_retina_2x() {
        let mut st = SelectionState::new(bounds(), 2.0, Point2f::new(100.0, 100.0));
        st.selection = Some(Rect2f::new(100.0, 100.0, 200.0, 150.0));
        st.mode = SelectionMode::Selected;

        // 1 physical pixel = 0.5pt at 2x Retina.
        st.nudge(1, 0, false, 0.5);
        assert_eq!(st.selection, Some(Rect2f::new(100.5, 100.0, 200.0, 150.0)));

        // Resize height by +2pt.
        st.nudge(0, 2, true, 1.0);
        assert_eq!(st.selection, Some(Rect2f::new(100.5, 100.0, 200.0, 152.0)));
    }

    #[test]
    fn double_click_inside_selection_triggers_quick_copy() {
        let mut st = SelectionState::new(bounds(), 2.0, Point2f::new(150.0, 150.0));
        st.selection = Some(Rect2f::new(100.0, 100.0, 200.0, 150.0));
        st.mode = SelectionMode::Selected;
        assert_eq!(
            st.on_mouse_down(Point2f::new(150.0, 150.0), 2),
            SelectionAction::QuickCopy
        );
    }
}
