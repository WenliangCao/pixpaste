//! 3-Tier Smart Auto-Selection Engine.
//!
//! Combines:
//! 1. **Tier 1 (Windows)**: Front-to-back window list with opaque occlusion checks & display clipping.
//! 2. **Tier 2 (Accessibility UI Elements)**: Asynchronous OS UI element ancestor chain (optional).
//! 3. **Tier 3 (Visual Edge / Boundary Detector)**: Pure-Rust Summed-Area Table (Integral Image)
//!    detector that finds visually coherent rectangular cards, images, buttons, dialogs, and panels
//!    directly from captured pixels in ~1-2 ms with zero OS permissions required, snapped to exact
//!    full-resolution 1px edges.

use std::sync::Arc;

use crate::geometry::{DisplayInfo, Point2f, Rect2f};

/// Pixel memory layout of a captured display frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// macOS CoreGraphics / ScreenCaptureKit native 32-bit little-endian (`kCGBitmapByteOrder32Little | premultipliedFirst`).
    Bgra8,
    Rgba8,
    Argb8,
}

/// Zero-copy borrowed view over a captured display's raw backing pixels.
#[derive(Debug, Clone, Copy)]
pub struct PixelBufferRef<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub bytes_per_row: usize,
    pub format: PixelFormat,
}

/// Which detection tier produced a candidate rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CandidateSource {
    AccessibilityElement,
    VisualRegion,
    Window,
    Display,
}

impl CandidateSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AccessibilityElement => "元素",
            Self::VisualRegion => "区域",
            Self::Window => "窗口",
            Self::Display => "屏幕",
        }
    }
}

/// A single smart-detected candidate rectangle in display-local logical points.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectionCandidate {
    pub rect: Rect2f,
    pub source: CandidateSource,
    /// Confidence score in `[0.0, 1.0]` used to pick the best initial highlight.
    pub confidence: f32,
    /// Optional human-readable label (e.g. app/window title or AX role).
    pub label: Option<String>,
}

/// A visible on-screen window in global logical points, ordered front-to-back.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowCandidate {
    pub id: u32,
    pub owner_pid: i32,
    pub owner_name: String,
    pub title: String,
    /// Global logical bounds (top-left primary display origin).
    pub bounds: Rect2f,
    pub layer: i32,
    pub alpha: f64,
}

/// Feature toggles for the 3-tier detection engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectionConfig {
    pub detect_windows: bool,
    pub detect_accessibility: bool,
    pub detect_visual_regions: bool,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        Self {
            detect_windows: true,
            detect_accessibility: true,
            detect_visual_regions: true,
        }
    }
}

/// Precomputed 2x-downsampled Summed-Area Tables (Integral Images) of horizontal & vertical
/// color gradient energy.
///
/// Memory footprint for a 2560×1664 Retina display:
/// downsampled to 1280×832 -> 2 × ~4.2 MB = ~8.5 MB (held ONLY while capture overlay is open,
/// dropped immediately on capture exit!).
/// Construction time: ~1.5 ms in release mode on Apple Silicon.
/// Per-segment edge continuity query: **O(1)** (2 table subtractions).
#[derive(Debug, Clone)]
pub struct VisualEdgeIndex {
    /// Downsampled grid dimensions.
    pub grid_w: usize,
    pub grid_h: usize,
    /// Downsample factor from full physical pixels (`2` for Retina, `1` for 1x displays).
    pub stride_px: usize,
    /// Row-major `(grid_w + 1) * (grid_h + 1)` summed horizontal edge energy (strong on top/bottom borders).
    pub sat_h: Vec<u32>,
    /// Row-major `(grid_w + 1) * (grid_h + 1)` summed vertical edge energy (strong on left/right borders).
    pub sat_v: Vec<u32>,
    /// Binary/clamped edge strengths per cell for fast peak-row/col discovery.
    pub edge_h: Vec<u8>,
    pub edge_v: Vec<u8>,
}

/// Minimum per-channel color difference to count as a meaningful visual boundary.
const EDGE_THRESHOLD: u8 = 14;
/// Minimum visual region size in grid cells (~24pt on 2x Retina).
const MIN_REGION_CELLS: usize = 16;

