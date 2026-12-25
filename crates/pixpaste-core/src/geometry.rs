//! Multi-display, mixed-DPI logical & physical pixel geometry.
//!
//! Convention: global logical coordinates are in **points** with the primary
//! display's top-left corner at `(0, 0)` and `+y` growing downward. Displays to
//! the left or above the primary display have negative origins.

use serde::{Deserialize, Serialize};

/// A 2D point in logical points (display-local or global screen space).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point2f {
    pub x: f64,
    pub y: f64,
}

impl Point2f {
    #[inline]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn distance_sq(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }
}

/// A 2D size in logical points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Size2f {
    pub width: f64,
    pub height: f64,
}

impl Size2f {
    #[inline]
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// A normalized rectangle in logical points (`width >= 0`, `height >= 0`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect2f {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect2f {
    #[inline]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub const fn size(self) -> Size2f {
        Size2f::new(self.width, self.height)
    }

    /// Construct a normalized rectangle from two arbitrary corner points.
    #[inline]
    pub fn from_points(a: Point2f, b: Point2f) -> Self {
        let min_x = a.x.min(b.x);
        let min_y = a.y.min(b.y);
        let max_x = a.x.max(b.x);
        let max_y = a.y.max(b.y);
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    }

    #[inline]
    pub fn left(self) -> f64 {
        self.x
    }

    #[inline]
    pub fn top(self) -> f64 {
        self.y
    }

    #[inline]
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    #[inline]
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    #[inline]
    pub fn area(self) -> f64 {
        self.width.max(0.0) * self.height.max(0.0)
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    #[inline]
    pub fn center(self) -> Point2f {
        Point2f::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// Whether `p` is in the rectangle. As with pixels, the right and bottom edges belong to
    /// what comes after it, so of two rectangles side by side only one has a point.
    #[inline]
    pub fn contains(self, p: Point2f) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    /// Intersection of two rectangles, returning `None` if disjoint or zero-area.
    #[inline]
    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Self::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    /// Translate rectangle by `(dx, dy)`.
    #[inline]
    pub fn translate(self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy, self.width, self.height)
    }

    /// Clamp rectangle inside `bounds`, shrinking if larger than `bounds`.
    pub fn clamp_inside(self, bounds: Self) -> Self {
        let bw = if bounds.width.is_finite() {
            bounds.width.max(0.0)
        } else {
            0.0
        };
        let bh = if bounds.height.is_finite() {
            bounds.height.max(0.0)
        } else {
            0.0
        };
        let bx = if bounds.x.is_finite() { bounds.x } else { 0.0 };
        let by = if bounds.y.is_finite() { bounds.y } else { 0.0 };
        let w = if self.width.is_finite() {
            self.width.clamp(0.0, bw)
        } else {
            0.0
        };
        let h = if self.height.is_finite() {
            self.height.clamp(0.0, bh)
        } else {
            0.0
        };
        let max_x = (bx + bw - w).max(bx);
        let max_y = (by + bh - h).max(by);
        let x = if self.x.is_finite() {
            self.x.clamp(bx, max_x)
        } else {
            bx
        };
        let y = if self.y.is_finite() {
            self.y.clamp(by, max_y)
        } else {
            by
        };
        Self::new(x, y, w, h)
    }

    /// How far apart the edges are, in points, for the edge where it is most.
    #[inline]
    pub fn edge_distance(self, other: Self) -> f64 {
        (self.left() - other.left())
            .abs()
            .max((self.top() - other.top()).abs())
            .max((self.right() - other.right()).abs())
            .max((self.bottom() - other.bottom()).abs())
    }

    /// True if all four edges are within `tolerance` points of `other`.
    #[inline]
    pub fn approx_eq(self, other: Self, tolerance: f64) -> bool {
        self.edge_distance(other) <= tolerance
    }

    /// Snap rectangle edges to physical pixel grid for `scale_factor`.
    pub fn snap_to_pixel_grid(self, scale_factor: f64) -> Self {
        let s = scale_factor.max(1.0);
        let x0 = (self.left() * s).round() / s;
        let y0 = (self.top() * s).round() / s;
        let x1 = (self.right() * s).round() / s;
        let y1 = (self.bottom() * s).round() / s;
        Self::new(x0, y0, (x1 - x0).max(1.0 / s), (y1 - y0).max(1.0 / s))
    }
}

