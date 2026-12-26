//! Zoom and opacity of a floating pinned image.

use crate::geometry::{Point2f, Rect2f, Size2f};

const ZOOM: std::ops::RangeInclusive<f64> = 0.25..=5.0;
const OPACITY: std::ops::RangeInclusive<f64> = 0.2..=1.0;
/// From this zoom on, pixels show as squares. Below it squares of uneven width would make
/// text ragged.
const SHARP_ZOOM: f64 = 2.0;
/// A pin is not made smaller than this on a side, in points, or it could not be grabbed.
pub const MIN_SIDE: f64 = 24.0;

/// Vertical travel of one scroll event, positive upwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollStep {
    /// Points, from a touchpad.
    Points(f64),
    /// Notches, from a mouse wheel.
    Lines(f64),
}

/// How one pin is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinView {
    base: Size2f,
    zoom: f64,
    opacity: f64,
}

impl PinView {
    /// `base` is the size at 100%, in points.
    pub fn new(base: Size2f) -> Self {
        let side = |v: f64| if v.is_finite() && v > 0.0 { v } else { 1.0 };
        Self {
            base: Size2f::new(side(base.width), side(base.height)),
            zoom: 1.0,
            opacity: 1.0,
        }
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    /// The smallest zoom: where the shorter side gets to [`MIN_SIDE`], or 100% for a picture
    /// that is smaller by itself. Both sides stop together, so the proportions stay.
    fn least_zoom(&self) -> f64 {
        let shorter = self.base.width.min(self.base.height);
        (MIN_SIDE / shorter).clamp(*ZOOM.start(), 1.0)
    }

    /// The size at the smallest zoom, in points.
    pub fn least_size(&self) -> Size2f {
        let zoom = self.least_zoom();
        Size2f::new(self.base.width * zoom, self.base.height * zoom)
    }

    /// Whether the pixels show as sharp squares instead of being smoothed.
    pub fn is_sharp(&self) -> bool {
        self.zoom >= SHARP_ZOOM
    }

    pub fn opacity(&self) -> f64 {
        self.opacity
    }

    pub fn zoom_by(&mut self, factor: f64) {
        if factor.is_nan() || factor <= 0.0 {
            return;
        }
        let next = self.zoom * factor;
        if next.is_nan() {
            return;
        }
        self.zoom = next.clamp(self.least_zoom(), *ZOOM.end());
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = 1.0;
    }

    pub fn set_opacity(&mut self, opacity: f64) {
        if opacity.is_nan() {
            return;
        }
        self.opacity = opacity.clamp(*OPACITY.start(), *OPACITY.end());
    }

    pub fn scroll_zoom(&mut self, step: ScrollStep) {
        let factor = match step {
            ScrollStep::Points(dy) if dy.is_finite() => (1.0 + dy * 0.005).clamp(0.85, 1.15),
            ScrollStep::Lines(dy) if dy.is_finite() && dy > 0.0 => 1.08,
            ScrollStep::Lines(dy) if dy.is_finite() && dy < 0.0 => 1.0 / 1.08,
            _ => return,
        };
        self.zoom_by(factor);
    }

    pub fn scroll_opacity(&mut self, step: ScrollStep) {
        let delta = match step {
            ScrollStep::Points(dy) if dy.is_finite() => dy * 0.004,
            ScrollStep::Lines(dy) if dy.is_finite() && dy != 0.0 => dy.signum() * 0.08,
            _ => return,
        };
        self.set_opacity(self.opacity + delta);
    }

    /// The window frame of the current zoom, around `center`.
    pub fn frame_around(&self, center: Point2f) -> Rect2f {
        let width = self.base.width * self.zoom;
        let height = self.base.height * self.zoom;
        Rect2f::new(
            center.x - width * 0.5,
            center.y - height * 0.5,
            width,
            height,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_center_and_stays_in_range() {
        let mut pin = PinView::new(Size2f::new(200.0, 100.0));
        let center = Point2f::new(500.0, 300.0);
        pin.zoom_by(2.0);
        assert_eq!(
            pin.frame_around(center),
            Rect2f::new(300.0, 200.0, 400.0, 200.0)
        );
        pin.zoom_by(100.0);
        assert_eq!(pin.zoom(), 5.0);
        pin.zoom_by(0.0001);
        assert_eq!(pin.zoom(), 0.25);
        pin.reset_zoom();
        assert_eq!(pin.frame_around(center).center(), center);
        assert_eq!(pin.zoom(), 1.0);
    }

    #[test]
    fn a_pin_stops_shrinking_before_it_is_too_small_to_grab() {
        let least = |width, height| {
            let mut pin = PinView::new(Size2f::new(width, height));
            pin.zoom_by(0.001);
            let frame = pin.frame_around(Point2f::new(0.0, 0.0));
            assert_eq!(frame.size(), pin.least_size());
            (pin.zoom(), frame.width, frame.height)
        };
        assert_eq!(least(200.0, 100.0), (0.25, 50.0, 25.0));
        assert_eq!(least(100.0, 48.0), (0.5, 50.0, 24.0));
        assert_eq!(least(100.0, 10.0), (1.0, 100.0, 10.0));
    }

    #[test]
    fn pixels_are_sharp_from_twice_the_size_on() {
        let mut pin = PinView::new(Size2f::new(200.0, 100.0));
        assert!(!pin.is_sharp());
        pin.zoom_by(1.9);
        assert!(!pin.is_sharp());
        pin.reset_zoom();
        pin.zoom_by(2.0);
        assert!(pin.is_sharp());
        pin.reset_zoom();
        assert!(!pin.is_sharp());
    }

    #[test]
    fn scrolling_changes_opacity_within_its_range() {
        let mut pin = PinView::new(Size2f::new(200.0, 100.0));
        pin.scroll_opacity(ScrollStep::Lines(-1.0));
        assert!((pin.opacity() - 0.92).abs() < 1e-9);
        pin.scroll_opacity(ScrollStep::Points(-1000.0));
        assert_eq!(pin.opacity(), 0.2);
        pin.scroll_opacity(ScrollStep::Points(1000.0));
        assert_eq!(pin.opacity(), 1.0);
    }
}