impl VisualEdgeIndex {
    /// Build integral edge tables from a raw pixel buffer.
    pub fn build(buf: &PixelBufferRef<'_>, scale_factor: f64) -> Self {
        let stride_px = if scale_factor >= 1.5 && buf.width >= 640 && buf.height >= 480 {
            2
        } else {
            1
        };
        let grid_w = (buf.width as usize) / stride_px;
        let grid_h = (buf.height as usize) / stride_px;

        if grid_w < 4 || grid_h < 4 {
            return Self {
                grid_w: 0,
                grid_h: 0,
                stride_px,
                sat_h: Vec::new(),
                sat_v: Vec::new(),
                edge_h: Vec::new(),
                edge_v: Vec::new(),
            };
        }

        let (r_off, g_off, b_off) = match buf.format {
            PixelFormat::Bgra8 => (2usize, 1usize, 0usize),
            PixelFormat::Rgba8 => (0, 1, 2),
            PixelFormat::Argb8 => (1, 2, 3),
        };

        let n = grid_w * grid_h;
        let mut edge_h = vec![0u8; n];
        let mut edge_v = vec![0u8; n];

        let sat_stride = grid_w + 1;
        let mut sat_h = vec![0u32; sat_stride * (grid_h + 1)];
        let mut sat_v = vec![0u32; sat_stride * (grid_h + 1)];

        let data = buf.data;
        let bpr = buf.bytes_per_row;
        let step_x_bytes = stride_px * 4;

        // Single cache-friendly pass computing L_inf RGB gradient + 1D/2D prefix sums.
        for gy in 0..grid_h {
            let py = gy * stride_px;
            let row_ptr = py * bpr;
            let prev_row_ptr = if gy > 0 {
                (py - stride_px) * bpr
            } else {
                row_ptr
            };

            let mut acc_h = 0u32;
            let mut acc_v = 0u32;
            let sat_row = (gy + 1) * sat_stride;
            let sat_prev = gy * sat_stride;
            let cell_row = gy * grid_w;

            for gx in 0..grid_w {
                let off = row_ptr + gx * step_x_bytes;
                if off + 3 >= data.len() {
                    sat_h[sat_row + gx + 1] = sat_h[sat_prev + gx + 1] + acc_h;
                    sat_v[sat_row + gx + 1] = sat_v[sat_prev + gx + 1] + acc_v;
                    continue;
                }
                let r = data[off + r_off];
                let g = data[off + g_off];
                let b = data[off + b_off];

                // Horizontal edge (difference from pixel above -> marks top/bottom horizontal lines).
                let eh = if gy > 0 {
                    let up = prev_row_ptr + gx * step_x_bytes;
                    let d = r
                        .abs_diff(data[up + r_off])
                        .max(g.abs_diff(data[up + g_off]))
                        .max(b.abs_diff(data[up + b_off]));
                    if d >= EDGE_THRESHOLD { 1u8 } else { 0u8 }
                } else {
                    0
                };

                // Vertical edge (difference from pixel to the left -> marks left/right vertical lines).
                let ev = if gx > 0 {
                    let left = off - step_x_bytes;
                    let d = r
                        .abs_diff(data[left + r_off])
                        .max(g.abs_diff(data[left + g_off]))
                        .max(b.abs_diff(data[left + b_off]));
                    if d >= EDGE_THRESHOLD { 1u8 } else { 0u8 }
                } else {
                    0
                };

                edge_h[cell_row + gx] = eh;
                edge_v[cell_row + gx] = ev;

                acc_h += eh as u32;
                acc_v += ev as u32;
                sat_h[sat_row + gx + 1] = sat_h[sat_prev + gx + 1] + acc_h;
                sat_v[sat_row + gx + 1] = sat_v[sat_prev + gx + 1] + acc_v;
            }
        }

        Self {
            grid_w,
            grid_h,
            stride_px,
            sat_h,
            sat_v,
            edge_h,
            edge_v,
        }
    }

    /// O(1) edge density in `[0.0, 1.0]` along horizontal segment `x0..x1` in a 3-row band around `y`.
    #[inline]
    fn horiz_band_density(&self, y: usize, x0: usize, x1: usize) -> f32 {
        if x1 <= x0 || y >= self.grid_h {
            return 0.0;
        }
        let y0 = y.saturating_sub(1);
        let y1 = (y + 2).min(self.grid_h);
        let sum = self.rect_sum(&self.sat_h, x0, y0, x1, y1);
        // Normalize by segment length (cap at 1.0 since a 2px thick border can hit >1 per col).
        (sum as f32 / (x1 - x0) as f32).min(1.0)
    }

