//! CPU compositor that works directly on planar YUV.
//!
//! Y'CbCr is an affine transform of R'G'B', so scaling and alpha blending give
//! the same result in either space. Staying planar skips both color
//! conversions, which is what makes this path fast on machines without a GPU.

use std::ops::Range;

use rayon::prelude::*;

use crate::Yuv420;

mod exposure;

pub use exposure::Exposure;

/// A mutable 8-bit planar YUV 4:2:0 picture to composite into.
pub struct Yuv420Mut<'a> {
    pub width: u32,
    pub height: u32,
    pub planes: [&'a mut [u8]; 3],
    pub strides: [u32; 3],
}

/// A rectangle in canvas pixels; it may extend past the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Converts an 8-bit R'G'B' color to BT.709 limited-range Y'CbCr.
pub fn rgb_to_yuv709(rgb: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let cb = (b - y) / 1.8556;
    let cr = (r - y) / 1.5748;
    let q = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    [
        q(16.0 + 219.0 * y),
        q(128.0 + 224.0 * cb),
        q(128.0 + 224.0 * cr),
    ]
}

/// Fills the whole canvas with one Y'CbCr color.
pub fn clear(dst: &mut Yuv420Mut<'_>, color: [u8; 3]) {
    for (plane, value) in dst.planes.iter_mut().zip(color) {
        plane
            .par_chunks_mut(64 * 1024)
            .for_each(|chunk| chunk.fill(value));
    }
}

/// Below this many pixels of work, one thread does all of it: waking the
/// others would cost more than they save.
const PARALLEL_WORK: usize = 1 << 15;

/// How many pixels of [`draw`]'s integer work one pixel sampled through a
/// turn in f32 costs, roughly.
const TURNED: usize = 8;

/// Calls `f` on chunks `range` of `data`, `size` long, each with its index
/// from `range.start` and a scratch value made by `init`. The chunks are
/// spread over threads when there are several and `work`, a rough count of
/// pixels per chunk, adds up to enough.
fn each_chunk<T, S, F>(
    data: &mut [T],
    size: usize,
    range: Range<usize>,
    work: usize,
    init: impl Fn() -> S + Sync + Send,
    f: F,
) where
    T: Send,
    F: Fn(&mut S, usize, &mut [T]) + Sync + Send,
{
    let total = range.len().saturating_mul(work);
    if total < PARALLEL_WORK || rayon::current_num_threads() == 1 {
        let mut scratch = init();
        data.chunks_mut(size)
            .take(range.end)
            .skip(range.start)
            .enumerate()
            .for_each(|(i, chunk)| f(&mut scratch, i, chunk));
    } else {
        data.par_chunks_mut(size)
            .take(range.end)
            .skip(range.start)
            .enumerate()
            .with_min_len(PARALLEL_WORK.div_ceil(work.max(1)) / 4 + 1)
            .for_each_init(init, |scratch, (i, chunk)| f(scratch, i, chunk));
    }
}

/// `v.round() as u8`, without the call to `roundf` that `round` costs on
/// x86-64 without SSE 4.1. Exact for every `f32`, NaN and infinities too.
#[inline]
fn round_u8(v: f32) -> u8 {
    // Toward zero, saturating: 0 for NaN and negatives.
    let whole = v as u32;
    // Exact: `whole` is 0 or at least half of `v` (Sterbenz).
    let half_up = (v - whole as f32 >= 0.5) as u32;
    (whole.min(255) + half_up).min(255) as u8
}

/// Draws `layer` stretched over `rect` (bilinear filtering), blended over what
/// the canvas already holds with `opacity` and the layer's own alpha, if any.
/// Pixels at the edges of `rect` that it only partly covers are blended by
/// how much of them it covers, so a picture moves smoothly by fractions of
/// a pixel.
pub fn draw(dst: &mut Yuv420Mut<'_>, layer: &Yuv420<'_>, rect: Rect, opacity: f32) {
    let alpha = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    if alpha == 0 {
        return;
    }
    // Chroma planes are half size, so they need the alpha at half size too.
    let chroma_alpha = layer.alpha.map(|(plane, stride)| {
        halve(
            plane,
            stride as usize,
            layer.width as usize,
            layer.height as usize,
        )
    });
    for plane in 0..3 {
        let chroma = plane > 0;
        let size = |w: u32, h: u32| {
            if chroma {
                (w.div_ceil(2), h.div_ceil(2))
            } else {
                (w, h)
            }
        };
        let (dw, dh) = size(dst.width, dst.height);
        let (sw, sh) = size(layer.width, layer.height);
        let (sw, sh) = (sw as usize, sh as usize);
        let shrink = if chroma { 0.5 } else { 1.0 };
        let mask = match (&layer.alpha, &chroma_alpha) {
            (Some(_), Some(half)) if chroma => Some(Source {
                data: half,
                stride: sw,
                width: sw,
                height: sh,
            }),
            (Some((plane, stride)), _) => Some(Source {
                data: plane,
                stride: *stride as usize,
                width: sw,
                height: sh,
            }),
            _ => None,
        };
        draw_plane(
            Plane {
                data: &mut *dst.planes[plane],
                stride: dst.strides[plane] as usize,
                width: dw as usize,
                height: dh as usize,
            },
            Source {
                data: layer.planes[plane],
                stride: layer.strides[plane] as usize,
                width: sw,
                height: sh,
            },
            mask,
            Rect {
                x: rect.x * shrink,
                y: rect.y * shrink,
                width: rect.width * shrink,
                height: rect.height * shrink,
            },
            alpha,
        );
    }
}

/// Averages each 2×2 block of a plane into one sample, rows unpadded.
fn halve(plane: &[u8], stride: usize, width: usize, height: usize) -> Vec<u8> {
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    if half_width == 0 || half_height == 0 {
        return Vec::new();
    }
    let mut out = vec![0; half_width * half_height];
    for (row, out) in out.chunks_exact_mut(half_width).enumerate() {
        let (upper, lower) = (row * 2, (row * 2 + 1).min(height - 1));
        let upper = &plane[upper * stride..][..width];
        let lower = &plane[lower * stride..][..width];
        let pairs = upper
            .as_chunks::<2>()
            .0
            .iter()
            .zip(lower.as_chunks::<2>().0);
        for (out, (a, b)) in out.iter_mut().zip(pairs) {
            let sum = a[0] as u16 + a[1] as u16 + b[0] as u16 + b[1] as u16;
            *out = ((sum + 2) / 4) as u8;
        }
        // An odd last column pairs with itself.
        if width % 2 == 1 {
            let sum = 2 * (upper[width - 1] as u16 + lower[width - 1] as u16);
            out[half_width - 1] = ((sum + 2) / 4) as u8;
        }
    }
    out
}

struct Plane<'a> {
    data: &'a mut [u8],
    stride: usize,
    width: usize,
    height: usize,
}

struct Source<'a> {
    data: &'a [u8],
    stride: usize,
    width: usize,
    height: usize,
}

/// For each destination coordinate in `start..end`: the first of the two
/// source samples to blend and the 8-bit weight of the second.
fn taps(start: usize, end: usize, origin: f32, extent: f32, source: usize) -> Vec<(u32, u32)> {
    let step = source as f32 / extent;
    (start..end)
        .map(|d| {
            let s = ((d as f32 + 0.5 - origin) * step - 0.5).clamp(0.0, (source - 1) as f32);
            let i = (s as usize).min(source - 2);
            (i as u32, ((s - i as f32) * 256.0).round() as u32)
        })
        .collect()
}

/// The horizontal half of bilinear filtering along one destination row.
///
/// A sample blends four source pixels with weights `(256 - wx, wx)` across
/// and `(256 - wy, wy)` down, all in exact integers, then rounds once:
/// `(Σ p·wx·wy + 2¹⁵) >> 16`. The sum does not depend on the order it is
/// added in, so blending the two rows first (once per source column) and
/// then across gives the same bytes as blending across first.
struct Filter {
    /// The taps, with columns counted from `first`.
    taps: Vec<(u32, u32)>,
    first: usize,
    /// One past the last column any tap reads.
    end: usize,
    /// Every tap lands on a whole pixel, the next one along each time:
    /// the row is a plain run of source pixels from `first`.
    whole: bool,
}

impl Filter {
    fn new(taps: &[(u32, u32)]) -> Self {
        let first = taps.iter().map(|&(i, _)| i as usize).min().unwrap_or(0);
        let end = taps.iter().map(|&(i, _)| i as usize + 2).max().unwrap_or(0);
        // The pixel a tap lands on when its weight is 0 or 256.
        let pixel = |(i, w): (u32, u32)| match w {
            0 => Some(i as usize),
            256 => Some(i as usize + 1),
            _ => None,
        };
        let start = taps.first().and_then(|&tap| pixel(tap));
        let whole = start.is_some_and(|start| {
            taps.iter()
                .enumerate()
                .all(|(n, &tap)| pixel(tap) == Some(start + n))
        });
        Filter {
            taps: taps.iter().map(|&(i, w)| (i - first as u32, w)).collect(),
            first: start.filter(|_| whole).unwrap_or(first),
            end,
            whole,
        }
    }

    /// The filtered row between source rows `upper` and `lower`, which
    /// `wy` weighs: borrowed from the source when no filtering is needed,
    /// else written to `out`.
    fn row<'a>(
        &self,
        upper: &'a [u8],
        lower: &'a [u8],
        wy: u32,
        blended: &mut Vec<u16>,
        out: &'a mut Vec<u8>,
    ) -> &'a [u8] {
        let n = self.taps.len();
        if self.whole && (wy == 0 || wy == 256) {
            let line = if wy == 0 { upper } else { lower };
            return &line[self.first..][..n];
        }
        out.resize(n, 0);
        self.fill(upper, lower, wy, blended, out);
        out
    }

    /// Writes the filtered row between `upper` and `lower` to `out`.
    fn fill(&self, upper: &[u8], lower: &[u8], wy: u32, blended: &mut Vec<u16>, out: &mut [u8]) {
        let (first, n) = (self.first, self.taps.len());
        let line = match wy {
            0 => Some(upper),
            256 => Some(lower),
            _ => None,
        };
        match (line, self.whole) {
            (Some(line), true) => out.copy_from_slice(&line[first..][..n]),
            // One row: (a·256 + 2¹⁵) >> 16 is (a + 128) >> 8.
            (Some(line), false) => {
                let line = &line[first..self.end];
                for (out, &(i, wx)) in out.iter_mut().zip(&self.taps) {
                    let pair = &line[i as usize..][..2];
                    let a = pair[0] as u32 * (256 - wx) + pair[1] as u32 * wx;
                    *out = ((a + 128) >> 8) as u8;
                }
            }
            // Whole columns: down only, with the same rounding.
            (None, true) => {
                let (upper, lower) = (&upper[first..][..n], &lower[first..][..n]);
                let (wu, wl) = (256 - wy as u16, wy as u16);
                for ((out, &u), &l) in out.iter_mut().zip(upper).zip(lower) {
                    let a = u as u16 * wu + l as u16 * wl;
                    *out = ((a as u32 + 128) >> 8) as u8;
                }
            }
            (None, false) => {
                // At most 255·256, which fits 16 bits.
                let (wu, wl) = (256 - wy as u16, wy as u16);
                let (upper, lower) = (&upper[first..self.end], &lower[first..self.end]);
                blended.clear();
                blended.extend(
                    upper
                        .iter()
                        .zip(lower)
                        .map(|(&u, &l)| u as u16 * wu + l as u16 * wl),
                );
                for (out, &(i, wx)) in out.iter_mut().zip(&self.taps) {
                    let pair = &blended[i as usize..][..2];
                    let a = pair[0] as u32 * (256 - wx) + pair[1] as u32 * wx;
                    *out = ((a + (1 << 15)) >> 16) as u8;
                }
            }
        }
    }
}

