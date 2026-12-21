//! What one display's capture overlay shows: the selection and the smart candidates
//! under the pointer.

use std::sync::Arc;

use crate::detect::{
    CandidateSource, DetectionCandidate, DetectionConfig, DisplayDetector, PixelBufferRef,
    VisualEdgeIndex, WindowCandidate,
};
use crate::geometry::{DisplayInfo, Point2f, Rect2f};
use crate::selection::{SelectionMode, SelectionState};

/// How far a candidate may shift between two pointer positions and still be the same one.
const SAME_CANDIDATE: f64 = 4.0;

/// The overlay of one frozen display.
#[derive(Debug, Clone)]
pub struct OverlayState {
    pub selection: SelectionState,
    detector: DisplayDetector,
    candidates: Vec<DetectionCandidate>,
    chosen: usize,
    /// Whether the pointer is over this display.
    pointer_inside: bool,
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
    /// the pointer is still inside it; otherwise the innermost is.
    pub fn refresh_candidates(
        &mut self,
        accessibility: &[(Rect2f, Option<String>)],
        pixels: &PixelBufferRef<'_>,
        config: DetectionConfig,
    ) {
        if !self.is_hovering() || !self.pointer_inside {
            return;
        }
        let previous = self.candidate().map(|c| c.rect);
        self.candidates =
            self.detector
                .query(self.selection.cursor, accessibility, Some(pixels), config);
        self.chosen = previous
            .and_then(|rect| {
                self.candidates
                    .iter()
                    .position(|c| c.rect.approx_eq(rect, SAME_CANDIDATE))
            })
            .unwrap_or(0);
        self.suggest_chosen();
    }

    /// Moves the choice `by` candidates outwards, around the ends.
    pub fn cycle_candidate(&mut self, by: isize) {
        if self.is_hovering() && !self.candidates.is_empty() {
            let count = self.candidates.len() as isize;
            self.chosen = (self.chosen as isize + by).rem_euclid(count) as usize;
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
            count => format!("{source} · {size}  [Tab {}/{count}]", self.chosen + 1),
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
        assert!(label.contains("200 × 120  [Tab 1/2]"), "{label}");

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
}