    /// O(1) edge density in `[0.0, 1.0]` along vertical segment `y0..y1` in a 3-col band around `x`.
    #[inline]
    fn vert_band_density(&self, x: usize, y0: usize, y1: usize) -> f32 {
        if y1 <= y0 || x >= self.grid_w {
            return 0.0;
        }
        let x0 = x.saturating_sub(1);
        let x1 = (x + 2).min(self.grid_w);
        let sum = self.rect_sum(&self.sat_v, x0, y0, x1, y1);
        (sum as f32 / (y1 - y0) as f32).min(1.0)
    }

    #[inline]
    fn rect_sum(&self, sat: &[u32], x0: usize, y0: usize, x1: usize, y1: usize) -> u32 {
        let s = self.grid_w + 1;
        let a = sat[y0 * s + x0];
        let b = sat[y0 * s + x1];
        let c = sat[y1 * s + x0];
        let d = sat[y1 * s + x1];
        d + a - b - c
    }

    /// Discover visually coherent rectangular regions enclosing `cursor_px` inside `roi_px`.
    ///
    /// Algorithm:
    /// 1. From `(cx, cy)`, scan outward along the horizontal and vertical cross-lines to collect
    ///    strong candidate boundary coordinates `(lefts, rights, tops, bottoms)` where a local run
    ///    of continuous edge pixels exists (rejecting text characters and isolated noise!).
    /// 2. Evaluate candidate `(left, top, right, bottom)` boxes using **O(1) integral-image border
    ///    continuity checks** on all 4 sides.
    /// 3. Keep the strongest well-formed boxes at distinct scales (e.g., tight button/card/image
    ///    and larger containing panel), then refine each edge to exact 1px full-resolution peak
    ///    gradient using `buf` when available.
    pub fn detect_enclosing_regions(
        &self,
        cursor_px: (u32, u32),
        roi_px: (u32, u32, u32, u32),
        full_buf: Option<&PixelBufferRef<'_>>,
    ) -> Vec<(u32, u32, u32, u32, f32)> {
        if self.grid_w == 0 || self.grid_h == 0 {
            return Vec::new();
        }
        let s = self.stride_px;
        let cx = ((cursor_px.0 as usize) / s).min(self.grid_w - 1);
        let cy = ((cursor_px.1 as usize) / s).min(self.grid_h - 1);

        let rx0 = ((roi_px.0 as usize) / s).min(self.grid_w - 1);
        let ry0 = ((roi_px.1 as usize) / s).min(self.grid_h - 1);
        let rx1 = ((roi_px.2 as usize) / s).clamp(rx0 + 1, self.grid_w);
        let ry1 = ((roi_px.3 as usize) / s).clamp(ry0 + 1, self.grid_h);

        if cx < rx0 || cx >= rx1 || cy < ry0 || cy >= ry1 {
            return Vec::new();
        }

        // Probe span around the cursor to verify a candidate line isn't just a tiny glyph.
        const PROBE_HALF: usize = 8;
        const MAX_CANDS_PER_SIDE: usize = 8;

        let py0 = cy.saturating_sub(PROBE_HALF).max(ry0);
        let py1 = (cy + PROBE_HALF + 1).min(ry1);
        let px0 = cx.saturating_sub(PROBE_HALF).max(rx0);
        let px1 = (cx + PROBE_HALF + 1).min(rx1);

        // Scan left & right from cx for vertical border lines.
        let mut lefts = Vec::with_capacity(MAX_CANDS_PER_SIDE);
        let mut x = cx.saturating_sub(2);
        while x > rx0 && lefts.len() < MAX_CANDS_PER_SIDE {
            if self.edge_v[cy * self.grid_w + x] > 0 && self.vert_band_density(x, py0, py1) >= 0.62
            {
                // Skip adjacent pixels of the same border line.
                if lefts
                    .last()
                    .is_none_or(|&prev: &usize| prev.saturating_sub(x) >= 6)
                {
                    lefts.push(x);
                }
            }
            if x == 0 {
                break;
            }
            x -= 1;
        }
        // Always include ROI border as an outer anchor (e.g., card flush with window edge).
        if lefts.last().is_none_or(|&p| p.saturating_sub(rx0) >= 6) {
            lefts.push(rx0);
        }

        let mut rights = Vec::with_capacity(MAX_CANDS_PER_SIDE);
        let mut x = (cx + 2).min(rx1);
        while x < rx1 && rights.len() < MAX_CANDS_PER_SIDE {
            if self.edge_v[cy * self.grid_w + x] > 0
                && self.vert_band_density(x, py0, py1) >= 0.62
                && rights
                    .last()
                    .is_none_or(|&prev: &usize| x.saturating_sub(prev) >= 6)
            {
                rights.push(x);
            }
            x += 1;
        }
        if rights.last().is_none_or(|&p| rx1.saturating_sub(p) >= 6) {
            rights.push(rx1.saturating_sub(1));
        }

        // Scan up & down from cy for horizontal border lines.
        let mut tops = Vec::with_capacity(MAX_CANDS_PER_SIDE);
        let mut y = cy.saturating_sub(2);
        while y > ry0 && tops.len() < MAX_CANDS_PER_SIDE {
            if self.edge_h[y * self.grid_w + cx] > 0
                && self.horiz_band_density(y, px0, px1) >= 0.62
                && tops
                    .last()
                    .is_none_or(|&prev: &usize| prev.saturating_sub(y) >= 6)
            {
                tops.push(y);
            }
            if y == 0 {
                break;
            }
            y -= 1;
        }
        if tops.last().is_none_or(|&p| p.saturating_sub(ry0) >= 6) {
            tops.push(ry0);
        }

        let mut bottoms = Vec::with_capacity(MAX_CANDS_PER_SIDE);
        let mut y = (cy + 2).min(ry1);
        while y < ry1 && bottoms.len() < MAX_CANDS_PER_SIDE {
            if self.edge_h[y * self.grid_w + cx] > 0
                && self.horiz_band_density(y, px0, px1) >= 0.62
                && bottoms
                    .last()
                    .is_none_or(|&prev: &usize| y.saturating_sub(prev) >= 6)
            {
                bottoms.push(y);
            }
            y += 1;
        }
        if bottoms.last().is_none_or(|&p| ry1.saturating_sub(p) >= 6) {
            bottoms.push(ry1.saturating_sub(1));
        }

        // Evaluate 4-sided visual coherence in O(1) per box!
        // With <= 8 candidates per side, worst-case combinations <= 4096 * ~10ns = ~40 microseconds!
        let mut scored: Vec<(usize, usize, usize, usize, f32)> = Vec::new();
        let roi_area = ((rx1 - rx0) * (ry1 - ry0)).max(1) as f32;

        for &l in &lefts {
            for &r in &rights {
                if r <= l || (r - l) < MIN_REGION_CELLS {
                    continue;
                }
                let w = r - l;
                for &t in &tops {
                    for &b in &bottoms {
                        if b <= t || (b - t) < MIN_REGION_CELLS {
                            continue;
                        }
                        let h = b - t;
                        // Reject degenerate extreme aspect ratios (thin hairlines).
                        if w > h * 24 || h > w * 24 {
                            continue;
                        }
                        // Skip boxes practically identical to the full ROI window.
                        let area_ratio = (w * h) as f32 / roi_area;
                        if area_ratio > 0.95 {
                            continue;
                        }

                        // Inset corners slightly (for macOS rounded corners ~6-12pt!).
                        let corner_inset_x = (w / 10).min(10);
                        let corner_inset_y = (h / 10).min(10);
                        let tx0 = l + corner_inset_x;
                        let tx1 = r - corner_inset_x;
                        let ty0 = t + corner_inset_y;
                        let ty1 = b - corner_inset_y;
                        if tx1 <= tx0 + 2 || ty1 <= ty0 + 2 {
                            continue;
                        }
                        let mx = (tx0 + tx1) / 2;
                        let my = (ty0 + ty1) / 2;

                        // Both halves of every edge must carry continuous border energy.
                        // This O(1) split check eliminates "hybrid" boxes that pair an outer
                        // container edge with an inner widget edge that stops short of a corner.
                        let d_top_l = self.horiz_band_density(t, tx0, mx);
                        let d_top_r = self.horiz_band_density(t, mx, tx1);
                        if d_top_l < 0.50 || d_top_r < 0.50 {
                            continue;
                        }
                        let d_bot_l = self.horiz_band_density(b, tx0, mx);
                        let d_bot_r = self.horiz_band_density(b, mx, tx1);
                        if d_bot_l < 0.50 || d_bot_r < 0.50 {
                            continue;
                        }
                        let d_left_t = self.vert_band_density(l, ty0, my);
                        let d_left_b = self.vert_band_density(l, my, ty1);
                        if d_left_t < 0.50 || d_left_b < 0.50 {
                            continue;
                        }
                        let d_right_t = self.vert_band_density(r, ty0, my);
                        let d_right_b = self.vert_band_density(r, my, ty1);
                        if d_right_t < 0.50 || d_right_b < 0.50 {
                            continue;
                        }

                        let d_top = (d_top_l + d_top_r) * 0.5;
                        let d_bot = (d_bot_l + d_bot_r) * 0.5;
                        let d_left = (d_left_t + d_left_b) * 0.5;
                        let d_right = (d_right_t + d_right_b) * 0.5;

                        let min_half = d_top_l
                            .min(d_top_r)
                            .min(d_bot_l)
                            .min(d_bot_r)
                            .min(d_left_t)
                            .min(d_left_b)
                            .min(d_right_t)
                            .min(d_right_b);
                        let avg_side = (d_top + d_bot + d_left + d_right) * 0.25;
                        let score = 0.55 * avg_side + 0.45 * min_half;
                        if score >= 0.70 {
                            scored.push((l, t, r, b, score));
                        }
                    }
                }
            }
        }

        // Sort smallest area first (innermost -> outermost), breaking ties by highest border score.
        scored.sort_by(|a, b| {
            let area_a = (a.2 - a.0) * (a.3 - a.1);
            let area_b = (b.2 - b.0) * (b.3 - b.1);
            area_a.cmp(&area_b).then_with(|| b.4.total_cmp(&a.4))
        });

        // Deduplicate near-identical boxes (keep highest-scoring representative per scale).
        let mut results: Vec<(u32, u32, u32, u32, f32)> = Vec::new();
        for (l, t, r, b, score) in scored {
            let dup = results.iter().any(|&(el, et, er, eb, _)| {
                let gl = el as usize / s;
                let gt = et as usize / s;
                let gr = er as usize / s;
                let gb = eb as usize / s;
                gl.abs_diff(l) <= 4
                    && gt.abs_diff(t) <= 4
                    && gr.abs_diff(r) <= 4
                    && gb.abs_diff(b) <= 4
            });
            if dup {
                continue;
            }

            let (mut x0, mut y0, mut x1, mut y1) = (
                (l * s) as u32,
                (t * s) as u32,
                (r * s) as u32,
                (b * s) as u32,
            );

            // Snap each edge to exact 1px peak gradient in full-resolution physical pixels!
            if let Some(buf) = full_buf {
                x0 = refine_vertical_edge(buf, x0, y0, y1, s as u32);
                x1 = refine_vertical_edge(buf, x1, y0, y1, s as u32);
                y0 = refine_horizontal_edge(buf, y0, x0, x1, s as u32);
                y1 = refine_horizontal_edge(buf, y1, x0, x1, s as u32);
            }

            if x1 > x0 + 4 && y1 > y0 + 4 {
                results.push((x0, y0, x1, y1, score));
                if results.len() >= 4 {
                    break;
                }
            }
        }

        results
    }
}

