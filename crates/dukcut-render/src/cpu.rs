//! CPU compositor that works directly on planar YUV.
//!
//! Y'CbCr is an affine transform of R'G'B', so scaling and alpha blending give
//! the same result in either space. Staying planar skips both color
//! conversions, which is what makes this path fast on machines without a GPU.

use std::ops::Range;

use rayon::prelude::*;

use crate::Yuv420;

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

/// Draws `layer` stretched over `rect` (bilinear filtering), blended over what
/// the canvas already holds with `opacity` and the layer's own alpha, if any.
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
    let mut out = Vec::with_capacity(half_width * half_height);
    for row in 0..half_height {
        let (upper, lower) = (row * 2, (row * 2 + 1).min(height - 1));
        for column in 0..half_width {
            let (left, right) = (column * 2, (column * 2 + 1).min(width - 1));
            let sum = [upper, lower]
                .iter()
                .flat_map(|y| [left, right].map(|x| plane[y * stride + x] as u32))
                .sum::<u32>();
            out.push(((sum + 2) / 4) as u8);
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

fn draw_plane(dst: Plane<'_>, src: Source<'_>, mask: Option<Source<'_>>, rect: Rect, alpha: u32) {
    if src.width < 2 || src.height < 2 || rect.width < 1.0 || rect.height < 1.0 {
        return;
    }
    let (w, h) = (dst.width as f32, dst.height as f32);
    let x0 = rect.x.round().clamp(0.0, w) as usize;
    let x1 = (rect.x + rect.width).round().clamp(0.0, w) as usize;
    let y0 = rect.y.round().clamp(0.0, h) as usize;
    let y1 = (rect.y + rect.height).round().clamp(0.0, h) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let rows = dst
        .data
        .par_chunks_mut(dst.stride)
        .take(y1)
        .skip(y0)
        .enumerate();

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
        rows.for_each(|(row, out)| {
            let sy = ((y0 + row) as isize - top) as usize;
            let sx = (x0 as isize - left) as usize;
            out[x0..x1].copy_from_slice(&src.data[sy * src.stride + sx..][..x1 - x0]);
        });
        return;
    }

    let xs = taps(x0, x1, rect.x, rect.width, src.width);
    let ys = taps(y0, y1, rect.y, rect.height, src.height);
    rows.for_each(|(row, out)| {
        let (sy, wy) = ys[row];
        // The two source rows a destination row blends, for the picture and its mask.
        fn pair<'a>(plane: &Source<'a>, row: usize) -> (&'a [u8], &'a [u8]) {
            (
                &plane.data[row * plane.stride..][..plane.width],
                &plane.data[(row + 1) * plane.stride..][..plane.width],
            )
        }
        let sample = |(upper, lower): (&[u8], &[u8]), sx: usize, wx: u32| {
            let a = upper[sx] as u32 * (256 - wx) + upper[sx + 1] as u32 * wx;
            let b = lower[sx] as u32 * (256 - wx) + lower[sx + 1] as u32 * wx;
            (a * (256 - wy) + b * wy + (1 << 15)) >> 16
        };
        let picture = pair(&src, sy as usize);
        let mask = mask.as_ref().map(|mask| pair(mask, sy as usize));
        for (out, &(sx, wx)) in out[x0..x1].iter_mut().zip(&xs) {
            let value = sample(picture, sx as usize, wx);
            let alpha = match mask {
                Some(mask) => (sample(mask, sx as usize, wx) * alpha + 127) / 255,
                None => alpha,
            };
            *out = if alpha == 256 {
                value as u8
            } else {
                ((value * alpha + *out as u32 * (256 - alpha) + 128) >> 8) as u8
            };
        }
    });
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

    /// The point of the unturned rectangle that lands on the center of
    /// pixel `(x, y)`, measured from its top-left corner, and how much of
    /// that pixel the rectangle covers.
    fn local(&self, x: usize, y: usize) -> ([f32; 2], f32) {
        let dx = x as f32 + 0.5 - self.center[0];
        let dy = y as f32 + 0.5 - self.center[1];
        // Turning back: clockwise on screen is counterclockwise undone.
        let u = dx * self.cos + dy * self.sin;
        let v = -dx * self.sin + dy * self.cos;
        // Distance to the nearest edge along each axis gives a one-pixel
        // soft edge, which keeps turned edges from looking jagged.
        let cover = (self.half[0] - u.abs() + 0.5).clamp(0.0, 1.0)
            * (self.half[1] - v.abs() + 0.5).clamp(0.0, 1.0);
        ([u + self.half[0], v + self.half[1]], cover)
    }
}

