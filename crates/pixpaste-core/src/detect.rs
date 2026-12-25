//! 3-Tier Smart Auto-Selection Engine.
//!
//! Combines:
//! 1. **Tier 1 (Windows)**: Front-to-back window list with opaque occlusion checks & display clipping.
//! 2. **Tier 2 (Accessibility UI Elements)**: Asynchronous OS UI element ancestor chain (optional).
//! 3. **Tier 3 (Visual Edge / Boundary Detector)**: Pure-Rust edge bitmap
//!    detector that finds visually coherent rectangular cards, images, buttons, dialogs, and panels
//!    directly from captured pixels in ~1-2 ms with zero OS permissions required, snapped to exact
//!    full-resolution 1px edges.

use std::ops::RangeInclusive;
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

    /// Which of several nearly identical candidates stays, the lowest first. A window's frame
    /// is exact, and only with it is the window cut out.
    const fn merge_rank(self) -> u8 {
        match self {
            Self::Window => 0,
            Self::AccessibilityElement => 1,
            Self::VisualRegion => 2,
            Self::Display => 3,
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

/// Lines of bits, to count the ones in any stretch of a line.
#[derive(Debug, Clone, Default)]
struct BitLines {
    words: Vec<u64>,
    words_per_line: usize,
}

impl BitLines {
    fn new(lines: usize, bits_per_line: usize) -> Self {
        let words_per_line = bits_per_line.div_ceil(64);
        Self {
            words: vec![0; lines * words_per_line],
            words_per_line,
        }
    }

    fn line(&self, line: usize) -> &[u64] {
        &self.words[line * self.words_per_line..][..self.words_per_line]
    }

    #[inline]
    fn get(&self, line: usize, at: usize) -> bool {
        self.line(line)[at / 64] >> (at % 64) & 1 == 1
    }

    /// How many bits of `from..to`, which must not be empty, are set.
    #[inline]
    fn count(&self, line: usize, from: usize, to: usize) -> u32 {
        let last = to - 1;
        let words = &self.line(line)[from / 64..=last / 64];
        let head = u64::MAX << (from % 64);
        let tail = u64::MAX >> (63 - last % 64);
        match words {
            [only] => (only & head & tail).count_ones(),
            [first, middle @ .., last] => {
                let middle: u32 = middle.iter().map(|w| w.count_ones()).sum();
                (first & head).count_ones() + middle + (last & tail).count_ones()
            }
            [] => 0,
        }
    }
}

/// Where the color of a captured display changes, on a grid of every second pixel of a
/// Retina display.
///
/// One bit per cell and direction, each laid out along the edges it marks, so counting the
/// edge cells of a segment reads a few adjacent words. A 2940 x 1912 display takes 0.34 MiB,
/// held only while the capture overlay is open.
#[derive(Debug, Clone)]
pub struct VisualEdgeIndex {
    /// Downsampled grid dimensions.
    pub grid_w: usize,
    pub grid_h: usize,
    /// Downsample factor from full physical pixels (`2` for Retina, `1` for 1x displays).
    pub stride_px: usize,
    /// One line per row: the cells that differ from the one above (top and bottom borders).
    horizontal: BitLines,
    /// One line per column: the cells that differ from the one to the left (side borders).
    vertical: BitLines,
}

/// Minimum per-channel color difference to count as a meaningful visual boundary.
const EDGE_THRESHOLD: u8 = 14;
/// Minimum visual region size in grid cells (~24pt on 2x Retina).
const MIN_REGION_CELLS: usize = 16;

impl VisualEdgeIndex {
    /// Finds the edges in a raw pixel buffer.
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
                horizontal: BitLines::default(),
                vertical: BitLines::default(),
            };
        }

        let first = match buf.format {
            PixelFormat::Bgra8 | PixelFormat::Rgba8 => 0,
            PixelFormat::Argb8 => 1,
        };
        let mut horizontal = BitLines::new(grid_h, grid_w);
        let mut vertical = BitLines::new(grid_w, grid_h);
        let words = horizontal.words_per_line;
        // Up to 64 rows of the cells that differ from the one to the left, row by row; a
        // block of 64 x 64 is turned into 64 words of columns at once.
        let mut block = vec![0u64; words * 64];
        // The cells of this row and the last. Where the buffer ends early, both hold the
        // same cells, so no edge shows between them.
        let mut row = Planes::new(words);
        let mut above = row.clone();
        let mut left = row.clone();
        let mut cells = vec![[0u8; 4]; grid_w];
        for gy in 0..grid_h {
            std::mem::swap(&mut row, &mut above);
            let start = (gy * stride_px * buf.bytes_per_row).min(buf.data.len());
            let pixels = buf.data[start..].as_chunks::<4>().0;
            let read = gather(pixels, stride_px, &mut cells);
            row.fill(&cells[..read], first, &above);
            if gy > 0 {
                row.differing(&above, &mut horizontal.words[gy * words..][..words]);
            }
            left.fill_shifted(&row);
            let line = &mut block[gy % 64 * words..][..words];
            row.differing(&left, line);
            // Past the last cell read there is nothing to differ.
            if let Some((word, rest)) = line[read / 64..].split_first_mut() {
                *word &= (1 << (read % 64)) - 1;
                rest.fill(0);
            }
            if gy % 64 == 63 || gy == grid_h - 1 {
                block[(gy % 64 + 1) * words..].fill(0);
                for (at, columns) in vertical
                    .words
                    .chunks_mut(vertical.words_per_line * 64)
                    .enumerate()
                {
                    let mut square = std::array::from_fn(|y| block[y * words + at]);
                    transpose(&mut square);
                    let column = columns.chunks_mut(vertical.words_per_line);
                    for (column, word) in column.zip(square) {
                        column[gy / 64] = word;
                    }
                }
            }
        }

        Self {
            grid_w,
            grid_h,
            stride_px,
            horizontal,
            vertical,
        }
    }

    /// Bytes the index holds.
    pub fn memory_bytes(&self) -> usize {
        (self.horizontal.words.capacity() + self.vertical.words.capacity()) * size_of::<u64>()
    }

    /// Edge density in `[0.0, 1.0]` along horizontal segment `x0..x1` in a 3-row band around `y`.
    #[inline]
    fn horiz_band_density(&self, y: usize, x0: usize, x1: usize) -> f32 {
        band_density(&self.horizontal, self.grid_h, y, x0, x1)
    }

    /// Edge density in `[0.0, 1.0]` along vertical segment `y0..y1` in a 3-col band around `x`.
    #[inline]
    fn vert_band_density(&self, x: usize, y0: usize, y1: usize) -> f32 {
        band_density(&self.vertical, self.grid_w, x, y0, y1)
    }

    /// Discover visually coherent rectangular regions enclosing `cursor_px` inside `roi_px`.
    ///
    /// Algorithm:
    /// 1. From `(cx, cy)`, scan outward along the horizontal and vertical cross-lines to collect
    ///    strong candidate boundary coordinates `(lefts, rights, tops, bottoms)` where a local run
    ///    of continuous edge pixels exists (rejecting text characters and isolated noise!).
    /// 2. Evaluate candidate `(left, top, right, bottom)` boxes using **border continuity checks**
    ///    on all 4 sides, each a count of bits.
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
            if self.vertical.get(x, cy) && self.vert_band_density(x, py0, py1) >= 0.62 {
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
            if self.vertical.get(x, cy)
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
            if self.horizontal.get(y, cx)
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
            if self.horizontal.get(y, cx)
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

        // Evaluate 4-sided visual coherence.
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
                        // This split check eliminates "hybrid" boxes that pair an outer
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

            // A cell of the grid may begin outside the ROI, whose edges need not be on it.
            let x_in_roi = |x: u32| x.max(roi_px.0).min(roi_px.2);
            let y_in_roi = |y: u32| y.max(roi_px.1).min(roi_px.3);
            let (mut x0, mut y0, mut x1, mut y1) = (
                x_in_roi((l * s) as u32),
                y_in_roi((t * s) as u32),
                x_in_roi((r * s) as u32),
                y_in_roi((b * s) as u32),
            );

            // Snap each edge to exact 1px peak gradient in full-resolution physical pixels,
            // but not to one beyond the ROI: that is the window's shadow or another window.
            if let Some(buf) = full_buf {
                let radius = s as u32;
                let xs = |x: u32| x_in_roi(x.saturating_sub(radius))..=x_in_roi(x + radius);
                let ys = |y: u32| y_in_roi(y.saturating_sub(radius))..=y_in_roi(y + radius);
                x0 = refine_vertical_edge(buf, x0, y0, y1, xs(x0));
                x1 = refine_vertical_edge(buf, x1, y0, y1, xs(x1));
                y0 = refine_horizontal_edge(buf, y0, x0, x1, ys(y0));
                y1 = refine_horizontal_edge(buf, y1, x0, x1, ys(y1));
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

/// Copies every `stride`th pixel to `cells` and returns how many there were.
fn gather(pixels: &[[u8; 4]], stride: usize, cells: &mut [[u8; 4]]) -> usize {
    if stride == 1 {
        let read = pixels.len().min(cells.len());
        cells[..read].copy_from_slice(&pixels[..read]);
        return read;
    }
    let pairs = pixels.as_chunks::<2>().0;
    for (cell, pair) in cells.iter_mut().zip(pairs) {
        *cell = pair[0];
    }
    pairs.len().min(cells.len())
}

/// A row of cells, each color channel apart, in groups of 64.
///
/// The loops over it run on arrays of a fixed size and have no conditions, so the compiler
/// turns them into vector instructions, 16 cells at a time.
#[derive(Clone)]
struct Planes([Vec<[u8; 64]>; 3]);

impl Planes {
    fn new(groups: usize) -> Self {
        Self(std::array::from_fn(|_| vec![[0; 64]; groups]))
    }

    /// Takes the colors of `cells`, whose first channel is at `first`; the rest of the row
    /// is that of `above`.
    fn fill(&mut self, cells: &[[u8; 4]], first: usize, above: &Self) {
        let [r, g, b] = self.0.each_mut().map(|plane| plane.as_flattened_mut());
        let shift = first * 8;
        for (((r, g), b), cell) in r.iter_mut().zip(&mut *g).zip(&mut *b).zip(cells) {
            let [c0, c1, c2, _] = (u32::from_le_bytes(*cell) >> shift).to_le_bytes();
            (*r, *g, *b) = (c0, c1, c2);
        }
        for (plane, above) in [r, g, b].into_iter().zip(&above.0) {
            plane[cells.len()..].copy_from_slice(&above.as_flattened()[cells.len()..]);
        }
    }

    /// Takes the cells of `row`, each one place further right.
    fn fill_shifted(&mut self, row: &Self) {
        for (plane, row) in self.0.iter_mut().zip(&row.0) {
            let (plane, row) = (plane.as_flattened_mut(), row.as_flattened());
            plane[0] = row[0];
            plane[1..].copy_from_slice(&row[..row.len() - 1]);
        }
    }

    /// Sets the bits of `line` where a channel differs enough from the one in `other`.
    fn differing(&self, other: &Self, line: &mut [u64]) {
        let [r, g, b] = &self.0;
        let [other_r, other_g, other_b] = &other.0;
        let groups = r.iter().zip(g).zip(b);
        let others = other_r.iter().zip(other_g).zip(other_b);
        for ((word, ((r, g), b)), ((or, og), ob)) in line.iter_mut().zip(groups).zip(others) {
            let mut differs = [0u8; 64];
            for i in 0..64 {
                let most = r[i]
                    .abs_diff(or[i])
                    .max(g[i].abs_diff(og[i]))
                    .max(b[i].abs_diff(ob[i]));
                differs[i] = u8::from(most >= EDGE_THRESHOLD);
            }
            *word = 0;
            for (i, eight) in differs.as_chunks::<8>().0.iter().enumerate() {
                // Gathers the lowest bit of each byte in the top byte.
                let byte = u64::from_le_bytes(*eight).wrapping_mul(0x0102_0408_1020_4080) >> 56;
                *word |= byte << (i * 8);
            }
        }
    }
}

/// Turns rows of bits into columns: bit `x` of word `y` becomes bit `y` of word `x`.
fn transpose(square: &mut [u64; 64]) {
    let mut half = 32;
    let mut mask = u64::MAX >> 32;
    while half > 0 {
        for pair in square.chunks_exact_mut(half * 2) {
            let (low, high) = pair.split_at_mut(half);
            for (l, h) in low.iter_mut().zip(high) {
                let moved = ((*l >> half) ^ *h) & mask;
                *h ^= moved;
                *l ^= moved << half;
            }
        }
        half /= 2;
        mask ^= mask << half;
    }
}

/// The edge cells of `from..to` in `line` and the lines beside it, per cell of its length.
#[inline]
fn band_density(edges: &BitLines, lines: usize, line: usize, from: usize, to: usize) -> f32 {
    if to <= from || line >= lines {
        return 0.0;
    }
    let sum: u32 = (line.saturating_sub(1)..(line + 2).min(lines))
        .map(|l| edges.count(l, from, to))
        .sum();
    // At most 1.0: a border 2 px thick has an edge on either side.
    (sum as f32 / (to - from) as f32).min(1.0)
}

/// Refine a vertical border x-coordinate to the peak gradient column of those `within`.
fn refine_vertical_edge(
    buf: &PixelBufferRef<'_>,
    x: u32,
    y0: u32,
    y1: u32,
    within: RangeInclusive<u32>,
) -> u32 {
    if buf.width < 3 || y1 <= y0 {
        return x;
    }
    let (r_off, g_off, b_off) = match buf.format {
        PixelFormat::Bgra8 => (2usize, 1usize, 0usize),
        PixelFormat::Rgba8 => (0, 1, 2),
        PixelFormat::Argb8 => (1, 2, 3),
    };
    let start_x = (*within.start()).max(1);
    let end_x = (*within.end()).min(buf.width - 1);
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

/// Refine a horizontal border y-coordinate to the peak gradient row of those `within`.
fn refine_horizontal_edge(
    buf: &PixelBufferRef<'_>,
    y: u32,
    x0: u32,
    x1: u32,
    within: RangeInclusive<u32>,
) -> u32 {
    if buf.height < 3 || x1 <= x0 {
        return y;
    }
    let (r_off, g_off, b_off) = match buf.format {
        PixelFormat::Bgra8 => (2usize, 1usize, 0usize),
        PixelFormat::Rgba8 => (0, 1, 2),
        PixelFormat::Argb8 => (1, 2, 3),
    };
    let start_y = (*within.start()).max(1);
    let end_y = (*within.end()).min(buf.height - 1);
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

/// The frontmost of `windows` (front to back in global points) whose whole frame is `rect`, in
/// points of `display`, to the pixel. One that reaches over the display's edge is not.
pub fn window_framed_by(
    windows: &[WindowCandidate],
    display: &DisplayInfo,
    rect: Rect2f,
) -> Option<u32> {
    // Both are on the pixel grid, so they are the same or a whole pixel apart.
    let same = 0.25 / display.scale_factor.max(1.0);
    windows
        .iter()
        .find(|w| {
            w.bounds
                .translate(-display.bounds.x, -display.bounds.y)
                .snap_to_pixel_grid(display.scale_factor)
                .approx_eq(rect, same)
        })
        .map(|w| w.id)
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
        // On the edge of the display the pointer is over the last pixel.
        let pixel = 1.0 / self.display.scale_factor.max(1.0);
        let local_pos = Point2f::new(
            local_pos.x.min(display_rect.right() - pixel),
            local_pos.y.min(display_rect.bottom() - pixel),
        );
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

        // Of near-identical rectangles (within 3pt on all 4 edges) the best source stays; of
        // one source the surest, then the smallest.
        raw.sort_by(|a, b| {
            (a.source.merge_rank().cmp(&b.source.merge_rank()))
                .then_with(|| b.confidence.total_cmp(&a.confidence))
                .then_with(|| a.rect.area().total_cmp(&b.rect.area()))
        });
        let mut deduped: Vec<DetectionCandidate> = Vec::with_capacity(raw.len());
        for cand in raw {
            if !deduped.iter().any(|e| e.rect.approx_eq(cand.rect, 3.0)) {
                deduped.push(cand);
            }
        }

        // Innermost -> outermost (smallest area first).
        deduped.sort_by(|a, b| {
            (a.rect.area().total_cmp(&b.rect.area())).then_with(|| a.source.cmp(&b.source))
        });
        deduped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The index marks exactly the cells that the definition does, whatever the width, the
    /// order of the channels and the alpha, and also where the buffer ends early.
    #[test]
    fn the_index_marks_what_the_definition_says() {
        let mut seed = 7u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Around the threshold, so that both answers are common.
            100 + (seed >> 24) as u8 % 20
        };
        for (width, height, scale, missing) in [
            (70, 130, 1.0, 0),
            (129, 65, 1.0, 777),
            (641, 481, 2.0, 0),
            (650, 482, 2.0, 641 * 4 * 90),
        ] {
            let stride = width as usize * 4 + 12;
            let mut data: Vec<u8> = (0..stride * height as usize).map(|_| noise()).collect();
            data.truncate(data.len() - missing);
            for (format, color) in [
                (PixelFormat::Bgra8, 0..3),
                (PixelFormat::Rgba8, 0..3),
                (PixelFormat::Argb8, 1..4),
            ] {
                let buf = PixelBufferRef {
                    data: &data,
                    width,
                    height,
                    bytes_per_row: stride,
                    format,
                };
                let index = VisualEdgeIndex::build(&buf, scale);
                let step = index.stride_px;
                let cell = |x: usize, y: usize| {
                    let at = y * step * stride + x * step * 4;
                    data.get(at..at + 4)
                };
                let differ = |a: Option<&[u8]>, b: Option<&[u8]>| {
                    let (Some(a), Some(b)) = (a, b) else {
                        return false;
                    };
                    color.clone().any(|i| a[i].abs_diff(b[i]) >= EDGE_THRESHOLD)
                };
                for y in 0..index.grid_h {
                    for x in 0..index.grid_w {
                        let here = cell(x, y);
                        let above = y > 0 && differ(here, cell(x, y - 1));
                        let left = x > 0 && differ(here, cell(x - 1, y));
                        assert_eq!(index.horizontal.get(y, x), above, "{x}, {y} {format:?}");
                        assert_eq!(index.vertical.get(x, y), left, "{x}, {y} {format:?}");
                    }
                }
            }
        }
    }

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

    /// Every density is the plain count of changed cells, however the bits are packed.
    #[test]
    fn densities_count_the_changed_cells_of_every_segment() {
        // Wider and taller than a word of bits, at a row length with room to spare, and one
        // cut short.
        for (w, h, scale, missing) in [(150, 131, 1.0, 0), (650, 490, 2.0, 0), (70, 66, 1.0, 999)] {
            let bytes_per_row = (w * 4 + 12) as usize;
            let mut seed = 7u32;
            let data: Vec<u8> = (0..bytes_per_row * h as usize - missing)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // About half the neighbors differ by the threshold or more.
                    (seed >> 24) as u8 % 20
                })
                .collect();
            let buf = PixelBufferRef {
                data: &data,
                width: w,
                height: h,
                bytes_per_row,
                format: PixelFormat::Rgba8,
            };
            let index = VisualEdgeIndex::build(&buf, scale);
            let (cols, rows, s) = (index.grid_w, index.grid_h, index.stride_px);
            let changed = |x: usize, y: usize, from_x: usize, from_y: usize| {
                let at = |x: usize, y: usize| y * s * bytes_per_row + x * s * 4;
                (x, y) != (from_x, from_y)
                    && at(x, y) + 4 <= data.len()
                    && (0..3).any(|c| {
                        data[at(x, y) + c].abs_diff(data[at(from_x, from_y) + c]) >= EDGE_THRESHOLD
                    })
            };
            let share = |n: usize, of: usize| (n as f32 / of as f32).min(1.0);

            for (from, to) in [
                (0, 1),
                (0, 64),
                (3, 61),
                (63, 65),
                (1, 64),
                (5, rows.min(cols)),
            ] {
                for y in 0..rows {
                    let band = y.saturating_sub(1)..(y + 2).min(rows);
                    let n = band
                        .flat_map(|y| (from..to).map(move |x| (x, y)))
                        .filter(|&(x, y)| changed(x, y, x, y.saturating_sub(1)))
                        .count();
                    assert_eq!(index.horiz_band_density(y, from, to), share(n, to - from));
                }
                for x in 0..cols {
                    let band = x.saturating_sub(1)..(x + 2).min(cols);
                    let n = band
                        .flat_map(|x| (from..to).map(move |y| (x, y)))
                        .filter(|&(x, y)| changed(x, y, x.saturating_sub(1), y))
                        .count();
                    assert_eq!(index.vert_band_density(x, from, to), share(n, to - from));
                }
            }
        }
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
    fn detection_toggles_remove_only_their_own_sources() {
        let (pixel_width, pixel_height) = (1280u32, 832u32);
        let data = make_synthetic_ui_buffer(pixel_width, pixel_height);
        let buffer = PixelBufferRef {
            data: &data,
            width: pixel_width,
            height: pixel_height,
            bytes_per_row: (pixel_width * 4) as usize,
            format: PixelFormat::Bgra8,
        };
        let display = DisplayInfo {
            id: 1,
            name: "Main".into(),
            bounds: Rect2f::new(0.0, 0.0, 640.0, 416.0),
            scale_factor: 2.0,
            pixel_width,
            pixel_height,
            is_primary: true,
        };
        let windows = [WindowCandidate {
            id: 10,
            owner_pid: 100,
            owner_name: "App".into(),
            title: String::new(),
            bounds: Rect2f::new(50.0, 50.0, 400.0, 300.0),
            layer: 0,
            alpha: 1.0,
        }];
        let accessibility = [(Rect2f::new(130.0, 185.0, 30.0, 20.0), None)];
        let index = Arc::new(VisualEdgeIndex::build(&buffer, display.scale_factor));
        let detector = DisplayDetector::new(display, &windows, Some(index));
        let cursor = Point2f::new(150.0, 195.0);
        let query = |config| detector.query(cursor, &accessibility, Some(&buffer), config);
        let sources = |candidates: &[DetectionCandidate]| {
            candidates
                .iter()
                .map(|candidate| candidate.source)
                .collect::<Vec<_>>()
        };

        let all = query(DetectionConfig::default());
        assert!(sources(&all).contains(&CandidateSource::AccessibilityElement));
        assert!(sources(&all).contains(&CandidateSource::VisualRegion));
        assert!(sources(&all).contains(&CandidateSource::Window));
        assert!(sources(&all).contains(&CandidateSource::Display));
        for candidate in &all {
            assert!(candidate.rect.contains(cursor), "{candidate:?}");
            assert!(candidate.rect.left() >= 0.0 && candidate.rect.top() >= 0.0);
            assert!(candidate.rect.right() <= 640.0 && candidate.rect.bottom() <= 416.0);
        }

        let no_windows = query(DetectionConfig {
            detect_windows: false,
            ..DetectionConfig::default()
        });
        assert!(!sources(&no_windows).contains(&CandidateSource::Window));
        assert!(sources(&no_windows).contains(&CandidateSource::AccessibilityElement));
        assert!(sources(&no_windows).contains(&CandidateSource::VisualRegion));

        let no_accessibility = query(DetectionConfig {
            detect_accessibility: false,
            ..DetectionConfig::default()
        });
        assert!(!sources(&no_accessibility).contains(&CandidateSource::AccessibilityElement));
        assert!(sources(&no_accessibility).contains(&CandidateSource::Window));
        assert!(sources(&no_accessibility).contains(&CandidateSource::VisualRegion));

        let no_visuals = query(DetectionConfig {
            detect_visual_regions: false,
            ..DetectionConfig::default()
        });
        assert!(!sources(&no_visuals).contains(&CandidateSource::VisualRegion));
        assert!(sources(&no_visuals).contains(&CandidateSource::AccessibilityElement));
        assert!(sources(&no_visuals).contains(&CandidateSource::Window));

        let none = query(DetectionConfig {
            detect_windows: false,
            detect_accessibility: false,
            detect_visual_regions: false,
        });
        assert_eq!(sources(&none), [CandidateSource::Display]);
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