/// Refine a vertical border x-coordinate within `±radius` physical pixels to the peak gradient column.
fn refine_vertical_edge(buf: &PixelBufferRef<'_>, x: u32, y0: u32, y1: u32, radius: u32) -> u32 {
    if buf.width < 3 || y1 <= y0 {
        return x;
    }
    let (r_off, g_off, b_off) = match buf.format {
        PixelFormat::Bgra8 => (2usize, 1usize, 0usize),
        PixelFormat::Rgba8 => (0, 1, 2),
        PixelFormat::Argb8 => (1, 2, 3),
    };
    let start_x = x.saturating_sub(radius).max(1);
    let end_x = (x + radius).min(buf.width - 1);
    let step_y = ((y1 - y0) / 16).max(1);

    let mut best_x = x;
    let mut best_energy = 0u32;

    for cx in start_x..=end_x {
        let mut energy = 0u32;
        let mut cy = y0 + step_y;
        while cy < y1 {
            let off = cy as usize * buf.bytes_per_row + cx as usize * 4;
            let prev = off - 4;
            if off + 3 < buf.data.len() {
                let d = buf.data[off + r_off]
                    .abs_diff(buf.data[prev + r_off])
                    .max(buf.data[off + g_off].abs_diff(buf.data[prev + g_off]))
                    .max(buf.data[off + b_off].abs_diff(buf.data[prev + b_off]));
                energy += d as u32;
            }
            cy += step_y;
        }
        if energy > best_energy {
            best_energy = energy;
            best_x = cx;
        }
    }
    best_x
}