/// An exact integer rectangle in physical backing pixels (`[0..pixel_width, 0..pixel_height]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    #[inline]
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// Which of `displays` the pointer at `global` is on, and where on it, in its own points.
///
/// It is always on one: at the outer edge of a display, which belongs to no pixel, it is on
/// the last pixel there.
pub fn display_under<'a>(
    displays: impl IntoIterator<Item = &'a DisplayInfo>,
    global: Point2f,
) -> Option<(usize, Point2f)> {
    displays
        .into_iter()
        .map(|d| d.nearest_pixel(d.global_to_local_point(global)))
        .enumerate()
        .min_by(|(_, (_, a)), (_, (_, b))| a.total_cmp(b))
        .map(|(index, (at, _))| (index, at))
}

/// Geometry metadata for a single physical display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    /// Stable OS display identifier (e.g. `CGDirectDisplayID` on macOS).
    pub id: u32,
    /// Human-readable display name.
    pub name: String,
    /// Global logical bounds in points (top-left origin, `+y` down).
    pub bounds: Rect2f,
    /// Backing pixel ratio (`1.0`, `2.0`, `3.0`, etc.).
    pub scale_factor: f64,
    /// Captured physical backing width in pixels.
    pub pixel_width: u32,
    /// Captured physical backing height in pixels.
    pub pixel_height: u32,
    /// True if this is the primary display.
    pub is_primary: bool,
}

impl DisplayInfo {
    /// Display-local logical bounds (`0, 0, bounds.width, bounds.height`).
    #[inline]
    pub fn local_bounds(&self) -> Rect2f {
        Rect2f::new(0.0, 0.0, self.bounds.width, self.bounds.height)
    }

    /// Convert a global screen point to display-local logical coordinates.
    #[inline]
    pub fn global_to_local_point(&self, global: Point2f) -> Point2f {
        Point2f::new(global.x - self.bounds.x, global.y - self.bounds.y)
    }

    /// The point nearest to `local` that is on a pixel of the display, and its squared
    /// distance: zero for one that is.
    pub(crate) fn nearest_pixel(&self, local: Point2f) -> (Point2f, f64) {
        let bounds = self.local_bounds();
        if bounds.contains(local) {
            return (local, 0.0);
        }
        let pixel = 1.0 / self.scale_factor.max(1.0);
        let nearest = Point2f::new(
            local.x.min(bounds.right() - pixel).max(0.0),
            local.y.min(bounds.bottom() - pixel).max(0.0),
        );
        (nearest, local.distance_sq(nearest))
    }

    /// Convert a display-local logical point to global screen coordinates.
    #[inline]
    pub fn local_to_global_point(&self, local: Point2f) -> Point2f {
        Point2f::new(local.x + self.bounds.x, local.y + self.bounds.y)
    }

    /// Convert a global screen rectangle to display-local coordinates clipped to this display.
    pub fn global_to_local_rect(&self, global: Rect2f) -> Option<Rect2f> {
        let clipped = global.intersect(self.bounds)?;
        Some(clipped.translate(-self.bounds.x, -self.bounds.y))
    }

    /// Convert a display-local logical rectangle to global screen coordinates.
    #[inline]
    pub fn local_to_global_rect(&self, local: Rect2f) -> Rect2f {
        local.translate(self.bounds.x, self.bounds.y)
    }

    /// Convert a display-local logical point to clamped physical pixel coordinates.
    pub fn local_point_to_pixel(&self, local: Point2f) -> (u32, u32) {
        if self.pixel_width == 0 || self.pixel_height == 0 {
            return (0, 0);
        }
        let sx = self.pixel_width as f64 / self.bounds.width.max(1.0);
        let sy = self.pixel_height as f64 / self.bounds.height.max(1.0);
        let px = (local.x * sx)
            .floor()
            .clamp(0.0, (self.pixel_width - 1) as f64) as u32;
        let py = (local.y * sy)
            .floor()
            .clamp(0.0, (self.pixel_height - 1) as f64) as u32;
        (px, py)
    }