/// Per-thread buffers for [`draw_plane`].
#[derive(Default)]
struct RowScratch {
    blended: Vec<u16>,
    value: Vec<u8>,
    mask: Vec<u8>,
}

/// `value` blended over `old` by `weight`, of 256.
#[inline]
fn over(old: u8, value: u8, weight: u16) -> u8 {
    // Weights add up to 256, so the sum stays below 2¹⁶.
    ((value as u16 * weight + old as u16 * (256 - weight) + 128) >> 8) as u8
}

/// `plane` with its column or row doubled where it has only one, rows
/// unpadded: bilinear filtering blends two samples along each axis, and
/// two alike give that one back.
fn doubled(plane: &Source<'_>) -> Vec<u8> {
    let (width, height) = (plane.width.max(2), plane.height.max(2));
    (0..height)
        .flat_map(|y| {
            let row = &plane.data[y.min(plane.height - 1) * plane.stride..][..plane.width];
            (0..width).map(move |x| row[x.min(plane.width - 1)])
        })
        .collect()
}

fn draw_plane(dst: Plane<'_>, src: Source<'_>, mask: Option<Source<'_>>, rect: Rect, alpha: u32) {
    if src.width == 0 || src.height == 0 || !(rect.width > 0.0 && rect.height > 0.0) {
        return;
    }
    let (w, h) = (dst.width as f32, dst.height as f32);
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    // Every pixel the rect touches. Those at its edges may be only partly
    // covered: they are blended by how much is, so that the picture moves
    // smoothly by fractions of a pixel.
    let x0 = rect.x.floor().clamp(0.0, w) as usize;
    let x1 = right.ceil().clamp(0.0, w) as usize;
    let y0 = rect.y.floor().clamp(0.0, h) as usize;
    let y1 = bottom.ceil().clamp(0.0, h) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let n = x1 - x0;

    // Same size on whole pixels and fully opaque: nothing to filter or blend.
    let aligned = |position: f32, extent: f32, source: usize| {
        position.fract() == 0.0 && extent == source as f32
    };
    if alpha == 256
        && mask.is_none()
        && aligned(rect.x, rect.width, src.width)
        && aligned(rect.y, rect.height, src.height)
    {
        let (left, top) = (rect.x as isize, rect.y as isize);
        let sx = (x0 as isize - left) as usize;
        each_chunk(
            dst.data,
            dst.stride,
            y0..y1,
            n,
            || (),
            |_, row, out| {
                let sy = ((y0 + row) as isize - top) as usize;
                out[x0..x1].copy_from_slice(&src.data[sy * src.stride + sx..][..n]);
            },
        );
        return;
    }

    // A plane one sample across or down, like the chroma of a picture two
    // pixels wide, is drawn as two samples alike, so it shows as the
    // others do.
    let (doubled_src, doubled_mask);
    let (src, mask) = match src.width < 2 || src.height < 2 {
        false => (src, mask),
        true => {
            doubled_src = doubled(&src);
            doubled_mask = mask.as_ref().map(doubled);
            let (width, height) = (src.width.max(2), src.height.max(2));
            let source = |data| Source {
                data,
                stride: width,
                width,
                height,
            };
            (source(&doubled_src), doubled_mask.as_deref().map(source))
        }
    };
    let xs = Filter::new(&taps(x0, x1, rect.x, rect.width, src.width));
    let ys = taps(y0, y1, rect.y, rect.height, src.height);
    // How much of pixel `at` along an axis the rect covers from `start` to `end`.
    let covered = |at: usize, start: f32, end: f32| {
        (end.min(at as f32 + 1.0) - start.max(at as f32)).clamp(0.0, 1.0)
    };
    let ends = [covered(x0, rect.x, right), covered(x1 - 1, rect.x, right)];
    // The weights, of 256, a row covered `share` down is drawn with: in
    // the middle, and at the first and last pixels. Whole pixels have
    // `alpha` itself.
    let weights = |share: f32| {
        let weight = |share: f32| (alpha as f32 * share).round() as u16;
        (weight(share), ends.map(|end| weight(share * end)))
    };
    let (first, inner, last) = (
        weights(covered(y0, rect.y, bottom)),
        weights(1.0),
        weights(covered(y1 - 1, rect.y, bottom)),
    );
    // The two source rows a destination row blends, for the picture and its mask.
    fn pair<'a>(plane: &Source<'a>, row: usize) -> (&'a [u8], &'a [u8]) {
        (
            &plane.data[row * plane.stride..][..plane.width],
            &plane.data[(row + 1) * plane.stride..][..plane.width],
        )
    }
    each_chunk(
        dst.data,
        dst.stride,
        y0..y1,
        n,
        RowScratch::default,
        |scratch, row, out| {
            let out = &mut out[x0..x1];
            let (sy, wy) = ys[row];
            let (upper, lower) = pair(&src, sy as usize);
            let RowScratch {
                blended,
                value,
                mask: shown,
            } = scratch;
            let (middle, sides) = match row {
                0 => first,
                _ if y0 + row + 1 == y1 => last,
                _ => inner,
            };
            // The whole row is drawn with the middle's weight, then its
            // first and last pixels again from what they held, when theirs
            // differs. A row of one pixel has it at both ends, alike.
            let old = [out[0], out[n - 1]];
            let again = sides != [middle; 2];
            match &mask {
                None if middle == 256 => {
                    xs.fill(upper, lower, wy, blended, out);
                    if again {
                        let first = over(old[0], out[0], sides[0]);
                        let last = over(old[1], out[n - 1], sides[1]);
                        (out[0], out[n - 1]) = (first, last);
                    }
                }
                None => {
                    let value = xs.row(upper, lower, wy, blended, value);
                    for (out, &v) in out.iter_mut().zip(value) {
                        *out = over(*out, v, middle);
                    }
                    if again {
                        out[0] = over(old[0], value[0], sides[0]);
                        out[n - 1] = over(old[1], value[n - 1], sides[1]);
                    }
                }
                Some(mask) => {
                    let value = xs.row(upper, lower, wy, blended, value);
                    let (top, bottom) = pair(mask, sy as usize);
                    let shown = xs.row(top, bottom, wy, blended, shown);
                    // At most 256; at 256 this is `v` itself.
                    let weigh = |m: u8, weight: u16| (m as u16 * weight + 127) / 255;
                    for ((out, &v), &m) in out.iter_mut().zip(value).zip(shown) {
                        *out = over(*out, v, weigh(m, middle));
                    }
                    if again {
                        out[0] = over(old[0], value[0], weigh(shown[0], sides[0]));
                        out[n - 1] = over(old[1], value[n - 1], weigh(shown[n - 1], sides[1]));
                    }
                }
            }
        },
    );
}

/// A rectangle turned about its center, in the pixels of one plane.
#[derive(Clone, Copy)]
struct Turn {
    center: [f32; 2],
    /// Half the width and height before turning.
    half: [f32; 2],
    cos: f32,
    sin: f32,
}

impl Turn {
    fn new(rect: Rect, angle: f32, shrink: f32) -> Turn {
        Turn {
            center: [
                (rect.x + rect.width / 2.0) * shrink,
                (rect.y + rect.height / 2.0) * shrink,
            ],
            half: [rect.width / 2.0 * shrink, rect.height / 2.0 * shrink],
            cos: angle.cos(),
            sin: angle.sin(),
        }
    }

    /// Rows and columns the turned rectangle touches, within `width`×`height`.
    fn bounds(&self, width: usize, height: usize) -> (Range<usize>, Range<usize>) {
        let (c, s) = (self.cos.abs(), self.sin.abs());
        let reach = [
            self.half[0] * c + self.half[1] * s + 1.0,
            self.half[0] * s + self.half[1] * c + 1.0,
        ];
        let span = |axis: usize, size: usize| {
            let from = (self.center[axis] - reach[axis])
                .floor()
                .clamp(0.0, size as f32) as usize;
            let to = (self.center[axis] + reach[axis])
                .ceil()
                .clamp(0.0, size as f32) as usize;
            from..to.max(from)
        };
        (span(0, width), span(1, height))
    }

    /// The columns of row `y` that the turned rectangle touches, from
    /// `columns`: where the row crosses both pairs of its edges.
    fn row_span(&self, y: usize, columns: &Range<usize>) -> Range<usize> {
        let dy = y as f32 + 0.5 - self.center[1];
        let (mut low, mut high) = (f32::NEG_INFINITY, f32::INFINITY);
        // |dx·a + b| stays within `limit` for dx between two bounds.
        let mut within = |a: f32, b: f32, limit: f32| {
            if a.abs() > 1e-6 {
                let (p, q) = ((-limit - b) / a, (limit - b) / a);
                low = low.max(p.min(q));
                high = high.min(p.max(q));
            } else if b.abs() > limit {
                high = f32::NEG_INFINITY;
            }
        };
        within(self.cos, dy * self.sin, self.half[0] + 0.5);
        within(-self.sin, dy * self.cos, self.half[1] + 0.5);
        if low > high {
            return columns.start..columns.start;
        }
        let x = |dx: f32| (self.center[0] + dx - 0.5).clamp(-1.0, columns.end as f32 + 1.0);
        let from = (x(low).floor().max(0.0) as usize).max(columns.start);
        let to = ((x(high).ceil() + 1.0).max(0.0) as usize).min(columns.end);
        from..to.max(from)
    }

    /// The part of [`Turn::local`] that only depends on the row.
    fn row(&self, y: usize) -> [f32; 2] {
        // Canvas coordinates fit u32, which converts faster and the same.
        let dy = y as u32 as f32 + 0.5 - self.center[1];
        [dy * self.sin, dy * self.cos]
    }

    /// The point of the unturned rectangle that lands on the center of
    /// pixel `x` of the row [`Turn::row`] describes, measured from its
    /// top-left corner, and how much of that pixel the rectangle covers.
    #[inline]
    fn local(&self, x: usize, row: [f32; 2]) -> ([f32; 2], f32) {
        let dx = x as u32 as f32 + 0.5 - self.center[0];
        // Turning back: clockwise on screen is counterclockwise undone.
        let u = dx * self.cos + row[0];
        let v = -dx * self.sin + row[1];
        // Distance to the nearest edge along each axis gives a one-pixel
        // soft edge, which keeps turned edges from looking jagged.
        let cover = (self.half[0] - u.abs() + 0.5).clamp(0.0, 1.0)
            * (self.half[1] - v.abs() + 0.5).clamp(0.0, 1.0);
        ([u + self.half[0], v + self.half[1]], cover)
    }
}