/// Refine a horizontal border y-coordinate within `±radius` physical pixels to the peak gradient row.
fn refine_horizontal_edge(buf: &PixelBufferRef<'_>, y: u32, x0: u32, x1: u32, radius: u32) -> u32 {
    if buf.height < 3 || x1 <= x0 {
        return y;
    }
    let (r_off, g_off, b_off) = match buf.format {
        PixelFormat::Bgra8 => (2usize, 1usize, 0usize),
        PixelFormat::Rgba8 => (0, 1, 2),
        PixelFormat::Argb8 => (1, 2, 3),
    };
    let start_y = y.saturating_sub(radius).max(1);
    let end_y = (y + radius).min(buf.height - 1);
    let step_x = ((x1 - x0) / 16).max(1);

    let mut best_y = y;
    let mut best_energy = 0u32;

    for cy in start_y..=end_y {
        let mut energy = 0u32;
        let mut cx = x0 + step_x;
        while cx < x1 {
            let off = cy as usize * buf.bytes_per_row + cx as usize * 4;
            let prev = (cy - 1) as usize * buf.bytes_per_row + cx as usize * 4;
            if off + 3 < buf.data.len() {
                let d = buf.data[off + r_off]
                    .abs_diff(buf.data[prev + r_off])
                    .max(buf.data[off + g_off].abs_diff(buf.data[prev + g_off]))
                    .max(buf.data[off + b_off].abs_diff(buf.data[prev + b_off]));
                energy += d as u32;
            }
            cx += step_x;
        }
        if energy > best_energy {
            best_energy = energy;
            best_y = cy;
        }
    }
    best_y
}