    /// Convert a display-local logical rectangle to an exact clamped physical `PixelRect`.
    ///
    /// Uses actual `pixel_width / bounds.width` ratios so non-integer scaled macOS
    /// Retina modes (e.g. "More Space") never drift by a pixel.
    pub fn local_rect_to_pixels(&self, local: Rect2f) -> PixelRect {
        if self.pixel_width == 0 || self.pixel_height == 0 {
            return PixelRect::default();
        }
        let Some(clipped) = local.intersect(self.local_bounds()) else {
            return PixelRect::default();
        };
        let sx = self.pixel_width as f64 / self.bounds.width.max(1.0);
        let sy = self.pixel_height as f64 / self.bounds.height.max(1.0);

        let x0 = (clipped.left() * sx)
            .round()
            .clamp(0.0, (self.pixel_width - 1) as f64) as u32;
        let y0 = (clipped.top() * sy)
            .round()
            .clamp(0.0, (self.pixel_height - 1) as f64) as u32;
        let x1 = (clipped.right() * sx)
            .round()
            .clamp(0.0, self.pixel_width as f64) as u32;
        let y1 = (clipped.bottom() * sy)
            .round()
            .clamp(0.0, self.pixel_height as f64) as u32;

        let w = x1.saturating_sub(x0).max(1).min(self.pixel_width - x0);
        let h = y1.saturating_sub(y0).max(1).min(self.pixel_height - y0);
        PixelRect::new(x0, y0, w, h)
    }

    /// Convert a physical `PixelRect` back into display-local logical points.
    pub fn pixels_to_local_rect(&self, pixels: PixelRect) -> Rect2f {
        if self.pixel_width == 0 || self.pixel_height == 0 {
            return Rect2f::default();
        }
        let sx = self.bounds.width / self.pixel_width as f64;
        let sy = self.bounds.height / self.pixel_height as f64;
        Rect2f::new(
            pixels.x as f64 * sx,
            pixels.y as f64 * sy,
            pixels.width as f64 * sx,
            pixels.height as f64 * sy,
        )
    }
}

/// Compute collision-free display-local position for the floating Action Toolbar.
///
/// Prefers below bottom-right of `selection`; flips above top-right if near bottom;
/// falls back inside bottom-right of `selection` for full-screen selections.
pub fn place_toolbar(selection: Rect2f, toolbar_size: Size2f, display_bounds: Rect2f) -> Point2f {
    const GAP: f64 = 8.0;
    const MARGIN: f64 = 8.0;

    let preferred_x = selection.right() - toolbar_size.width;
    let x = preferred_x.clamp(
        display_bounds.left() + MARGIN,
        (display_bounds.right() - toolbar_size.width - MARGIN).max(display_bounds.left() + MARGIN),
    );

    let below_y = selection.bottom() + GAP;
    let above_y = selection.top() - GAP - toolbar_size.height;

    let y = if below_y + toolbar_size.height + MARGIN <= display_bounds.bottom() {
        below_y
    } else if above_y >= display_bounds.top() + MARGIN {
        above_y
    } else {
        (selection.bottom() - toolbar_size.height - MARGIN).clamp(
            display_bounds.top() + MARGIN,
            (display_bounds.bottom() - toolbar_size.height - MARGIN)
                .max(display_bounds.top() + MARGIN),
        )
    };

    Point2f::new(x, y)
}

/// Compute collision-free display-local position for the selection size HUD pill.
///
/// Prefers above top-left of `selection`; flips inside top-left if near the top edge.
pub fn place_size_badge(selection: Rect2f, badge_size: Size2f, display_bounds: Rect2f) -> Point2f {
    const GAP: f64 = 6.0;
    const MARGIN: f64 = 6.0;

    let x = selection.left().clamp(
        display_bounds.left() + MARGIN,
        (display_bounds.right() - badge_size.width - MARGIN).max(display_bounds.left() + MARGIN),
    );
    let above_y = selection.top() - GAP - badge_size.height;
    let y = if above_y >= display_bounds.top() + MARGIN {
        above_y
    } else {
        (selection.top() + GAP).min(display_bounds.bottom() - badge_size.height - MARGIN)
    };
    Point2f::new(x, y)
}

