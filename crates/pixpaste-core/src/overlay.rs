//! What one display's capture overlay shows: the selection and the smart candidates
//! under the pointer.

use std::sync::Arc;

use crate::detect::{
    CandidateSource, DetectionCandidate, DetectionConfig, DisplayDetector, PixelBufferRef,
    VisualEdgeIndex, WindowCandidate,
};
use crate::geometry::{DisplayInfo, Point2f, Rect2f};
use crate::selection::{CursorHint, SelectionAction, SelectionMode, SelectionState};

/// How far a candidate may shift between two pointer positions and still be the same one.
const SAME_CANDIDATE: f64 = 4.0;

/// The overlay of one frozen display.
#[derive(Debug, Clone)]
pub struct OverlayState {
    pub selection: SelectionState,
    detector: DisplayDetector,
    candidates: Vec<DetectionCandidate>,
    chosen: usize,
    /// Whether the user chose it, rather than it being the one suggested first.
    picked: bool,
    /// Whether the pointer is over this display.
    pointer_inside: bool,
    /// Whether a drag in the selection covers an area with a mosaic.
    mosaic_tool: bool,
    /// Where the mosaic being dragged out started, and where the pointer is.
    mosaic_drag: Option<(Point2f, Point2f)>,
}

impl OverlayState {
    /// `windows` are front to back in global points, `pointer` is local to the display.
    pub fn new(display: DisplayInfo, windows: &[WindowCandidate], pointer: Point2f) -> Self {
        let bounds = display.local_bounds();
        Self {
            selection: SelectionState::new(bounds, display.scale_factor, pointer),
            pointer_inside: bounds.contains(pointer),
            detector: DisplayDetector::new(display, windows, None),
            candidates: Vec::new(),
            chosen: 0,
            picked: false,
            mosaic_tool: false,
            mosaic_drag: None,
        }
    }

    /// Takes `windows`, front to back in global points, for those on the screen; they show
    /// with the next [`Self::refresh_candidates`].
    pub fn set_windows(&mut self, windows: &[WindowCandidate]) {
        self.detector.set_windows(windows);
        // What was suggested without them no longer counts.
        self.candidates.clear();
    }

    pub fn mosaic_tool(&self) -> bool {
        self.mosaic_tool
    }

    /// Turns the mosaic tool on or off. It works only on a settled selection.
    pub fn toggle_mosaic_tool(&mut self) {
        self.mosaic_tool = !self.mosaic_tool && self.selection.mode == SelectionMode::Selected;
        self.mosaic_drag = None;
    }

    /// A press at `at`: with the mosaic tool, inside the selection, it starts a mosaic
    /// and returns `true`; the selection does not hear it.
    pub fn begin_mosaic(&mut self, at: Point2f) -> bool {
        let inside = self.selection.selection.is_some_and(|s| s.contains(at));
        if self.mosaic_tool && self.selection.mode == SelectionMode::Selected && inside {
            self.mosaic_drag = Some((at, at));
            self.selection.cursor = at;
        }
        self.mosaic_drag.is_some()
    }

    /// Whether a mosaic is being dragged out.
    pub fn is_drawing_mosaic(&self) -> bool {
        self.mosaic_drag.is_some()
    }

    pub fn drag_mosaic(&mut self, to: Point2f) {
        if let Some((_, current)) = &mut self.mosaic_drag {
            *current = to;
            self.selection.cursor = to;
        }
    }

    /// The area being dragged out, inside the selection and on whole pixels.
    pub fn mosaic_draft(&self) -> Option<Rect2f> {
        let (from, to) = self.mosaic_drag?;
        let sel = self.selection.selection?;
        let clipped = Rect2f::from_points(from, to).intersect(sel)?;
        clipped
            .snap_to_pixel_grid(self.selection.scale_factor)
            .intersect(sel)
    }

    /// The press ended: the area to cover, if it is at least a point on each side.
    pub fn end_mosaic(&mut self) -> Option<Rect2f> {
        let draft = self.mosaic_draft();
        self.mosaic_drag = None;
        draft.filter(|r| r.width >= 1.0 && r.height >= 1.0)
    }