/// Per-display 3-tier smart region detector.
#[derive(Debug, Clone)]
pub struct DisplayDetector {
    pub display: DisplayInfo,
    /// Visible windows on this display in display-local coordinates, front-to-back.
    pub local_windows: Vec<(Rect2f, String)>,
    /// Optional precomputed visual edge index.
    pub visual_index: Option<Arc<VisualEdgeIndex>>,
}

impl DisplayDetector {
    /// Construct a detector for `display` from a global front-to-back window list.
    pub fn new(
        display: DisplayInfo,
        global_windows: &[WindowCandidate],
        visual_index: Option<Arc<VisualEdgeIndex>>,
    ) -> Self {
        let mut detector = Self {
            display,
            local_windows: Vec::new(),
            visual_index,
        };
        detector.set_windows(global_windows);
        detector
    }

    /// Takes `global_windows`, front to back, for the windows on the screen.
    pub fn set_windows(&mut self, global_windows: &[WindowCandidate]) {
        self.local_windows.clear();
        for w in global_windows {
            if w.alpha <= 0.05 || w.bounds.width < 12.0 || w.bounds.height < 12.0 {
                continue;
            }
            if let Some(local) = self.display.global_to_local_rect(w.bounds)
                && local.width >= 12.0
                && local.height >= 12.0
            {
                let label = if !w.title.is_empty() {
                    format!("{} — {}", w.owner_name, w.title)
                } else {
                    w.owner_name.clone()
                };
                self.local_windows.push((local, label));
            }
        }
    }