impl Turn {
    /// Calls `put` with each column of row `y`, of `width`, that the
    /// rectangle covers and how much of it the picture behind `mask`
    /// covers, its points scaled by `step` into the mask.
    #[inline]
    fn silhouette(
        &self,
        y: usize,
        width: usize,
        step: [f32; 2],
        mask: Option<&Source<'_>>,
        mut put: impl FnMut(usize, f32),
    ) {
        let grid = mask.map(|mask| Grid::new(mask.width, mask.height));
        let at_row = self.row(y);
        let span = self.row_span(y, &(0..width));
        // Side by side, like `draw_rotated`.
        for x in span.clone().step_by(LANES) {
            let count = LANES.min(span.end - x);
            let mut cover = [0f32; LANES];
            let mut points = [[0f32; 2]; LANES];
            for (lane, (cover, point)) in cover.iter_mut().zip(&mut points).enumerate() {
                let (at, c) = self.local(x + lane, at_row);
                *cover = c;
                *point = [at[0] * step[0], at[1] * step[1]];
            }
            let ink = match (mask, &grid) {
                (Some(mask), Some(grid)) => {
                    let shown = Points::new(grid, &points).sample(mask, count);
                    std::array::from_fn(|l| cover[l] * (shown[l] / 255.0))
                }
                // Times 1, which changes nothing.
                _ => cover,
            };
            for lane in 0..count {
                if cover[lane] > 0.0 {
                    put(x + lane, ink[lane]);
                }
            }
        }
    }
}

/// Where a bilinear sample falls in a plane of a given size: the four
/// pixels and how far between them. Planes of the same size share it.
struct Point {
    rows: [usize; 2],
    columns: [usize; 2],
    fraction: [f32; 2],
}

/// The limits of a `width`×`height` plane that [`Point::new`] needs,
/// worked out once per plane.
#[derive(Clone, Copy)]
struct Grid {
    last: [f32; 2],
    edge: [u32; 2],
    start: [u32; 2],
}

impl Grid {
    fn new(width: usize, height: usize) -> Grid {
        // Planes are at most u32::MAX wide, so u32 holds every coordinate;
        // converting it to and from f32 is one instruction, unlike usize,
        // and gives the same values.
        Grid {
            last: [(width - 1) as f32, (height - 1) as f32],
            edge: [(width - 1) as u32, (height - 1) as u32],
            // A plane one pixel wide or tall has no neighbour to blend with.
            start: [
                width.saturating_sub(2) as u32,
                height.saturating_sub(2) as u32,
            ],
        }
    }
}

impl Point {
    /// At `at`, in source pixels from the top-left corner of a plane
    /// (pixel centers sit at `n + 0.5`).
    #[inline]
    fn new(grid: &Grid, at: [f32; 2]) -> Point {
        let x = (at[0] - 0.5).clamp(0.0, grid.last[0]);
        let y = (at[1] - 0.5).clamp(0.0, grid.last[1]);
        let (i, j) = ((x as u32).min(grid.start[0]), (y as u32).min(grid.start[1]));
        let (right, below) = ((i + 1).min(grid.edge[0]), (j + 1).min(grid.edge[1]));
        Point {
            rows: [j as usize, below as usize],
            columns: [i as usize, right as usize],
            fraction: [x - i as f32, y - j as f32],
        }
    }
}

/// Pixels handled side by side by [`draw_rotated`].
const LANES: usize = 8;

/// [`Point`]s for [`LANES`] samples at once, field by field.
struct Points {
    rows: [[usize; 2]; LANES],
    columns: [[usize; 2]; LANES],
    fraction: [[f32; LANES]; 2],
}

impl Points {
    #[inline(always)]
    fn new(grid: &Grid, at: &[[f32; 2]; LANES]) -> Points {
        let points: [Point; LANES] = std::array::from_fn(|l| Point::new(grid, at[l]));
        Points {
            rows: std::array::from_fn(|l| points[l].rows),
            columns: std::array::from_fn(|l| points[l].columns),
            fraction: [
                std::array::from_fn(|l| points[l].fraction[0]),
                std::array::from_fn(|l| points[l].fraction[1]),
            ],
        }
    }

    /// [`Point::sample`] for the first `count` lanes; the rest are 0.
    #[inline(always)]
    fn sample(&self, src: &Source<'_>, count: usize) -> [f32; LANES] {
        let mut corners = [[0f32; LANES]; 4];
        for l in 0..count {
            let [i, right] = self.columns[l];
            for (k, &row) in self.rows[l].iter().enumerate() {
                let row = &src.data[row * src.stride..];
                corners[2 * k][l] = row[i] as f32;
                corners[2 * k + 1][l] = row[right] as f32;
            }
        }
        let [a, b, c, d] = corners;
        let [fx, fy] = self.fraction;
        std::array::from_fn(|l| {
            let upper = a[l] + (b[l] - a[l]) * fx[l];
            let lower = c[l] + (d[l] - c[l]) * fx[l];
            upper + (lower - upper) * fy[l]
        })
    }
}

/// Draws `layer` stretched over `rect`, then turned `angle` radians
/// clockwise about the rectangle's center, blended like [`draw`].
///
/// Each canvas pixel looks up the point of the layer that lands on it, so
/// this is slower than [`draw`]; use that one when there is no turn.
pub fn draw_rotated(
    dst: &mut Yuv420Mut<'_>,
    layer: &Yuv420<'_>,
    rect: Rect,
    angle: f32,
    opacity: f32,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || layer.width == 0 || layer.height == 0 {
        return;
    }
    let chroma_alpha = layer.alpha.map(|(plane, stride)| {
        halve(
            plane,
            stride as usize,
            layer.width as usize,
            layer.height as usize,
        )
    });
    for plane in 0..3 {
        let chroma = plane > 0;
        let size = |w: u32, h: u32| match chroma {
            true => (w.div_ceil(2) as usize, h.div_ceil(2) as usize),
            false => (w as usize, h as usize),
        };
        let (dw, dh) = size(dst.width, dst.height);
        let (sw, sh) = size(layer.width, layer.height);
        let src = Source {
            data: layer.planes[plane],
            stride: layer.strides[plane] as usize,
            width: sw,
            height: sh,
        };
        // The same size as `src`, so samples of both share a `Point`.
        let mask = match (&layer.alpha, &chroma_alpha) {
            (Some(_), Some(half)) if chroma => Some(Source {
                data: half,
                stride: sw,
                width: sw,
                height: sh,
            }),
            (Some((plane, stride)), _) => Some(Source {
                data: plane,
                stride: *stride as usize,
                width: sw,
                height: sh,
            }),
            _ => None,
        };
        let turn = Turn::new(rect, angle, if chroma { 0.5 } else { 1.0 });
        // Source pixels per plane pixel along each axis of the layer.
        let step = [
            sw as f32 / (turn.half[0] * 2.0),
            sh as f32 / (turn.half[1] * 2.0),
        ];
        if !(step[0].is_finite() && step[1].is_finite()) {
            continue;
        }
        let (columns, rows) = turn.bounds(dw, dh);
        let stride = dst.strides[plane] as usize;
        let grid = Grid::new(sw, sh);
        each_chunk(
            dst.planes[plane],
            stride,
            rows.clone(),
            columns.len() * TURNED,
            || (),
            |_, row, out| {
                let y = rows.start + row;
                let span = turn.row_span(y, &columns);
                if span.is_empty() {
                    // It may start past the end of the row.
                    return;
                }
                let at_row = turn.row(y);
                let mut x = span.start;
                for out in out[span].chunks_mut(LANES) {
                    // Lane by lane the same operations as one pixel at a
                    // time; side by side they can share instructions.
                    let mut cover = [0f32; LANES];
                    let mut points = [[0f32; 2]; LANES];
                    for (lane, (cover, point)) in cover.iter_mut().zip(&mut points).enumerate() {
                        let (at, c) = turn.local(x + lane, at_row);
                        *cover = c;
                        *point = [at[0] * step[0], at[1] * step[1]];
                    }
                    x += LANES;
                    let points = Points::new(&grid, &points);
                    let value = points.sample(&src, out.len());
                    let alpha: [f32; LANES] = match &mask {
                        Some(mask) => {
                            let shown = points.sample(mask, out.len());
                            std::array::from_fn(|l| cover[l] * opacity * (shown[l] / 255.0))
                        }
                        // Times 1, which changes nothing.
                        None => std::array::from_fn(|l| cover[l] * opacity),
                    };
                    for (l, out) in out.iter_mut().enumerate() {
                        let old = *out as f32;
                        let new = round_u8(old + (value[l] - old) * alpha[l]);
                        if cover[l] > 0.0 {
                            *out = new;
                        }
                    }
                }
            },
        );
    }
}

/// A soft shadow, in canvas pixels and Y'CbCr.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: [u8; 3],
    /// From 0 to 1.
    pub opacity: f32,
    /// How far the shadow falls from the layer, `[right, down]`.
    pub offset: [f32; 2],
    /// Softness: the blur radius of a CSS shadow, twice the standard
    /// deviation of the Gaussian it approximates.
    pub blur: f32,
}

/// Rows of the silhouette blurred side by side, one per lane.
const ROW_LANES: usize = 8;
/// Columns of the silhouette blurred side by side, one per lane.
const COLUMN_LANES: usize = 64;

/// The blurred silhouette of a shadow, `width` values a row.
enum Ink {
    /// Row after row.
    Rows(Vec<f32>),
    /// Bands of [`COLUMN_LANES`] columns, each row after row.
    Bands(Vec<Vec<[f32; COLUMN_LANES]>>),
}

impl Ink {
    /// Row `y`, gathered into `line` if it is not stored in one piece.
    fn row<'a>(&'a self, y: usize, width: usize, line: &'a mut Vec<f32>) -> &'a [f32] {
        match self {
            Ink::Rows(values) => &values[y * width..][..width],
            Ink::Bands(bands) => {
                line.clear();
                for band in bands {
                    line.extend_from_slice(&band[y]);
                }
                &line[..width]
            }
        }
    }
}

