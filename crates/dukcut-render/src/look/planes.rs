//! A picture's planes as numbers, for the effects that move or spread its
//! samples, and how to read one between its samples.

use rayon::prelude::*;

use super::{PARALLEL_WORK, Picture, code, grow};

/// One plane of a picture as numbers.
pub(super) struct Plane<'p> {
    pub values: &'p mut Vec<f32>,
    pub width: usize,
    pub height: usize,
    /// Pixels of the picture one sample spans each way: 1 for luma, 2 for
    /// chroma. Sample `i` is centred `step × (i + 0.5)` pixels from the
    /// picture's edge.
    pub step: f32,
}

impl Plane<'_> {
    /// The sample position of a point `at` pixels from the picture's
    /// top left corner.
    pub fn index(&self, at: [f32; 2]) -> [f32; 2] {
        at.map(|v| v / self.step - 0.5)
    }
}

/// Runs `filter` over every plane of `picture` as numbers. A picture
/// without transparency keeps its edges: `filter` should repeat the edge
/// samples outward, as [`sample`] does. One with transparency first grows
/// by `margin` clear pixels on each side (an even number), and its colors
/// are weighted by opacity, as [`super::blur`] does, so that clear pixels
/// do not tint what spreads; `filter` then also runs over the opacity of
/// the luma samples and of each chroma sample's block. Returns the growth.
pub(super) fn spread(picture: &mut Picture, margin: usize, filter: impl Fn(Plane<'_>)) -> u32 {
    if picture.width == 0 || picture.height == 0 {
        return 0;
    }
    if picture.alpha.is_none() {
        let (w, h) = (picture.width as usize, picture.height as usize);
        let (cw, ch) = picture.chroma_size();
        for (p, plane) in picture.planes.iter_mut().enumerate() {
            let (width, height, step) = if p == 0 { (w, h, 1.0) } else { (cw, ch, 2.0) };
            let mut values: Vec<f32> = plane[..width * height].iter().map(|&v| v as f32).collect();
            filter(Plane {
                values: &mut values,
                width,
                height,
                step,
            });
            for (out, value) in plane.iter_mut().zip(&values) {
                *out = code(*value, 0.0, 255.0);
            }
        }
        return 0;
    }

    debug_assert!(margin.is_multiple_of(2));
    if margin > 0 {
        grow(picture, margin);
    }
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    let alpha = picture.alpha.as_mut().expect("checked above");
    let mut opacity: Vec<f32> = alpha.iter().map(|&a| a as f32).collect();
    let mut block_opacity = block_means(&opacity, w, h);
    let weighted = |plane: &[u8], weights: &[f32]| -> Vec<f32> {
        plane
            .iter()
            .zip(weights)
            .map(|(&v, &a)| v as f32 * a)
            .collect()
    };
    let mut colors = [
        weighted(&picture.planes[0], &opacity),
        weighted(&picture.planes[1], &block_opacity),
        weighted(&picture.planes[2], &block_opacity),
    ];
    fn plane(values: &mut Vec<f32>, (width, height): (usize, usize), step: f32) -> Plane<'_> {
        Plane {
            values,
            width,
            height,
            step,
        }
    }
    filter(plane(&mut opacity, (w, h), 1.0));
    filter(plane(&mut block_opacity, (cw, ch), 2.0));
    for (p, color) in colors.iter_mut().enumerate() {
        match p {
            0 => filter(plane(color, (w, h), 1.0)),
            _ => filter(plane(color, (cw, ch), 2.0)),
        }
        let (weights, empty, high) = match p {
            0 => (&opacity, 16, 235.0),
            _ => (&block_opacity, 128, 240.0),
        };
        for ((out, &sum), &weight) in picture.planes[p].iter_mut().zip(color.iter()).zip(weights) {
            // Where nothing is left to see, the color does not matter.
            *out = match weight > 1e-3 {
                true => code(sum / weight, 16.0, high),
                false => empty,
            };
        }
    }
    for (out, &value) in alpha.iter_mut().zip(&opacity) {
        *out = code(value, 0.0, 255.0);
    }
    margin as u32
}

/// The mean of each 2×2 block of a `w`×`h` plane: one value per chroma
/// sample.
pub(super) fn block_means(values: &[f32], w: usize, h: usize) -> Vec<f32> {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![0f32; cw * ch];
    for (n, out) in out.iter_mut().enumerate() {
        let (x, y) = (n % cw * 2, n / cw * 2);
        let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
        *out = (values[y * w + x] + values[y * w + x1] + values[y1 * w + x] + values[y1 * w + x1])
            / 4.0;
    }
    out
}

/// The value of a `width`×`height` plane at sample position `(x, y)`,
/// interpolated bilinearly between its four nearest samples. Past the
/// edges the edge samples repeat.
#[inline]
pub fn sample(values: &[f32], width: usize, height: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (width - 1) as f32);
    let y = y.clamp(0.0, (height - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (top, bottom) = (&values[y0 * width..], &values[y1 * width..]);
    let upper = top[x0] + (top[x1] - top[x0]) * fx;
    let lower = bottom[x0] + (bottom[x1] - bottom[x0]) * fx;
    upper + (lower - upper) * fy
}

/// Fills `out`, a `width`×`height` plane, row by row: `row(y, line)`
/// writes row `y`. Rows are shared out among threads when there are many.
pub(super) fn by_rows(
    out: &mut [f32],
    width: usize,
    height: usize,
    row: impl Fn(usize, &mut [f32]) + Sync,
) {
    let out = &mut out[..width * height];
    match width * height < PARALLEL_WORK {
        true => out
            .chunks_mut(width)
            .enumerate()
            .for_each(|(y, line)| row(y, line)),
        false => out
            .par_chunks_mut(width)
            .enumerate()
            .for_each(|(y, line)| row(y, line)),
    }
}

/// The two samples of a line of `count` that position `at` falls between,
/// and how far it is from the first toward the second. Past the ends, the
/// end sample.
pub(super) fn between(at: f32, count: usize) -> (usize, usize, f32) {
    let at = at.clamp(0.0, (count - 1) as f32);
    let first = at as usize;
    (first, (first + 1).min(count - 1), at - first as f32)
}