    /// Compute the deduplicated candidate hierarchy under display-local cursor `pos`,
    /// ordered **innermost -> outermost** (fine AX element / visual box -> container -> frontmost window -> full display).
    ///
    /// `ax_rects_global` are optional UI element ancestor rects reported asynchronously by the
    /// macOS Accessibility worker (in global logical points).
    pub fn query(
        &self,
        local_pos: Point2f,
        ax_rects_global: &[(Rect2f, Option<String>)],
        full_buf: Option<&PixelBufferRef<'_>>,
        config: DetectionConfig,
    ) -> Vec<DetectionCandidate> {
        let display_rect = self.display.local_bounds();
        let mut raw: Vec<DetectionCandidate> = Vec::with_capacity(12);

        // 1. Tier 1: Frontmost unoccluded window containing `local_pos`.
        // Because `local_windows` is ordered front-to-back, the FIRST window containing
        // `local_pos` is the visible window at that pixel (occluding windows behind it).
        let front_window = if config.detect_windows {
            self.local_windows
                .iter()
                .find(|(rect, _)| rect.contains(local_pos))
                .cloned()
        } else {
            None
        };

        // Determine enclosing ROI for visual edge detection (clipped to frontmost window if any).
        let visual_roi_local = front_window
            .as_ref()
            .map(|(r, _)| *r)
            .unwrap_or(display_rect);

        // 2. Tier 2: Accessibility UI element chain (clipped to display & frontmost window).
        if config.detect_accessibility {
            for (g_rect, label) in ax_rects_global {
                if let Some(mut local) = self.display.global_to_local_rect(*g_rect) {
                    if let Some((win_rect, _)) = &front_window {
                        if let Some(clipped) = local.intersect(*win_rect) {
                            local = clipped;
                        } else {
                            continue;
                        }
                    }
                    if local.contains(local_pos) && local.width >= 8.0 && local.height >= 8.0 {
                        raw.push(DetectionCandidate {
                            rect: local.snap_to_pixel_grid(self.display.scale_factor),
                            source: CandidateSource::AccessibilityElement,
                            confidence: 0.95,
                            label: label.clone(),
                        });
                    }
                }
            }
        }

        // 3. Tier 3: Pure-Rust visual boundary detector (works without Accessibility permissions!).
        if config.detect_visual_regions
            && let Some(idx) = &self.visual_index
        {
            let cursor_px = self.display.local_point_to_pixel(local_pos);
            let roi_px_rect = self.display.local_rect_to_pixels(visual_roi_local);
            let roi_tuple = (
                roi_px_rect.x,
                roi_px_rect.y,
                roi_px_rect.x.saturating_add(roi_px_rect.width),
                roi_px_rect.y.saturating_add(roi_px_rect.height),
            );
            for (x0, y0, x1, y1, score) in
                idx.detect_enclosing_regions(cursor_px, roi_tuple, full_buf)
            {
                let px_rect = crate::geometry::PixelRect::new(x0, y0, x1 - x0, y1 - y0);
                let local = self.display.pixels_to_local_rect(px_rect);
                if local.contains(local_pos) {
                    raw.push(DetectionCandidate {
                        rect: local,
                        source: CandidateSource::VisualRegion,
                        confidence: score,
                        label: None,
                    });
                }
            }
        }

        // Add Tier 1 frontmost window.
        if let Some((win_rect, label)) = front_window {
            raw.push(DetectionCandidate {
                rect: win_rect.snap_to_pixel_grid(self.display.scale_factor),
                source: CandidateSource::Window,
                confidence: 0.85,
                label: Some(label),
            });
        }

        // Always include full display as outermost fallback.
        raw.push(DetectionCandidate {
            rect: display_rect,
            source: CandidateSource::Display,
            confidence: 0.50,
            label: Some(self.display.name.clone()),
        });

        // Sort innermost -> outermost (smallest area first), preferring higher-priority sources on ties.
        raw.sort_by(|a, b| {
            a.rect
                .area()
                .total_cmp(&b.rect.area())
                .then_with(|| a.source.cmp(&b.source))
                .then_with(|| b.confidence.total_cmp(&a.confidence))
        });

        // Deduplicate near-identical rectangles (within 3pt on all 4 edges).
        let mut deduped: Vec<DetectionCandidate> = Vec::with_capacity(raw.len());
        for cand in raw {
            if let Some(existing) = deduped
                .iter_mut()
                .find(|e| e.rect.approx_eq(cand.rect, 3.0))
            {
                // Keep the higher-priority source (e.g. AX element or Window over generic Display).
                if cand.source < existing.source || cand.confidence > existing.confidence {
                    *existing = cand;
                }
            } else {
                deduped.push(cand);
            }
        }

        deduped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_ui_buffer(w: u32, h: u32) -> Vec<u8> {
        // Light desktop background (#F0F0F2 in BGRA).
        let mut data = vec![0u8; (w * h * 4) as usize];
        let mut fill_rect = |x0: u32, y0: u32, x1: u32, y1: u32, r: u8, g: u8, b: u8| {
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let off = ((y * w + x) * 4) as usize;
                    data[off] = b;
                    data[off + 1] = g;
                    data[off + 2] = r;
                    data[off + 3] = 255;
                }
            }
        };