    /// Escape or a right click: as [`SelectionState::on_cancel`], and the tool goes off
    /// with the selection.
    pub fn cancel(&mut self) -> SelectionAction {
        let action = self.selection.on_cancel();
        if self.selection.mode == SelectionMode::Hovering {
            self.mosaic_tool = false;
            self.mosaic_drag = None;
        }
        action
    }

    /// The pointer's shape: a crosshair where the mosaic tool draws.
    pub fn cursor_hint(&self) -> CursorHint {
        let in_selection = self
            .selection
            .selection
            .is_some_and(|s| s.contains(self.selection.cursor));
        if self.mosaic_drag.is_some() || (self.mosaic_tool && in_selection) {
            CursorHint::Crosshair
        } else {
            self.selection.cursor_hint()
        }
    }

    pub fn display(&self) -> &DisplayInfo {
        &self.detector.display
    }

    /// Enables visual region detection, once the display's index is built.
    pub fn set_visual_index(&mut self, index: &Arc<VisualEdgeIndex>) {
        self.detector
            .visual_index
            .get_or_insert_with(|| Arc::clone(index));
    }

    /// The pointer came over the display or left it. Without it nothing is suggested.
    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
        if !inside {
            self.candidates.clear();
            self.chosen = 0;
            self.picked = false;
            self.selection.set_smart_candidate(None);
        }
    }

    /// Whether the user has not selected anything yet.
    pub fn is_hovering(&self) -> bool {
        self.selection.mode == SelectionMode::Hovering
    }

    pub fn shows_magnifier(&self) -> bool {
        self.pointer_inside && self.selection.show_magnifier()
    }

    /// Looks up the candidates under the pointer again. The one in use stays chosen while
    /// the pointer is still inside it; otherwise the window is, or the innermost one
    /// where there is no window. The whole display, which the pointer never leaves, stays
    /// only if the user picked it.
    pub fn refresh_candidates(
        &mut self,
        accessibility: &[(Rect2f, Option<String>)],
        pixels: &PixelBufferRef<'_>,
        config: DetectionConfig,
    ) {
        if !self.is_hovering() || !self.pointer_inside {
            return;
        }
        let previous = self
            .candidate()
            .filter(|c| self.picked || c.source != CandidateSource::Display)
            .map(|c| c.rect);
        self.candidates =
            self.detector
                .query(self.selection.cursor, accessibility, Some(pixels), config);
        let kept = previous.and_then(|rect| {
            // The nearest, as others may be within reach too.
            let shifts = self.candidates.iter().map(|c| c.rect.edge_distance(rect));
            shifts
                .enumerate()
                .filter(|(_, shift)| *shift <= SAME_CANDIDATE)
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(i, _)| i)
        });
        self.picked &= kept.is_some();
        self.chosen = kept
            .or_else(|| {
                self.candidates
                    .iter()
                    .position(|c| c.source == CandidateSource::Window)
            })
            .unwrap_or(0);
        self.suggest_chosen();
    }

    /// Moves the choice `by` candidates outwards, around the ends.
    pub fn cycle_candidate(&mut self, by: isize) {
        if self.is_hovering() && !self.candidates.is_empty() {
            let count = self.candidates.len() as isize;
            self.chosen = (self.chosen as isize + by).rem_euclid(count) as usize;
            self.picked = true;
            self.suggest_chosen();
        }
    }

    /// Size of the active rectangle in pixels, with what was detected while hovering.
    pub fn size_label(&self) -> Option<String> {
        let size = self
            .display()
            .local_rect_to_pixels(self.selection.active_rect()?);
        let size = format!("{} × {}", size.width, size.height);
        if !self.is_hovering() {
            return Some(size);
        }
        let source = self
            .candidate()
            .map_or(CandidateSource::Display, |c| c.source)
            .label();
        Some(match self.candidates.len() {
            0 | 1 => format!("{source} · {size}"),
            count => format!("{source} · {size}  {}/{count}", self.chosen + 1),
        })
    }

    fn candidate(&self) -> Option<&DetectionCandidate> {
        self.candidates.get(self.chosen)
    }

    fn suggest_chosen(&mut self) {
        let rect = self.candidate().map(|c| c.rect);
        self.selection.set_smart_candidate(rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::RgbaImage;

    fn window(title: &str, bounds: Rect2f) -> WindowCandidate {
        WindowCandidate {
            id: 1,
            owner_pid: 1,
            owner_name: title.to_owned(),
            title: String::new(),
            bounds,
            layer: 0,
            alpha: 1.0,
        }
    }

    #[test]
    fn suggests_the_window_under_the_pointer_and_cycles_to_the_display() {
        let display = DisplayInfo {
            id: 1,
            name: "Main".to_owned(),
            bounds: Rect2f::new(0.0, 0.0, 200.0, 100.0),
            scale_factor: 2.0,
            pixel_width: 400,
            pixel_height: 200,
            is_primary: true,
        };
        let image = RgbaImage::new(400, 200, vec![255; 400 * 200 * 4]).unwrap();
        let refresh = |o: &mut OverlayState| {
            o.refresh_candidates(&[], &image.as_buffer(), DetectionConfig::default());
        };
        let frame = Rect2f::new(20.0, 10.0, 100.0, 60.0);
        let mut overlay =
            OverlayState::new(display, &[window("App", frame)], Point2f::new(50.0, 40.0));

        refresh(&mut overlay);
        assert_eq!(overlay.selection.active_rect(), Some(frame));
        let label = overlay.size_label().unwrap();
        assert!(label.contains("200 × 120  1/2"), "{label}");

        // The choice survives a move inside it, and wraps around.
        overlay.cycle_candidate(1);
        overlay
            .selection
            .on_mouse_move(Point2f::new(52.0, 41.0), false);
        refresh(&mut overlay);
        assert_eq!(
            overlay.selection.active_rect(),
            Some(Rect2f::new(0.0, 0.0, 200.0, 100.0))
        );
        overlay.cycle_candidate(1);
        assert_eq!(overlay.selection.active_rect(), Some(frame));

        overlay.set_pointer_inside(false);
        assert_eq!(overlay.selection.active_rect(), None);
        assert!(!overlay.shows_magnifier());
        refresh(&mut overlay);
        assert_eq!(overlay.size_label(), None);
    }

    #[test]
    fn the_display_stays_chosen_over_a_window_that_nearly_fills_it() {
        let bounds = Rect2f::new(0.0, 0.0, 400.0, 300.0);
        let display = DisplayInfo {
            id: 1,
            name: "Main".to_owned(),
            bounds,
            scale_factor: 2.0,
            pixel_width: 800,
            pixel_height: 600,
            is_primary: true,
        };
        let image = RgbaImage::new(800, 600, vec![255; 800 * 600 * 4]).unwrap();
        let refresh = |o: &mut OverlayState| {
            o.refresh_candidates(&[], &image.as_buffer(), DetectionConfig::default());
        };
        for margin in [3.5, 4.0, 5.0] {
            let frame = Rect2f::new(margin, margin, 400.0 - 2.0 * margin, 300.0 - 2.0 * margin);
            let at = Point2f::new(200.0, 150.0);
            let mut overlay = OverlayState::new(display.clone(), &[window("App", frame)], at);
            refresh(&mut overlay);
            assert_eq!(overlay.selection.active_rect(), Some(frame));
            overlay.cycle_candidate(1);
            for x in [201.0, 202.0] {
                overlay
                    .selection
                    .on_mouse_move(Point2f::new(x, 150.0), false);
                refresh(&mut overlay);
                assert_eq!(overlay.selection.active_rect(), Some(bounds), "{margin} pt");
            }
        }
    }

    #[test]
    fn a_window_is_suggested_after_the_display_was_for_want_of_one() {
        let bounds = Rect2f::new(0.0, 0.0, 200.0, 100.0);
        let display = DisplayInfo {
            id: 1,
            name: "Main".to_owned(),
            bounds,
            scale_factor: 2.0,
            pixel_width: 400,
            pixel_height: 200,
            is_primary: true,
        };
        let image = RgbaImage::new(400, 200, vec![255; 400 * 200 * 4]).unwrap();
        let hover = |o: &mut OverlayState, x: f64, y: f64| {
            o.selection.on_mouse_move(Point2f::new(x, y), false);
            o.refresh_candidates(&[], &image.as_buffer(), DetectionConfig::default());
            o.selection.active_rect()
        };
        let frame = Rect2f::new(20.0, 10.0, 100.0, 60.0);

        // The windows are listed only after the picture shows.
        let mut overlay = OverlayState::new(display, &[], Point2f::new(50.0, 40.0));
        assert_eq!(hover(&mut overlay, 50.0, 40.0), Some(bounds));
        overlay.set_windows(&[window("App", frame)]);
        assert_eq!(hover(&mut overlay, 50.0, 40.0), Some(frame));

        // The window comes before what is in it, and stays while the pointer is inside.
        let mut overlay = OverlayState::new(overlay.display().clone(), &[], Point2f::default());
        let element = [(Rect2f::new(40.0, 30.0, 30.0, 20.0), None)];
        let hover_element = |o: &mut OverlayState, x: f64, y: f64| {
            o.selection.on_mouse_move(Point2f::new(x, y), false);
            o.refresh_candidates(&element, &image.as_buffer(), DetectionConfig::default());
            o.selection.active_rect()
        };
        assert_eq!(hover_element(&mut overlay, 50.0, 40.0), Some(element[0].0));
        overlay.set_windows(&[window("App", frame)]);
        assert_eq!(hover_element(&mut overlay, 50.0, 40.0), Some(frame));
        assert_eq!(hover_element(&mut overlay, 52.0, 41.0), Some(frame));

        // Out to the desktop and back in.
        assert_eq!(hover_element(&mut overlay, 180.0, 90.0), Some(bounds));
        assert_eq!(hover_element(&mut overlay, 50.0, 40.0), Some(frame));
        assert_eq!(hover(&mut overlay, 180.0, 90.0), Some(bounds));
        assert_eq!(hover(&mut overlay, 50.0, 40.0), Some(frame));
    }

    #[test]
    fn the_mosaic_tool_draws_inside_the_selection_only() {
        let display = DisplayInfo {
            id: 1,
            name: "Main".to_owned(),
            bounds: Rect2f::new(0.0, 0.0, 200.0, 100.0),
            scale_factor: 2.0,
            pixel_width: 400,
            pixel_height: 200,
            is_primary: true,
        };
        let mut overlay = OverlayState::new(display, &[], Point2f::new(5.0, 5.0));
        // No tool before something is selected.
        overlay.toggle_mosaic_tool();
        assert!(!overlay.mosaic_tool());

        let selected = Rect2f::new(20.0, 10.0, 100.0, 60.0);
        overlay.selection.selection = Some(selected);
        overlay.selection.mode = SelectionMode::Selected;
        overlay.toggle_mosaic_tool();
        assert!(overlay.mosaic_tool());
        assert!(!overlay.begin_mosaic(Point2f::new(5.0, 5.0)));

        assert!(overlay.begin_mosaic(Point2f::new(30.0, 20.0)));
        assert_eq!(overlay.cursor_hint(), CursorHint::Crosshair);
        overlay.drag_mosaic(Point2f::new(190.0, 40.25));
        // Clipped to the selection, on whole pixels of the 2x display.
        let covered = Some(Rect2f::new(30.0, 20.0, 90.0, 20.5));
        assert_eq!(overlay.mosaic_draft(), covered);
        assert_eq!(overlay.end_mosaic(), covered);
        assert!(!overlay.is_drawing_mosaic());
        assert_eq!(overlay.selection.mode, SelectionMode::Selected);

        // A click without a drag covers nothing.
        overlay.begin_mosaic(Point2f::new(40.0, 30.0));
        assert_eq!(overlay.end_mosaic(), None);

        assert_eq!(overlay.cancel(), SelectionAction::Redraw);
        assert!(!overlay.mosaic_tool());
    }
}