/// The bilinear sample of `src` at `at`, in source pixels from its
/// top-left corner (pixel centers sit at `n + 0.5`).
fn sample(src: &Source<'_>, at: [f32; 2]) -> f32 {
    let x = (at[0] - 0.5).clamp(0.0, (src.width - 1) as f32);
    let y = (at[1] - 0.5).clamp(0.0, (src.height - 1) as f32);
    // A plane one pixel wide or tall has no neighbour to blend with.
    let (i, j) = (
        (x as usize).min(src.width.saturating_sub(2)),
        (y as usize).min(src.height.saturating_sub(2)),
    );
    let (right, below) = ((i + 1).min(src.width - 1), (j + 1).min(src.height - 1));
    let (fx, fy) = (x - i as f32, y - j as f32);
    let at = |column: usize, row: usize| src.data[row * src.stride + column] as f32;
    let upper = at(i, j) + (at(right, j) - at(i, j)) * fx;
    let lower = at(i, below) + (at(right, below) - at(i, below)) * fx;
    upper + (lower - upper) * fy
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
        dst.planes[plane]
            .par_chunks_mut(dst.strides[plane] as usize)
            .take(rows.end)
            .skip(rows.start)
            .enumerate()
            .for_each(|(row, out)| {
                let y = rows.start + row;
                for x in turn.row_span(y, &columns) {
                    let (at, cover) = turn.local(x, y);
                    if cover <= 0.0 {
                        continue;
                    }
                    let at = [at[0] * step[0], at[1] * step[1]];
                    let alpha = cover
                        * opacity
                        * mask.as_ref().map_or(1.0, |mask| sample(mask, at) / 255.0);
                    let value = sample(&src, at);
                    let old = out[x] as f32;
                    out[x] = (old + (value - old) * alpha).round() as u8;
                }
            });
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
    let mut ink = vec![0f32; w * h];
    ink.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in local.row_span(y, &(0..w)) {
            let (at, cover) = local.local(x, y);
            if cover > 0.0 {
                let at = [at[0] * step[0], at[1] * step[1]];
                row[x] = cover * mask.as_ref().map_or(1.0, |mask| sample(mask, at) / 255.0);
            }
        }
    });
    if radius > 0 {
        for _ in 0..3 {
            ink.par_chunks_mut(w).for_each(|row| box_blur(row, radius));
        }
        blur_columns(&mut ink, w, radius);
    }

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
        dst.planes[plane]
            .par_chunks_mut(dst.strides[plane] as usize)
            .take(rows.end as usize)
            .skip(rows.start as usize)
            .enumerate()
            .for_each(|(row, out)| {
                let y = (rows.start + row as i64 - py) as usize;
                for x in columns.clone() {
                    let bx = (x - px) as usize;
                    let share = match shift {
                        0 => ink[y * w + bx],
                        _ => {
                            let (bx, by) = (bx * 2, y * 2);
                            (ink[by * w + bx]
                                + ink[by * w + bx + 1]
                                + ink[(by + 1) * w + bx]
                                + ink[(by + 1) * w + bx + 1])
                                / 4.0
                        }
                    };
                    let alpha = share * opacity;
                    if alpha > 0.0 {
                        let old = out[x as usize] as f32;
                        out[x as usize] = (old + (color - old) * alpha).round() as u8;
                    }
                }
            });
    }
}

/// Three [`box_blur`] passes down the columns of `values`, rows `width`
/// long. Bands of columns are blurred side by side, each adding and taking
/// away whole rows of the band so memory is read in order.
fn blur_columns(values: &mut [f32], width: usize, radius: usize) {
    const BAND: usize = 64;
    let height = values.len() / width;
    let scale = 1.0 / (2 * radius + 1) as f32;
    let source = &*values;
    let bands: Vec<(usize, Vec<f32>)> = (0..width)
        .step_by(BAND)
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|left| {
            let band = BAND.min(width - left);
            let mut current: Vec<f32> = (0..height)
                .flat_map(|y| &source[y * width + left..][..band])
                .copied()
                .collect();
            let mut next = vec![0f32; band * height];
            let mut sum = vec![0f32; band];
            for _ in 0..3 {
                let row = |y: usize| &current[y * band..][..band];
                sum.fill(0.0);
                for y in 0..radius.min(height) {
                    sum.iter_mut().zip(row(y)).for_each(|(s, v)| *s += v);
                }
                for (y, out) in next.chunks_exact_mut(band).enumerate() {
                    if y + radius < height {
                        sum.iter_mut()
                            .zip(row(y + radius))
                            .for_each(|(s, v)| *s += v);
                    }
                    if y > radius {
                        sum.iter_mut()
                            .zip(row(y - radius - 1))
                            .for_each(|(s, v)| *s -= v);
                    }
                    out.iter_mut().zip(&sum).for_each(|(o, s)| *o = s * scale);
                }
                std::mem::swap(&mut current, &mut next);
            }
            (left, current)
        })
        .collect();
    for (left, band) in bands {
        let size = band.len() / height;
        for (y, row) in band.chunks_exact(size).enumerate() {
            values[y * width + left..][..size].copy_from_slice(row);
        }
    }
}

/// Replaces each value with the mean of those up to `radius` away, counting
/// what lies past the ends as 0.
fn box_blur(values: &mut [f32], radius: usize) {
    let original = values.to_vec();
    let scale = 1.0 / (2 * radius + 1) as f32;
    let mut sum: f32 = original.iter().take(radius).sum();
    for (i, out) in values.iter_mut().enumerate() {
        if let Some(entering) = original.get(i + radius) {
            sum += entering;
        }
        if i > radius {
            sum -= original[i - radius - 1];
        }
        *out = sum * scale;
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
}