/// Compute collision-free display-local position for the cursor Pixel Magnifier (loupe).
///
/// Prefers bottom-right of cursor with offset; flips left/up near screen borders so it
/// never clips off screen or obscures the cursor pixel.
pub fn place_magnifier(cursor: Point2f, loupe_size: Size2f, display_bounds: Rect2f) -> Point2f {
    const OFFSET: f64 = 20.0;
    const MARGIN: f64 = 8.0;

    let mut x = cursor.x + OFFSET;
    if x + loupe_size.width + MARGIN > display_bounds.right() {
        x = cursor.x - OFFSET - loupe_size.width;
    }
    x = x.clamp(
        display_bounds.left() + MARGIN,
        (display_bounds.right() - loupe_size.width - MARGIN).max(display_bounds.left() + MARGIN),
    );

    let mut y = cursor.y + OFFSET;
    if y + loupe_size.height + MARGIN > display_bounds.bottom() {
        y = cursor.y - OFFSET - loupe_size.height;
    }
    y = y.clamp(
        display_bounds.top() + MARGIN,
        (display_bounds.bottom() - loupe_size.height - MARGIN).max(display_bounds.top() + MARGIN),
    );

    Point2f::new(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retina_display() -> DisplayInfo {
        DisplayInfo {
            id: 1,
            name: "Built-in Retina".into(),
            bounds: Rect2f::new(0.0, 0.0, 1280.0, 832.0),
            scale_factor: 2.0,
            pixel_width: 2560,
            pixel_height: 1664,
            is_primary: true,
        }
    }

    fn left_external_display() -> DisplayInfo {
        DisplayInfo {
            id: 2,
            name: "External 4K".into(),
            bounds: Rect2f::new(-1920.0, -200.0, 1920.0, 1080.0),
            scale_factor: 2.0,
            pixel_width: 3840,
            pixel_height: 2160,
            is_primary: false,
        }
    }

    #[test]
    fn negative_origin_multi_display_transforms() {
        let d = left_external_display();
        let global = Rect2f::new(-1000.0, 100.0, 400.0, 300.0);
        let local = d.global_to_local_rect(global).unwrap();
        assert_eq!(local, Rect2f::new(920.0, 300.0, 400.0, 300.0));
        let px = d.local_rect_to_pixels(local);
        assert_eq!(px, PixelRect::new(1840, 600, 800, 600));
        assert_eq!(d.local_to_global_rect(local), global);
    }

    #[test]
    fn non_integer_scaled_retina_clamps_exact() {
        let d = DisplayInfo {
            id: 3,
            name: "More Space".into(),
            bounds: Rect2f::new(0.0, 0.0, 1470.0, 956.0),
            scale_factor: 2.0,
            pixel_width: 2560,
            pixel_height: 1664,
            is_primary: true,
        };
        let full = d.local_rect_to_pixels(d.local_bounds());
        assert_eq!(full, PixelRect::new(0, 0, 2560, 1664));
    }

    #[test]
    fn toolbar_flips_when_near_bottom_edge() {
        let bounds = retina_display().local_bounds();
        let sel = Rect2f::new(400.0, 700.0, 300.0, 120.0);
        let pos = place_toolbar(sel, Size2f::new(220.0, 38.0), bounds);
        assert!(pos.y + 38.0 <= sel.top());
    }

    #[test]
    fn toolbar_falls_back_inside_for_fullscreen_selection() {
        let bounds = retina_display().local_bounds();
        let pos = place_toolbar(bounds, Size2f::new(220.0, 38.0), bounds);
        assert!(pos.y >= bounds.top() && pos.y + 38.0 <= bounds.bottom());
    }

    #[test]
    fn magnifier_flips_away_from_bottom_right_corner() {
        let bounds = retina_display().local_bounds();
        let loupe = Size2f::new(150.0, 150.0);
        let pos = place_magnifier(Point2f::new(1260.0, 820.0), loupe, bounds);
        assert!(pos.x + loupe.width <= bounds.right());
        assert!(pos.y + loupe.height <= bounds.bottom());
        assert!(pos.x < 1260.0 && pos.y < 820.0);
    }
}