/// Paints the shadow that a `size` picture with opacity `alpha` (opaque
/// when `None`), stretched over `rect` and turned `angle` radians
/// clockwise, casts with `shadow`. Draw the layer itself afterwards.
pub fn draw_shadow(
    dst: &mut Yuv420Mut<'_>,
    alpha: Option<(&[u8], u32)>,
    size: (u32, u32),
    rect: Rect,
    angle: f32,
    shadow: &Shadow,
) {
    let opacity = shadow.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    // Three box blurs of radius r approximate a Gaussian with deviation r.
    let radius = (shadow.blur.max(0.0) / 2.0).round() as usize;
    let reach = 3 * radius as i64 + 2;
    let moved = Rect {
        x: rect.x + shadow.offset[0],
        y: rect.y + shadow.offset[1],
        ..rect
    };
    let turn = Turn::new(moved, angle, 1.0);
    let (c, s) = (turn.cos.abs(), turn.sin.abs());
    let extent = [
        turn.half[0] * c + turn.half[1] * s + 1.0,
        turn.half[0] * s + turn.half[1] * c + 1.0,
    ];
    // The area that receives shadow, widened by the blur and cut to the
    // canvas plus the blur's reach: farther out nothing can spread inward.
    // Its corner sits on even pixels so chroma blocks line up.
    let span = |axis: usize, canvas: u32| {
        let from = ((turn.center[axis] - extent[axis]).floor() as i64 - reach).max(-reach);
        let to =
            ((turn.center[axis] + extent[axis]).ceil() as i64 + reach).min(canvas as i64 + reach);
        let from = from.div_euclid(2) * 2;
        (from, (to.max(from) - from + 1) / 2 * 2)
    };
    let ((left, width), (top, height)) = (span(0, dst.width), span(1, dst.height));
    if width == 0 || height == 0 {
        return;
    }
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    let (w, h) = (width as usize, height as usize);
    let mask = alpha.map(|(data, stride)| Source {
        data,
        stride: stride as usize,
        width: size.0 as usize,
        height: size.1 as usize,
    });
    let step = [size.0 as f32 / rect.width, size.1 as f32 / rect.height];
    // The silhouette: how much of each pixel the layer covers.
    let local = Turn {
        center: [turn.center[0] - left as f32, turn.center[1] - top as f32],
        ..turn
    };
    let mask = mask.as_ref();
    let mut ink = vec![0f32; w * h];
    let ink = if radius == 0 {
        each_chunk(
            &mut ink,
            w,
            0..h,
            w * TURNED,
            || (),
            |_, y, row| local.silhouette(y, w, step, mask, |x, value| row[x] = value),
        );
        Ink::Rows(ink)
    } else {
        // Each row is blurred three times on its own; a block of rows at a
        // time goes side by side, so the running sums of different rows
        // are added together instead of one after another.
        each_chunk(
            &mut ink,
            w * ROW_LANES,
            0..h.div_ceil(ROW_LANES),
            w * ROW_LANES * TURNED,
            || (Vec::new(), Vec::new()),
            |(lines, spare), block, rows| {
                lines.clear();
                lines.resize(w, [0f32; ROW_LANES]);
                #[allow(clippy::needless_range_loop)]
                for lane in 0..rows.len() / w {
                    local.silhouette(block * ROW_LANES + lane, w, step, mask, |x, value| {
                        lines[x][lane] = value
                    });
                }
                blur_lanes(lines, spare, radius);
                for (lane, row) in rows.chunks_exact_mut(w).enumerate() {
                    for (out, line) in row.iter_mut().zip(lines.iter()) {
                        *out = line[lane];
                    }
                }
            },
        );
        // Then each column, a band of them side by side.
        let ink = &ink;
        let band = |n: usize| {
            let left = n * COLUMN_LANES;
            let lanes = COLUMN_LANES.min(w - left);
            let mut lines: Vec<[f32; COLUMN_LANES]> = (0..h)
                .map(|y| {
                    let mut line = [0f32; COLUMN_LANES];
                    line[..lanes].copy_from_slice(&ink[y * w + left..][..lanes]);
                    line
                })
                .collect();
            blur_lanes(&mut lines, &mut Vec::new(), radius);
            lines
        };
        let bands = w.div_ceil(COLUMN_LANES);
        Ink::Bands(
            match w * h < PARALLEL_WORK || rayon::current_num_threads() == 1 {
                true => (0..bands).map(band).collect(),
                false => (0..bands).into_par_iter().map(band).collect(),
            },
        )
    };

    // Blend the shadow color through the blurred silhouette.
    for plane in 0..3 {
        let shift = if plane > 0 { 1 } else { 0 };
        let (pw, ph) = (
            (dst.width as i64 + shift) >> shift,
            (dst.height as i64 + shift) >> shift,
        );
        let (px, py) = (left >> shift, top >> shift);
        let columns = px.max(0)..(px + (width >> shift)).min(pw);
        let rows = py.max(0)..(py + (height >> shift)).min(ph);
        if columns.is_empty() || rows.is_empty() {
            continue;
        }
        let color = shadow.color[plane] as f32;
        let ink = &ink;
        let (start, end) = (columns.start as usize, columns.end as usize);
        let skip = (columns.start - px) as usize;
        each_chunk(
            dst.planes[plane],
            dst.strides[plane] as usize,
            rows.start as usize..rows.end as usize,
            end - start,
            || (Vec::new(), Vec::new()),
            |(first, second), row, out| {
                let y = (rows.start + row as i64 - py) as usize;
                let out = &mut out[start..end];
                let paint = |out: &mut u8, share: f32| {
                    let alpha = share * opacity;
                    let old = *out as f32;
                    let new = round_u8(old + (color - old) * alpha);
                    // Without a branch, so that pixels go side by side.
                    *out = if alpha > 0.0 { new } else { *out };
                };
                if shift == 0 {
                    let line = &ink.row(y, w, first)[skip..];
                    for (out, &share) in out.iter_mut().zip(line) {
                        paint(out, share);
                    }
                } else {
                    let upper = &ink.row(y * 2, w, first)[skip * 2..];
                    let lower = &ink.row(y * 2 + 1, w, second)[skip * 2..];
                    let pairs = upper
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .zip(lower.as_chunks::<2>().0);
                    for (out, (a, b)) in out.iter_mut().zip(pairs) {
                        paint(out, (a[0] + a[1] + b[0] + b[1]) / 4.0);
                    }
                }
            },
        );
    }
}

/// How a layer combines with what is beneath it, its backdrop. Every mode
/// but `Normal` is defined on full-range R'G'B' from 0 to 1, one component
/// at a time, as in the W3C compositing spec.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    /// The layer covers the backdrop. [`draw`] does this faster.
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Darken,
    Lighten,
    /// The sum, at most 1 (linear dodge).
    Add,
    Difference,
}

impl Blend {
    /// The component `source` blended onto `backdrop`, both from 0 to 1.
    #[inline]
    pub fn apply(self, backdrop: f32, source: f32) -> f32 {
        let (b, s) = (backdrop, source);
        match self {
            Blend::Normal => s,
            Blend::Multiply => b * s,
            Blend::Screen => b + s - b * s,
            Blend::Overlay if b <= 0.5 => 2.0 * b * s,
            Blend::Overlay => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
            Blend::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
            Blend::SoftLight => {
                let d = match b <= 0.25 {
                    true => ((16.0 * b - 12.0) * b + 4.0) * b,
                    false => b.sqrt(),
                };
                b + (2.0 * s - 1.0) * (d - b)
            }
            Blend::Darken => b.min(s),
            Blend::Lighten => b.max(s),
            Blend::Add => (b + s).min(1.0),
            Blend::Difference => (b - s).abs(),
        }
    }
}

/// Full-range R'G'B' of a BT.709 luma from 0 to 1 and chroma from -0.5 to 0.5.
#[inline]
fn to_rgb(luma: f32, [cb, cr]: [f32; 2]) -> [f32; 3] {
    [
        luma + 1.5748 * cr,
        luma - 0.187_324 * cb - 0.468_124 * cr,
        luma + 1.8556 * cb,
    ]
}

/// BT.709 luma and chroma of full-range R'G'B'.
#[inline]
fn from_rgb([r, g, b]: [f32; 3]) -> (f32, [f32; 2]) {
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (luma, [(b - luma) / 1.8556, (r - luma) / 1.5748])
}

/// Blends `layer` onto `dst` with `mode`: each pixel of the layer goes to
/// R'G'B' with what is beneath it, the two are blended, and the result
/// goes back, mixed in by the layer's alpha (opaque when it has none).
/// The layer is the canvas's size and placed on it as it is.
///
/// `cover`, when given, says how much of each pixel of `dst` is covered
/// at all (luma, then chroma plane, with their strides): `dst` then holds
/// its picture composited over black, as a composition drawn apart does.
/// Where the backdrop is only partly there, the layer shows partly as it
/// is, as in the W3C compositing spec; `cover` itself is left alone.
///
/// Chroma is shared by 2×2 pixels, so each block goes through R'G'B' one
/// pixel at a time with the block's chroma: every pixel gets its own luma,
/// and the block the mean of their chroma. Blocks the layer does not touch
/// stay as they are.
pub fn blend(
    dst: &mut Yuv420Mut<'_>,
    layer: &Yuv420<'_>,
    cover: Option<[(&[u8], u32); 2]>,
    mode: Blend,
) {
    // One body per mode, so the mode is not chosen again for every pixel.
    match mode {
        Blend::Normal => blend_with(dst, layer, cover, |b, s| Blend::Normal.apply(b, s)),
        Blend::Multiply => blend_with(dst, layer, cover, |b, s| Blend::Multiply.apply(b, s)),
        Blend::Screen => blend_with(dst, layer, cover, |b, s| Blend::Screen.apply(b, s)),
        Blend::Overlay => blend_with(dst, layer, cover, |b, s| Blend::Overlay.apply(b, s)),
        Blend::SoftLight => blend_with(dst, layer, cover, |b, s| Blend::SoftLight.apply(b, s)),
        Blend::Darken => blend_with(dst, layer, cover, |b, s| Blend::Darken.apply(b, s)),
        Blend::Lighten => blend_with(dst, layer, cover, |b, s| Blend::Lighten.apply(b, s)),
        Blend::Add => blend_with(dst, layer, cover, |b, s| Blend::Add.apply(b, s)),
        Blend::Difference => blend_with(dst, layer, cover, |b, s| Blend::Difference.apply(b, s)),
    }
}