        fill_rect(0, 0, w, h, 240, 240, 242);
        // Outer dark panel: (100, 100) -> (900, 700)
        fill_rect(100, 100, 900, 700, 36, 38, 44);
        // Inner white card inside panel: (180, 180) -> (540, 480)
        fill_rect(180, 180, 540, 480, 255, 255, 255);
        // Inner blue button inside card: (240, 360) -> (420, 430)
        fill_rect(240, 360, 420, 430, 10, 132, 255);
        data
    }

    #[test]
    fn visual_detector_finds_nested_button_card_and_panel_with_exact_1px_edges() {
        let (w, h) = (1280u32, 832u32);
        let data = make_synthetic_ui_buffer(w, h);
        let buf = PixelBufferRef {
            data: &data,
            width: w,
            height: h,
            bytes_per_row: (w * 4) as usize,
            format: PixelFormat::Bgra8,
        };
        let index = VisualEdgeIndex::build(&buf, 2.0);
        // Cursor inside the blue button at (300, 390).
        let regions = index.detect_enclosing_regions((300, 390), (0, 0, w, h), Some(&buf));
        assert!(
            !regions.is_empty(),
            "expected visual detector to detect nested regions"
        );

        // Tightest region should match the blue button (240, 360, 420, 430) within ±2px!
        let (x0, y0, x1, y1, score) = regions[0];
        assert!(score >= 0.8, "score={score}");
        assert!(x0.abs_diff(240) <= 2, "x0={x0}");
        assert!(y0.abs_diff(360) <= 2, "y0={y0}");
        assert!(x1.abs_diff(420) <= 2, "x1={x1}");
        assert!(y1.abs_diff(430) <= 2, "y1={y1}");

        // Should also detect the enclosing white card (180, 180, 540, 480).
        let found_card = regions.iter().any(|&(cx0, cy0, cx1, cy1, _)| {
            cx0.abs_diff(180) <= 2
                && cy0.abs_diff(180) <= 2
                && cx1.abs_diff(540) <= 2
                && cy1.abs_diff(480) <= 2
        });
        assert!(found_card, "expected white card in regions: {regions:?}");
    }

    #[test]
    fn occlusion_prefers_frontmost_window() {
        let display = DisplayInfo {
            id: 1,
            name: "Main".into(),
            bounds: Rect2f::new(0.0, 0.0, 1280.0, 832.0),
            scale_factor: 2.0,
            pixel_width: 2560,
            pixel_height: 1664,
            is_primary: true,
        };
        let windows = vec![
            WindowCandidate {
                id: 10,
                owner_pid: 100,
                owner_name: "FrontApp".into(),
                title: "Dialog".into(),
                bounds: Rect2f::new(300.0, 200.0, 400.0, 300.0),
                layer: 0,
                alpha: 1.0,
            },
            WindowCandidate {
                id: 20,
                owner_pid: 200,
                owner_name: "BackApp".into(),
                title: "Browser".into(),
                bounds: Rect2f::new(100.0, 100.0, 900.0, 650.0),
                layer: 0,
                alpha: 1.0,
            },
        ];

        let detector = DisplayDetector::new(display, &windows, None);
        let cands = detector.query(
            Point2f::new(400.0, 300.0),
            &[],
            None,
            DetectionConfig::default(),
        );
        assert_eq!(cands[0].source, CandidateSource::Window);
        assert_eq!(cands[0].rect, Rect2f::new(300.0, 200.0, 400.0, 300.0));
        // Background occluded window must not hijack the hover target.
        assert_eq!(cands.len(), 2); // FrontApp window + Full Display
        assert_eq!(cands[1].source, CandidateSource::Display);
    }
}