fn blend_with<F>(
    dst: &mut Yuv420Mut<'_>,
    layer: &Yuv420<'_>,
    cover: Option<[(&[u8], u32); 2]>,
    mode: F,
) where
    F: Fn(f32, f32) -> f32 + Sync,
{
    let (w, h) = (
        dst.width.min(layer.width) as usize,
        dst.height.min(layer.height) as usize,
    );
    if w == 0 || h == 0 {
        return;
    }
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    let [s0, s1, s2] = dst.strides.map(|s| s as usize);
    let [l0, l1, l2] = layer.strides.map(|s| s as usize);
    let chroma = |value: u8| (value as f32 - 128.0) / 224.0;
    let luma = |value: u8| (value as f32 - 16.0) / 219.0;
    let unit = |rgb: [f32; 3]| rgb.map(|v| v.clamp(0.0, 1.0));
    let work = |r: usize, ys: &mut [u8], us: &mut [u8], vs: &mut [u8]| {
        let lines = (h - 2 * r).min(2);
        for c in 0..cw {
            let columns = (2 * c + 2).min(w) - 2 * c;
            // How much of each pixel the layer covers.
            let mut alpha = [[0f32; 2]; 2];
            let mut any = false;
            for (line, row) in alpha.iter_mut().enumerate().take(lines) {
                for (dx, out) in row.iter_mut().enumerate().take(columns) {
                    let (x, y) = (2 * c + dx, 2 * r + line);
                    let value = layer
                        .alpha
                        .map_or(255, |(plane, stride)| plane[y * stride as usize + x]);
                    *out = value as f32 / 255.0;
                    any |= value > 0;
                }
            }
            if !any {
                continue;
            }
            let source_chroma = [
                chroma(layer.planes[1][r * l1 + c]),
                chroma(layer.planes[2][r * l2 + c]),
            ];
            let under = [chroma(us[c]), chroma(vs[c])];
            // The backdrop's own chroma, where it is only partly there.
            let block_cover =
                cover.map(|[_, (plane, stride)]| plane[r * stride as usize + c] as f32 / 255.0);
            let own = match block_cover {
                Some(k) if k > 0.0 => under.map(|v| v / k),
                Some(_) => [0.0; 2],
                None => under,
            };
            let mut sum = [0f32; 2];
            for (line, row) in alpha.iter().enumerate().take(lines) {
                for (dx, &a) in row.iter().enumerate().take(columns) {
                    let (x, y) = (2 * c + dx, 2 * r + line);
                    let at = line * s0 + x;
                    let shade = luma(ys[at]);
                    let before = to_rgb(shade, under);
                    let after = match a > 0.0 {
                        false => before,
                        true => {
                            let source =
                                unit(to_rgb(luma(layer.planes[0][y * l0 + x]), source_chroma));
                            let there = cover.map_or(1.0, |[(plane, stride), _]| {
                                plane[y * stride as usize + x] as f32 / 255.0
                            });
                            let mixed = match there > 0.0 {
                                false => source,
                                true => {
                                    let backdrop = unit(to_rgb(shade / there, own));
                                    std::array::from_fn(|i| {
                                        source[i]
                                            + there * (mode(backdrop[i], source[i]) - source[i])
                                    })
                                }
                            };
                            let after: [f32; 3] =
                                std::array::from_fn(|i| before[i] + a * (mixed[i] - before[i]));
                            let (shade, _) = from_rgb(after);
                            ys[at] = round_u8((16.0 + 219.0 * shade).clamp(16.0, 235.0));
                            after
                        }
                    };
                    let (_, [cb, cr]) = from_rgb(after);
                    sum[0] += cb;
                    sum[1] += cr;
                }
            }
            let count = (lines * columns) as f32;
            let code = |v: f32| round_u8((128.0 + 224.0 * v / count).clamp(16.0, 240.0));
            us[c] = code(sum[0]);
            vs[c] = code(sum[1]);
        }
    };
    let [ys, us, vs] = &mut dst.planes;
    match w * h < PARALLEL_WORK || rayon::current_num_threads() == 1 {
        true => ys
            .chunks_mut(2 * s0)
            .zip(us.chunks_mut(s1))
            .zip(vs.chunks_mut(s2))
            .take(ch)
            .enumerate()
            .for_each(|(r, ((ys, us), vs))| work(r, ys, us, vs)),
        false => ys
            .par_chunks_mut(2 * s0)
            .zip(us.par_chunks_mut(s1))
            .zip(vs.par_chunks_mut(s2))
            .take(ch)
            .enumerate()
            .for_each(|(r, ((ys, us), vs))| work(r, ys, us, vs)),
    }
}

/// Three box blurs of `radius` along `lines`, each lane on its own: every
/// value becomes the mean of those up to `radius` away in its lane,
/// counting what lies past the ends as 0. Each lane adds and takes away
/// its values in the same order a lone running sum would. `spare` is
/// scratch.
pub(crate) fn blur_lanes<const L: usize>(
    lines: &mut Vec<[f32; L]>,
    spare: &mut Vec<[f32; L]>,
    radius: usize,
) {
    let n = lines.len();
    let scale = 1.0 / (2 * radius + 1) as f32;
    spare.clear();
    spare.resize(n, [0.0; L]);
    for _ in 0..3 {
        let mut sum = [0f32; L];
        for line in &lines[..radius.min(n)] {
            sum.iter_mut().zip(line).for_each(|(s, v)| *s += v);
        }
        for (i, out) in spare.iter_mut().enumerate() {
            if let Some(entering) = lines.get(i + radius) {
                sum.iter_mut().zip(entering).for_each(|(s, v)| *s += v);
            }
            if i > radius {
                let leaving = &lines[i - radius - 1];
                sum.iter_mut().zip(leaving).for_each(|(s, v)| *s -= v);
            }
            out.iter_mut().zip(&sum).for_each(|(o, s)| *o = s * scale);
        }
        std::mem::swap(lines, spare);
    }
}

/// A weighted average of pictures of one size, added one at a time: the
/// in-between frames of slow motion and the averaged frames of fast
/// motion. Every value is `Σ wᵢ·vᵢ / Σ wᵢ`, rounded to nearest, so a
/// single picture comes out unchanged. With transparency, opacity is
/// averaged the same way and colors are weighted by it too, so a clear
/// pixel lends no color to the mix; a chroma sample goes by the mean
/// opacity of its 2×2 luma pixels. Pictures of another size are left out.
/// [`mix_pair`] gives the same mix of two pictures in one pass.
#[derive(Default)]
pub struct Mix {
    width: u32,
    height: u32,
    transparent: bool,
    /// Σ w·v by plane; with transparency, Σ w·α·v.
    sums: [Vec<u32>; 3],
    /// With transparency, Σ w·v by plane, for pixels no picture covers.
    plain: [Vec<u32>; 3],
    /// With transparency, Σ w·α at luma and at chroma resolution.
    cover: [Vec<u32>; 2],
    /// Opacity of the chroma samples of one row, for the picture being added.
    row: Vec<u32>,
    total: u32,
}

/// Opacity of a picture's pixels in row `y`, `None` where it is opaque.
fn alpha_row<'a>(picture: &Yuv420<'a>, y: usize) -> Option<&'a [u8]> {
    picture
        .alpha
        .map(|(alpha, stride)| &alpha[y * stride as usize..][..picture.width as usize])
}

/// The opacity of each chroma sample of chroma row `y`: the mean of its
/// 2×2 luma pixels, an odd last row or column pairing with itself.
fn chroma_alpha_row(picture: &Yuv420<'_>, y: usize, out: &mut Vec<u32>) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let cw = w.div_ceil(2);
    out.clear();
    match (
        alpha_row(picture, 2 * y),
        alpha_row(picture, (2 * y + 1).min(h - 1)),
    ) {
        (Some(upper), Some(lower)) => out.extend((0..cw).map(|x| {
            let (left, right) = (2 * x, (2 * x + 1).min(w - 1));
            let sum =
                upper[left] as u32 + upper[right] as u32 + lower[left] as u32 + lower[right] as u32;
            (sum + 2) / 4
        })),
        _ => out.resize(cw, 255),
    }
}

/// `(sum + by / 2) / by`. Sums stay below 2³² with the half added:
/// 2¹⁶ · 255 · 255 + 2¹⁵ · 255.
fn divided(sum: u32, by: u32) -> u8 {
    ((sum + by / 2) / by) as u8
}

impl Mix {
    /// The most the weights of one mix may add up to.
    pub const MOST: u32 = 1 << 16;

    /// Begins a mix of `width`×`height` pictures, with or without
    /// transparency.
    pub fn start(&mut self, width: u32, height: u32, transparent: bool) {
        (self.width, self.height, self.transparent, self.total) = (width, height, transparent, 0);
    }

    /// Adds `picture` with `weight`. Weights may add up to [`Mix::MOST`].
    pub fn add(&mut self, picture: &Yuv420<'_>, weight: u32) {
        if picture.width != self.width || picture.height != self.height || weight == 0 {
            return;
        }
        assert!(
            self.total + weight <= Self::MOST,
            "weights add up to too much"
        );
        // The first picture sets the sums rather than adding to them.
        let first = self.total == 0;
        self.total += weight;
        let (w, h) = (self.width as usize, self.height as usize);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let sizes = [(w, h), (cw, ch), (cw, ch)];
        if first {
            let used = |transparent: bool, len: usize| if transparent { len } else { 0 };
            for (p, (pw, ph)) in sizes.into_iter().enumerate() {
                self.sums[p].resize(pw * ph, 0);
                self.plain[p].resize(used(self.transparent, pw * ph), 0);
            }
            self.cover[0].resize(used(self.transparent, w * h), 0);
            self.cover[1].resize(used(self.transparent, cw * ch), 0);
        }
        // `sum` with `value` added, or the first picture's `value`.
        let put = |sum: &mut u32, value: u32| *sum = if first { value } else { *sum + value };
        if !self.transparent {
            for (p, (pw, ph)) in sizes.into_iter().enumerate() {
                let stride = picture.strides[p] as usize;
                for (y, sums) in self.sums[p]
                    .chunks_exact_mut(pw.max(1))
                    .take(ph)
                    .enumerate()
                {
                    let row = &picture.planes[p][y * stride..][..pw];
                    match first {
                        true => sums
                            .iter_mut()
                            .zip(row)
                            .for_each(|(sum, &v)| *sum = weight * v as u32),
                        false => sums
                            .iter_mut()
                            .zip(row)
                            .for_each(|(sum, &v)| *sum += weight * v as u32),
                    }
                }
            }
            return;
        }
        for y in 0..h {
            let at = y * w;
            let values = &picture.planes[0][y * picture.strides[0] as usize..][..w];
            let sums = &mut self.sums[0][at..at + w];
            let plain = &mut self.plain[0][at..at + w];
            let cover = &mut self.cover[0][at..at + w];
            let alpha = alpha_row(picture, y);
            for i in 0..w {
                let v = values[i] as u32;
                let a = weight * alpha.map_or(255, |alpha| alpha[i] as u32);
                put(&mut sums[i], a * v);
                put(&mut plain[i], weight * v);
                put(&mut cover[i], a);
            }
        }
        for y in 0..ch {
            chroma_alpha_row(picture, y, &mut self.row);
            let at = y * cw;
            for p in 1..3 {
                let values = &picture.planes[p][y * picture.strides[p] as usize..][..cw];
                let sums = &mut self.sums[p][at..at + cw];
                let plain = &mut self.plain[p][at..at + cw];
                for i in 0..cw {
                    let (v, a) = (values[i] as u32, weight * self.row[i]);
                    put(&mut sums[i], a * v);
                    put(&mut plain[i], weight * v);
                }
            }
            for (cover, &a) in self.cover[1][at..at + cw].iter_mut().zip(&self.row) {
                put(cover, weight * a);
            }
        }
    }

    /// The mix of what was added, into `out`; all of it transparent when
    /// nothing was.
    pub fn finish(&self, out: &mut crate::look::Picture) {
        let (w, h) = (self.width as usize, self.height as usize);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        (out.width, out.height) = (self.width, self.height);
        let total = self.total.max(1);
        for (p, len) in [w * h, cw * ch, cw * ch].into_iter().enumerate() {
            let plane = &mut out.planes[p];
            plane.clear();
            if self.total == 0 {
                plane.resize(len, if p == 0 { 16 } else { 128 });
                continue;
            }
            match self.transparent {
                // Weights that add up to a power of two, as the engine's
                // do, divide by shifting.
                false if total.is_power_of_two() => {
                    let (shift, half) = (total.trailing_zeros(), total / 2);
                    plane.extend(
                        self.sums[p]
                            .iter()
                            .map(|&sum| ((sum + half) >> shift) as u8),
                    );
                }
                false => plane.extend(self.sums[p].iter().map(|&sum| divided(sum, total))),
                true => {
                    let cover = &self.cover[p.min(1)];
                    plane.extend((0..len).map(|i| match cover[i] {
                        0 => divided(self.plain[p][i], total),
                        by => divided(self.sums[p][i], by),
                    }));
                }
            }
        }
        out.alpha = self.transparent.then(|| {
            let mut alpha = out.alpha.take().unwrap_or_default();
            alpha.clear();
            match self.total {
                0 => alpha.resize(w * h, 0),
                _ => alpha.extend(self.cover[0].iter().map(|&cover| divided(cover, total))),
            }
            alpha
        });
    }
}

/// The [`Mix`] of `a` with weight `weights.0` and `b` with `weights.1`,
/// with transparency when either has it, in one pass: what slow motion
/// shows between two frames. `b` is left out when its size differs.
pub fn mix_pair(
    a: &Yuv420<'_>,
    b: &Yuv420<'_>,
    weights: (u32, u32),
    out: &mut crate::look::Picture,
) {
    let (wa, wb) = match b.width == a.width && b.height == a.height {
        true => weights,
        false => (weights.0, 0),
    };
    let total = wa + wb;
    assert!(
        0 < total && total <= Mix::MOST,
        "weights add up to 1 to 2¹⁶"
    );
    let (w, h) = (a.width as usize, a.height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    (out.width, out.height) = (a.width, a.height);
    let sizes = [(w, h), (cw, ch), (cw, ch)];
    let transparent = a.alpha.is_some() || b.alpha.is_some();
    if !transparent {
        let (shift, half) = (total.trailing_zeros(), total / 2);
        let power = total.is_power_of_two();
        for (p, (pw, ph)) in sizes.into_iter().enumerate() {
            let plane = &mut out.planes[p];
            plane.clear();
            plane.reserve(pw * ph);
            let (sa, sb) = (a.strides[p] as usize, b.strides[p] as usize);
            for y in 0..ph {
                let ra = &a.planes[p][y * sa..][..pw];
                let rb = &b.planes[p][y * sb..][..pw];
                let sums = ra
                    .iter()
                    .zip(rb)
                    .map(|(&va, &vb)| wa * va as u32 + wb * vb as u32);
                match power {
                    true => plane.extend(sums.map(|sum| ((sum + half) >> shift) as u8)),
                    false => plane.extend(sums.map(|sum| divided(sum, total))),
                }
            }
        }
        out.alpha = None;
        return;
    }
    // Colors weighted by opacity, as `Mix` does.
    let pixel = |va: u8, vb: u8, aa: u32, ab: u32| {
        let (ca, cb) = (wa * aa, wb * ab);
        match ca + cb {
            0 => divided(wa * va as u32 + wb * vb as u32, total),
            cover => divided(ca * va as u32 + cb * vb as u32, cover),
        }
    };
    let opacity = |alpha: Option<&[u8]>, x: usize| alpha.map_or(255, |alpha| alpha[x] as u32);
    let plane = &mut out.planes[0];
    plane.clear();
    let mut alpha = out.alpha.take().unwrap_or_default();
    alpha.clear();
    for y in 0..h {
        let ra = &a.planes[0][y * a.strides[0] as usize..][..w];
        let rb = &b.planes[0][y * b.strides[0] as usize..][..w];
        let (alpha_a, alpha_b) = (alpha_row(a, y), alpha_row(b, y));
        for x in 0..w {
            let (aa, ab) = (opacity(alpha_a, x), opacity(alpha_b, x));
            plane.push(pixel(ra[x], rb[x], aa, ab));
            alpha.push(divided(wa * aa + wb * ab, total));
        }
    }
    out.alpha = Some(alpha);
    let (mut rows_a, mut rows_b) = (Vec::new(), Vec::new());
    for plane in &mut out.planes[1..] {
        plane.clear();
    }
    for y in 0..ch {
        chroma_alpha_row(a, y, &mut rows_a);
        chroma_alpha_row(b, y, &mut rows_b);
        for p in 1..3 {
            let ra = &a.planes[p][y * a.strides[p] as usize..][..cw];
            let rb = &b.planes[p][y * b.strides[p] as usize..][..cw];
            let plane = &mut out.planes[p];
            for x in 0..cw {
                plane.push(pixel(ra[x], rb[x], rows_a[x], rows_b[x]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Canvas {
        width: u32,
        height: u32,
        planes: [Vec<u8>; 3],
    }

    impl Canvas {
        fn new(width: u32, height: u32, color: [u8; 3]) -> Self {
            let (w, h) = (width as usize, height as usize);
            let mut canvas = Canvas {
                width,
                height,
                planes: [vec![0; w * h], vec![0; w * h / 4], vec![0; w * h / 4]],
            };
            clear(&mut canvas.target(), color);
            canvas
        }

        fn target(&mut self) -> Yuv420Mut<'_> {
            let [y, u, v] = &mut self.planes;
            Yuv420Mut {
                width: self.width,
                height: self.height,
                planes: [y, u, v],
                strides: [self.width, self.width / 2, self.width / 2],
            }
        }

        fn luma(&self, x: u32, y: u32) -> u8 {
            self.planes[0][(y * self.width + x) as usize]
        }
    }

    fn solid(width: u32, height: u32, luma: u8, chroma: u8) -> (Vec<u8>, Vec<u8>) {
        (
            vec![luma; (width * height) as usize],
            vec![chroma; (width * height / 4) as usize],
        )
    }

    #[test]
    fn rounding_to_a_byte_matches_round() {
        let check = |v: f32| assert_eq!(round_u8(v), v.round() as u8, "{v:?}");
        for v in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -0.0,
            0.0,
            f32::MAX,
            f32::MIN,
        ] {
            check(v);
        }
        // Every float near each whole number and each half, where rounding
        // turns, and a spread of the rest from -2³³ to 2³³.
        for k in -4..=520 {
            let center = k as f32 / 2.0;
            let bits = center.to_bits();
            for d in 0..2000 {
                check(f32::from_bits(bits.wrapping_add(d)));
                check(f32::from_bits(bits.wrapping_sub(d)));
            }
        }
        for bits in (0..u32::MAX).step_by(9973) {
            let v = f32::from_bits(bits);
            if v.abs() < 8.6e9 {
                check(v);
            }
        }
    }

    #[test]
    fn scales_a_layer_into_its_rectangle() {
        let mut canvas = Canvas::new(64, 36, [16, 128, 128]);
        let (luma, chroma) = solid(32, 18, 200, 90);
        let layer = Yuv420 {
            width: 32,
            height: 18,
            planes: [&luma, &chroma, &chroma],
            strides: [32, 16, 16],
            alpha: None,
        };
        draw(
            &mut canvas.target(),
            &layer,
            Rect {
                x: 16.0,
                y: 9.0,
                width: 32.0,
                height: 18.0,
            },
            1.0,
        );

        assert_eq!(canvas.luma(0, 0), 16, "outside the rectangle is untouched");
        assert_eq!(canvas.luma(32, 18), 200);
        assert_eq!(
            (canvas.luma(16, 9), canvas.luma(15, 9), canvas.luma(16, 8)),
            (200, 16, 16),
            "top-left edge"
        );
        assert_eq!(
            (
                canvas.luma(47, 26),
                canvas.luma(48, 26),
                canvas.luma(47, 27)
            ),
            (200, 16, 16),
            "bottom-right edge"
        );
        assert_eq!(canvas.planes[1][9 * 32 + 16], 90);
        assert_eq!(canvas.planes[1][0], 128);
    }

    #[test]
    fn blends_over_what_is_already_there() {
        let mut canvas = Canvas::new(16, 16, [100, 128, 128]);
        let (luma, chroma) = solid(8, 8, 200, 128);
        let layer = Yuv420 {
            width: 8,
            height: 8,
            planes: [&luma, &chroma, &chroma],
            strides: [8, 4, 4],
            alpha: None,
        };
        draw(
            &mut canvas.target(),
            &layer,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 16.0,
                height: 16.0,
            },
            0.5,
        );
        assert_eq!(canvas.luma(8, 8), 150);
    }

    #[test]
    fn a_layer_with_alpha_shows_only_where_it_is_opaque() {
        let mut canvas = Canvas::new(16, 16, [100, 128, 128]);
        let (luma, chroma) = solid(16, 16, 200, 60);
        // Opaque left half, transparent right half.
        let alpha: Vec<u8> = (0..16 * 16)
            .map(|i| if i % 16 < 8 { 255 } else { 0 })
            .collect();
        let layer = Yuv420 {
            width: 16,
            height: 16,
            planes: [&luma, &chroma, &chroma],
            strides: [16, 8, 8],
            alpha: Some((&alpha, 16)),
        };
        draw(
            &mut canvas.target(),
            &layer,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 16.0,
                height: 16.0,
            },
            1.0,
        );
        assert_eq!((canvas.luma(2, 8), canvas.luma(13, 8)), (200, 100));
        assert_eq!(
            (canvas.planes[1][4 * 8 + 1], canvas.planes[1][4 * 8 + 6]),
            (60, 128),
            "chroma follows the mask"
        );

        // Layer opacity multiplies the mask.
        let mut canvas = Canvas::new(16, 16, [100, 128, 128]);
        draw(
            &mut canvas.target(),
            &layer,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 16.0,
                height: 16.0,
            },
            0.5,
        );
        assert_eq!((canvas.luma(2, 8), canvas.luma(13, 8)), (150, 100));
    }

    #[test]
    fn a_picture_between_pixels_covers_its_edge_pixels_in_part() {
        // An 8×8 square drawn a quarter of a pixel further right each
        // time: its edge pixels take the share of them it covers, whether
        // it is opaque, faded or has an alpha plane.
        let (luma, chroma) = solid(8, 8, 216, 200);
        let opaque = [255u8; 64];
        // The left edge pixel at each step.
        let cases = [
            (None, 1.0, [216, 166, 116, 66, 16]),
            (None, 0.5, [116, 91, 66, 41, 16]),
            (Some(&opaque[..]), 1.0, [216, 166, 116, 66, 16]),
        ];
        for (alpha, opacity, left) in cases {
            let layer = Yuv420 {
                width: 8,
                height: 8,
                planes: [&luma, &chroma, &chroma],
                strides: [8, 4, 4],
                alpha: alpha.map(|plane| (plane, 8)),
            };
            for step in 0..5 {
                let mut canvas = Canvas::new(32, 16, [16, 128, 128]);
                let x = 8.0 + step as f32 / 4.0;
                let rect = Rect {
                    x,
                    y: 4.0,
                    width: 8.0,
                    height: 8.0,
                };
                draw(&mut canvas.target(), &layer, rect, opacity);
                let edges = (canvas.luma(8, 6), canvas.luma(16, 6));
                // The right edge gains what the left one loses.
                let right = left[4 - step];
                assert_eq!(edges, (left[step], right), "{alpha:?} {opacity} at {x}");
                assert_eq!(canvas.luma(12, 6), left[0], "the middle is whole");
            }
        }

        // Half a pixel lower, the top and bottom rows are half covered,
        // and the chroma rows they share with rows beyond take their part.
        let layer = Yuv420 {
            width: 8,
            height: 8,
            planes: [&luma, &chroma, &chroma],
            strides: [8, 4, 4],
            alpha: None,
        };
        let mut canvas = Canvas::new(32, 16, [16, 128, 128]);
        let rect = Rect {
            x: 8.0,
            y: 4.5,
            width: 8.0,
            height: 8.0,
        };
        draw(&mut canvas.target(), &layer, rect, 1.0);
        let column = |y: u32| canvas.luma(10, y);
        assert_eq!((column(3), column(4), column(5)), (16, 116, 216));
        assert_eq!((column(11), column(12), column(13)), (216, 116, 16));
        let cb = |y: usize| canvas.planes[1][y * 16 + 5];
        // Chroma rows 2 to 6 hold rows 4 to 13: the first is covered three
        // quarters, the last one quarter.
        assert_eq!(
            (cb(1), cb(2), cb(3), cb(6), cb(7)),
            (128, 182, 200, 146, 128)
        );
    }

    #[test]
    fn a_picture_narrower_than_a_pixel_is_drawn_in_every_plane() {
        // Half a pixel wide, on a whole one: half of it in luma, and a
        // quarter of the two columns a chroma sample holds.
        let (luma, chroma) = solid(4, 4, 216, 200);
        let layer = Yuv420 {
            width: 4,
            height: 4,
            planes: [&luma, &chroma, &chroma],
            strides: [4, 2, 2],
            alpha: None,
        };
        let mut canvas = Canvas::new(16, 16, [16, 128, 128]);
        let rect = Rect {
            x: 8.0,
            y: 4.0,
            width: 0.5,
            height: 4.0,
        };
        draw(&mut canvas.target(), &layer, rect, 1.0);
        assert_eq!(
            (canvas.luma(7, 5), canvas.luma(8, 5), canvas.luma(9, 5)),
            (16, 116, 16)
        );
        let cb = |x: usize| canvas.planes[1][2 * 8 + x];
        assert_eq!((cb(3), cb(4), cb(5)), (128, 146, 128));
    }

    #[test]
    fn a_picture_one_pixel_across_is_drawn_in_every_plane() {
        // One pixel stretched over a box, and a column one pixel wide with
        // an alpha plane, whose chroma is one sample too.
        let mut canvas = Canvas::new(16, 16, [16, 128, 128]);
        let dot = Yuv420 {
            width: 1,
            height: 1,
            planes: [&[200], &[90], &[160]],
            strides: [1, 1, 1],
            alpha: None,
        };
        let rect = Rect {
            x: 2.0,
            y: 2.0,
            width: 4.0,
            height: 4.0,
        };
        draw(&mut canvas.target(), &dot, rect, 1.0);
        assert_eq!(canvas.luma(3, 3), 200);
        assert_eq!(
            (canvas.planes[1][8 + 1], canvas.planes[2][8 + 1]),
            (90, 160)
        );
        let (luma, chroma) = (vec![200u8; 8], vec![90u8; 4]);
        let alpha = vec![255u8; 8];
        let column = Yuv420 {
            width: 1,
            height: 8,
            planes: [&luma, &chroma, &chroma],
            strides: [1, 1, 1],
            alpha: Some((&alpha, 1)),
        };
        let rect = Rect {
            x: 10.0,
            y: 4.0,
            width: 1.0,
            height: 8.0,
        };
        draw(&mut canvas.target(), &column, rect, 1.0);
        assert_eq!((canvas.luma(9, 6), canvas.luma(10, 6)), (16, 200));
        // Its chroma pixel holds it and the pixel beside it: halfway.
        assert_eq!(canvas.planes[1][3 * 8 + 5], 109);
    }

    #[test]
    fn clips_a_layer_that_extends_past_the_canvas() {
        let mut canvas = Canvas::new(16, 16, [16, 128, 128]);
        // Left half 50, right half 250; drawn 1:1 but shifted 8 px left and up.
        let luma: Vec<u8> = (0..16 * 16)
            .map(|i| if i % 16 < 8 { 50 } else { 250 })
            .collect();
        let chroma = vec![128u8; 64];
        let layer = Yuv420 {
            width: 16,
            height: 16,
            planes: [&luma, &chroma, &chroma],
            strides: [16, 8, 8],
            alpha: None,
        };
        draw(
            &mut canvas.target(),
            &layer,
            Rect {
                x: -8.0,
                y: -8.0,
                width: 16.0,
                height: 16.0,
            },
            1.0,
        );
        assert_eq!(
            (canvas.luma(0, 0), canvas.luma(7, 7)),
            (250, 250),
            "shows the layer's right half"
        );
        assert_eq!((canvas.luma(8, 0), canvas.luma(0, 8)), (16, 16));
    }
    #[test]
    fn a_quarter_turn_puts_the_left_of_a_picture_on_top() {
        let mut canvas = Canvas::new(32, 32, [16, 128, 128]);
        // 16×8: left half dark and blue-ish, right half bright and yellow-ish.
        let luma: Vec<u8> = (0..16 * 8)
            .map(|i| if i % 16 < 8 { 50 } else { 250 })
            .collect();
        let chroma: Vec<u8> = (0..8 * 4)
            .map(|i| if i % 8 < 4 { 90 } else { 160 })
            .collect();
        let layer = Yuv420 {
            width: 16,
            height: 8,
            planes: [&luma, &chroma, &chroma],
            strides: [16, 8, 8],
            alpha: None,
        };
        let rect = Rect {
            x: 8.0,
            y: 12.0,
            width: 16.0,
            height: 8.0,
        };
        draw_rotated(
            &mut canvas.target(),
            &layer,
            rect,
            std::f32::consts::FRAC_PI_2,
            1.0,
        );
        // Turned, it stands 8 wide and 16 tall at x 12..20, y 8..24.
        assert_eq!((canvas.luma(16, 10), canvas.luma(16, 21)), (50, 250));
        assert_eq!((canvas.luma(13, 9), canvas.luma(18, 22)), (50, 250));
        assert_eq!(
            (canvas.luma(10, 16), canvas.luma(21, 16), canvas.luma(16, 6)),
            (16, 16, 16),
            "where the unturned picture was is left alone"
        );
        let u = |x: usize, y: usize| canvas.planes[1][y * 16 + x];
        assert_eq!(
            (u(8, 5), u(8, 10), u(4, 8)),
            (90, 160, 128),
            "chroma turns too"
        );
    }

    #[test]
    fn an_eighth_turn_keeps_off_the_corners_and_smooths_its_edges() {
        let mut canvas = Canvas::new(64, 64, [16, 128, 128]);
        let (luma, chroma) = solid(16, 16, 216, 128);
        let layer = Yuv420 {
            width: 16,
            height: 16,
            planes: [&luma, &chroma, &chroma],
            strides: [16, 8, 8],
            alpha: None,
        };
        let rect = Rect {
            x: 24.0,
            y: 24.0,
            width: 16.0,
            height: 16.0,
        };
        draw_rotated(
            &mut canvas.target(),
            &layer,
            rect,
            std::f32::consts::FRAC_PI_4,
            1.0,
        );
        assert_eq!(canvas.luma(32, 32), 216);
        // The tips of the diamond reach about 11.3 px from the center.
        assert_eq!((canvas.luma(32, 22), canvas.luma(41, 32)), (216, 216));
        for (x, y) in [(24, 24), (39, 24), (24, 39), (39, 39), (25, 25)] {
            assert_eq!(
                canvas.luma(x, y),
                16,
                "corner ({x}, {y}) of the unturned square"
            );
        }
        let soft = (0..64)
            .flat_map(|y| (0..64).map(move |x| (x, y)))
            .filter(|&(x, y)| (17..215).contains(&canvas.luma(x, y)))
            .count();
        assert!(
            soft > 20,
            "the slanted edges are blended, {soft} soft pixels"
        );

        // A layer's own alpha turns with it.
        let mut canvas = Canvas::new(32, 32, [100, 128, 128]);
        let (luma, chroma) = solid(16, 16, 200, 128);
        let alpha: Vec<u8> = (0..16 * 16)
            .map(|i| if i / 16 < 8 { 255 } else { 0 })
            .collect();
        let layer = Yuv420 {
            alpha: Some((&alpha, 16)),
            planes: [&luma, &chroma, &chroma],
            ..layer
        };
        let rect = Rect {
            x: 8.0,
            y: 8.0,
            width: 16.0,
            height: 16.0,
        };
        draw_rotated(
            &mut canvas.target(),
            &layer,
            rect,
            std::f32::consts::PI,
            0.5,
        );
        // Upside down, the opaque top half is at the bottom, at half opacity.
        assert_eq!((canvas.luma(16, 20), canvas.luma(16, 11)), (150, 100));
    }

    #[test]
    fn a_picture_one_pixel_across_turns_with_its_color_and_shadow() {
        let mut canvas = Canvas::new(32, 32, [16, 128, 128]);
        let layer = Yuv420 {
            width: 1,
            height: 1,
            planes: [&[200], &[90], &[160]],
            strides: [1, 1, 1],
            alpha: None,
        };
        let rect = Rect {
            x: 8.0,
            y: 12.0,
            width: 16.0,
            height: 8.0,
        };
        let shadow = Shadow {
            color: [60, 128, 128],
            opacity: 1.0,
            offset: [0.0, 10.0],
            blur: 0.0,
        };
        let turn = std::f32::consts::FRAC_PI_2;
        draw_shadow(&mut canvas.target(), None, (1, 1), rect, turn, &shadow);
        draw_rotated(&mut canvas.target(), &layer, rect, turn, 1.0);
        // Turned it stands at x 12..20, y 8..24; its shadow 10 px lower.
        assert_eq!((canvas.luma(16, 10), canvas.luma(16, 30)), (200, 60));
        assert_eq!(
            (canvas.planes[1][8 * 16 + 8], canvas.planes[2][8 * 16 + 8]),
            (90, 160)
        );
    }

    #[test]
    fn blend_modes_follow_their_formulas() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let cases = [
            (Blend::Normal, 0.3, 0.6, 0.6),
            (Blend::Multiply, 0.5, 0.5, 0.25),
            (Blend::Screen, 0.5, 0.5, 0.75),
            (Blend::Overlay, 0.25, 0.5, 0.25),
            (Blend::Overlay, 0.75, 0.5, 0.75),
            (Blend::Overlay, 0.25, 1.0, 0.5),
            (Blend::SoftLight, 0.3, 0.5, 0.3),
            (Blend::SoftLight, 0.5, 0.0, 0.25),
            (Blend::SoftLight, 0.25, 1.0, 0.5),
            (Blend::Darken, 0.3, 0.6, 0.3),
            (Blend::Lighten, 0.3, 0.6, 0.6),
            (Blend::Add, 0.3, 0.6, 0.9),
            (Blend::Add, 0.7, 0.6, 1.0),
            (Blend::Difference, 0.3, 0.8, 0.5),
        ];
        for (mode, backdrop, source, want) in cases {
            let got = mode.apply(backdrop, source);
            assert!(near(got, want), "{mode:?} {backdrop} {source}: {got}");
        }
        // White multiplies and black screens to what was there.
        for v in [0.0, 0.2, 0.9, 1.0] {
            assert!(near(Blend::Multiply.apply(v, 1.0), v));
            assert!(near(Blend::Screen.apply(v, 0.0), v));
        }
    }

    /// A layer `width`×`height` of one Y'CbCr color.
    fn flat(width: u32, height: u32, [y, u, v]: [u8; 3]) -> [Vec<u8>; 3] {
        let chroma = (width.div_ceil(2) * height.div_ceil(2)) as usize;
        [
            vec![y; (width * height) as usize],
            vec![u; chroma],
            vec![v; chroma],
        ]
    }

    #[test]
    fn blending_converts_to_rgb_and_back() {
        // Mid gray (R'G'B' about 0.5) multiplied by itself is a quarter.
        let mut canvas = Canvas::new(8, 8, [126, 128, 128]);
        let planes = flat(8, 8, [126, 128, 128]);
        // The left half covers the canvas, the right half is clear.
        let alpha: Vec<u8> = (0..64).map(|i| if i % 8 < 4 { 255 } else { 0 }).collect();
        let layer = Yuv420 {
            width: 8,
            height: 8,
            planes: [&planes[0], &planes[1], &planes[2]],
            strides: [8, 4, 4],
            alpha: Some((&alpha, 8)),
        };
        blend(&mut canvas.target(), &layer, None, Blend::Multiply);
        // (110/219)² of the way from 16 to 235.
        assert_eq!((canvas.luma(1, 1), canvas.luma(6, 6)), (71, 126));
        assert!(
            canvas.planes[1]
                .iter()
                .chain(&canvas.planes[2])
                .all(|&c| c == 128)
        );

        // Red screened onto blue is magenta; at half alpha, halfway there.
        let red = rgb_to_yuv709([255, 0, 0]);
        let blue = rgb_to_yuv709([0, 0, 255]);
        let magenta = rgb_to_yuv709([255, 0, 255]);
        let mut canvas = Canvas::new(4, 4, blue);
        let planes = flat(4, 4, red);
        let half = vec![128u8; 16];
        let layer = Yuv420 {
            width: 4,
            height: 4,
            planes: [&planes[0], &planes[1], &planes[2]],
            strides: [4, 2, 2],
            alpha: None,
        };
        blend(&mut canvas.target(), &layer, None, Blend::Screen);
        let pixel = |canvas: &Canvas| [canvas.luma(0, 0), canvas.planes[1][0], canvas.planes[2][0]];
        let close = |a: [u8; 3], b: [u8; 3]| {
            a.iter()
                .zip(b)
                .all(|(x, y)| (*x as i32 - y as i32).abs() <= 1)
        };
        assert!(close(pixel(&canvas), magenta), "{:?}", pixel(&canvas));
        let mut canvas = Canvas::new(4, 4, blue);
        let layer = Yuv420 {
            alpha: Some((&half, 4)),
            ..layer
        };
        blend(&mut canvas.target(), &layer, None, Blend::Screen);
        let midway: [u8; 3] =
            std::array::from_fn(|i| (blue[i] as u32 + magenta[i] as u32).div_ceil(2) as u8);
        assert!(close(pixel(&canvas), midway), "{:?}", pixel(&canvas));
    }

    #[test]
    fn blending_onto_a_partly_covered_backdrop_shows_the_layer_where_it_is_bare() {
        // A composition's canvas: black where nothing was drawn (cover 0),
        // white over its right half (cover 255).
        let mut canvas = Canvas::new(8, 4, [16, 128, 128]);
        for row in canvas.planes[0].chunks_mut(8) {
            row[4..].fill(235);
        }
        let cover: [Vec<u8>; 2] = [
            (0..32).map(|i| if i % 8 < 4 { 0 } else { 255 }).collect(),
            (0..8).map(|i| if i % 4 < 2 { 0 } else { 255 }).collect(),
        ];
        let planes = flat(8, 4, [126, 128, 128]);
        let layer = Yuv420 {
            width: 8,
            height: 4,
            planes: [&planes[0], &planes[1], &planes[2]],
            strides: [8, 4, 4],
            alpha: None,
        };
        let backdrop = Some([(&cover[0][..], 8), (&cover[1][..], 4)]);
        blend(&mut canvas.target(), &layer, backdrop, Blend::Multiply);
        // Over nothing the gray is itself; over white, gray times white.
        assert_eq!((canvas.luma(1, 1), canvas.luma(6, 1)), (126, 126));
        let mut canvas = Canvas::new(8, 4, [16, 128, 128]);
        blend(&mut canvas.target(), &layer, None, Blend::Multiply);
        assert_eq!(canvas.luma(1, 1), 16, "without a cover, black is black");
    }

    #[test]
    fn a_shadow_darkens_only_where_it_falls() {
        let shadow = Shadow {
            color: [16, 128, 128],
            opacity: 1.0,
            offset: [8.0, 8.0],
            blur: 0.0,
        };
        let rect = Rect {
            x: 16.0,
            y: 16.0,
            width: 16.0,
            height: 16.0,
        };
        let mut canvas = Canvas::new(64, 64, [200, 128, 128]);
        draw_shadow(&mut canvas.target(), None, (16, 16), rect, 0.0, &shadow);
        // The rectangle moved 8 px right and down: 24..40.
        assert_eq!((canvas.luma(24, 24), canvas.luma(39, 39)), (16, 16));
        assert_eq!(
            (
                canvas.luma(23, 30),
                canvas.luma(40, 30),
                canvas.luma(20, 20)
            ),
            (200, 200, 200)
        );

        // Blurred, the edge fades out and half opacity halves the darkening.
        let mut canvas = Canvas::new(64, 64, [200, 128, 128]);
        let soft = Shadow {
            blur: 8.0,
            opacity: 0.5,
            ..shadow
        };
        draw_shadow(&mut canvas.target(), None, (16, 16), rect, 0.0, &soft);
        // Its middle, 2 deviations from each edge, is about 91% covered.
        let middle = canvas.luma(32, 32);
        assert!((110..125).contains(&middle), "middle {middle}");
        let edge = canvas.luma(24, 32);
        assert!((120..190).contains(&edge), "edge {edge}");
        assert!(canvas.luma(20, 32) > canvas.luma(24, 32) && canvas.luma(20, 32) < 200);
        assert_eq!((canvas.luma(5, 5), canvas.luma(60, 60)), (200, 200));

        // The shadow takes the layer's alpha and its turn: the opaque left
        // half of a picture turned a quarter lands on top.
        let alpha: Vec<u8> = (0..16 * 16)
            .map(|i| if i % 16 < 8 { 255 } else { 0 })
            .collect();
        let mut canvas = Canvas::new(64, 64, [200, 128, 128]);
        let turned = Shadow {
            offset: [0.0, 0.0],
            ..shadow
        };
        draw_shadow(
            &mut canvas.target(),
            Some((&alpha, 16)),
            (16, 16),
            rect,
            std::f32::consts::FRAC_PI_2,
            &turned,
        );
        assert_eq!((canvas.luma(24, 18), canvas.luma(24, 29)), (16, 200));
        let shade = canvas.planes[1][9 * 32 + 12];
        assert_eq!(shade, 128);
    }

    #[test]
    fn a_mix_weighs_each_picture_and_keeps_a_lone_one_as_it_is() {
        let flat = |luma: u8, chroma: u8| {
            (
                [vec![luma; 6 * 5], vec![chroma; 3 * 3], vec![128; 3 * 3]],
                [6u32, 3, 3],
            )
        };
        fn layer<'a>(
            (planes, strides): &'a ([Vec<u8>; 3], [u32; 3]),
            alpha: Option<&'a [u8]>,
        ) -> Yuv420<'a> {
            Yuv420 {
                width: 6,
                height: 5,
                planes: [&planes[0], &planes[1], &planes[2]],
                strides: *strides,
                alpha: alpha.map(|alpha| (alpha, 6)),
            }
        }
        let (a, b) = (flat(40, 100), flat(80, 140));
        let mut mix = Mix::default();
        let mut out = crate::look::Picture::default();
        mix.start(6, 5, false);
        mix.add(&layer(&a, None), 3072);
        mix.add(&layer(&b, None), 1024);
        mix.finish(&mut out);
        assert_eq!(
            (out.planes[0][7], out.planes[1][4], out.planes[2][4]),
            (50, 110, 128)
        );
        assert!(out.alpha.is_none());
        // A picture of another size is left out.
        mix.add(
            &Yuv420 {
                width: 4,
                ..layer(&b, None)
            },
            1024,
        );
        mix.finish(&mut out);
        assert_eq!(out.planes[0][0], 50);

        let noisy: [Vec<u8>; 3] = [
            (0..30).map(|i| (i * 37 % 256) as u8).collect(),
            (0..9).map(|i| (i * 53 % 256) as u8).collect(),
            (0..9).map(|i| (i * 71 % 256) as u8).collect(),
        ];
        let alpha: Vec<u8> = (0..30).map(|i| (i * 91 % 256) as u8).collect();
        for transparent in [false, true] {
            mix.start(6, 5, transparent);
            mix.add(
                &layer(
                    &(noisy.clone(), [6, 3, 3]),
                    transparent.then_some(&alpha[..]),
                ),
                4096,
            );
            mix.finish(&mut out);
            assert_eq!(out.planes, noisy, "alone, a picture comes out unchanged");
            assert_eq!(out.alpha.as_deref(), transparent.then_some(&alpha[..]));
        }

        // A clear pixel lends no color, only its transparency.
        let clear = vec![0u8; 30];
        let solid = vec![255u8; 30];
        mix.start(6, 5, true);
        mix.add(&layer(&a, Some(&clear)), 2048);
        mix.add(&layer(&b, Some(&solid)), 2048);
        mix.finish(&mut out);
        assert_eq!((out.planes[0][3], out.planes[1][2]), (80, 140));
        assert_eq!(out.alpha.as_ref().unwrap()[3], 128);
        // Clear everywhere, colors mix as they are.
        mix.start(6, 5, true);
        mix.add(&layer(&a, Some(&clear)), 2048);
        mix.add(&layer(&b, Some(&clear)), 2048);
        mix.finish(&mut out);
        assert_eq!((out.planes[0][3], out.alpha.as_ref().unwrap()[3]), (60, 0));
    }

    #[test]
    fn a_pair_mixes_as_a_mix_of_the_two_does() {
        let (w, h) = (7u32, 5u32);
        let (cw, ch) = (4usize, 3usize);
        let plane = |seed: usize, len: usize| -> Vec<u8> {
            (0..len)
                .map(|i| ((i * 37 + seed * 101) % 256) as u8)
                .collect()
        };
        let pictures: Vec<[Vec<u8>; 4]> = (0..2)
            .map(|seed| {
                [
                    plane(seed, w as usize * h as usize),
                    plane(seed + 3, cw * ch),
                    plane(seed + 5, cw * ch),
                    plane(seed + 7, w as usize * h as usize),
                ]
            })
            .collect();
        let layer = |n: usize, alpha: bool| Yuv420 {
            width: w,
            height: h,
            planes: [&pictures[n][0], &pictures[n][1], &pictures[n][2]],
            strides: [w, cw as u32, cw as u32],
            alpha: alpha.then(|| (&pictures[n][3][..], w)),
        };
        let mut mix = Mix::default();
        let (mut one, mut other) = (
            crate::look::Picture::default(),
            crate::look::Picture::default(),
        );
        for (alpha_a, alpha_b) in [(false, false), (true, false), (false, true), (true, true)] {
            for weights in [(4096, 0), (3000, 1096), (1, 2), (0, 4096), (100, 156)] {
                let (a, b) = (layer(0, alpha_a), layer(1, alpha_b));
                mix_pair(&a, &b, weights, &mut one);
                mix.start(w, h, alpha_a || alpha_b);
                mix.add(&a, weights.0);
                mix.add(&b, weights.1);
                mix.finish(&mut other);
                assert_eq!(one.planes, other.planes, "{alpha_a} {alpha_b} {weights:?}");
                assert_eq!(one.alpha, other.alpha, "{alpha_a} {alpha_b} {weights:?}");
            }
        }
    }
}
