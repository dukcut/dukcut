//! CPU compositor that works directly on planar YUV.
//!
//! Y'CbCr is an affine transform of R'G'B', so scaling and alpha blending give
//! the same result in either space. Staying planar skips both color
//! conversions, which is what makes this path fast on machines without a GPU.

use rayon::prelude::*;

use crate::{Placement, Yuv420};

/// A mutable 8-bit planar YUV 4:2:0 picture to composite into.
pub struct Yuv420Mut<'a> {
    pub width: u32,
    pub height: u32,
    pub planes: [&'a mut [u8]; 3],
    pub strides: [u32; 3],
}

/// Converts a normalized R'G'B' color to BT.709 limited-range Y'CbCr.
pub fn rgb_to_yuv709(rgb: [f32; 3]) -> [u8; 3] {
    let [r, g, b] = rgb;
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

/// Fills `dst` with `background`, then draws `layer` scaled and positioned by
/// `placement` (bilinear filtering).
pub fn composite(
    dst: &mut Yuv420Mut<'_>,
    background: [u8; 3],
    layer: &Yuv420<'_>,
    placement: Placement,
) {
    let alpha = (placement.opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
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
        draw_plane(
            Plane {
                data: &mut *dst.planes[plane],
                stride: dst.strides[plane] as usize,
                width: dw as usize,
                height: dh as usize,
            },
            background[plane],
            Source {
                data: layer.planes[plane],
                stride: layer.strides[plane] as usize,
                width: sw as usize,
                height: sh as usize,
            },
            placement,
            alpha,
        );
    }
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
            let i = (s as usize).min(source.saturating_sub(2));
            (i as u32, ((s - i as f32) * 256.0).round() as u32)
        })
        .collect()
}

fn draw_plane(dst: Plane<'_>, background: u8, src: Source<'_>, placement: Placement, alpha: u32) {
    // Layer rectangle in destination pixels.
    let (w, h) = (dst.width as f32, dst.height as f32);
    let (lw, lh) = (placement.scale[0] * w, placement.scale[1] * h);
    let left = (placement.offset[0] + 1.0) * 0.5 * w - lw * 0.5;
    let top = (placement.offset[1] + 1.0) * 0.5 * h - lh * 0.5;
    let x0 = left.round().clamp(0.0, w) as usize;
    let x1 = (left + lw).round().clamp(0.0, w) as usize;
    let y0 = top.round().clamp(0.0, h) as usize;
    let y1 = (top + lh).round().clamp(0.0, h) as usize;
    let drawable = alpha > 0 && src.width > 1 && src.height > 1 && lw >= 1.0 && lh >= 1.0;
    let xs = if drawable {
        taps(x0, x1, left, lw, src.width)
    } else {
        Vec::new()
    };
    let ys = if drawable {
        taps(y0, y1, top, lh, src.height)
    } else {
        Vec::new()
    };

    dst.data
        .par_chunks_mut(dst.stride)
        .take(dst.height)
        .enumerate()
        .for_each(|(y, row)| {
            let row = &mut row[..dst.width];
            if !drawable || y < y0 || y >= y1 {
                row.fill(background);
                return;
            }
            row[..x0].fill(background);
            row[x1..].fill(background);
            let (sy, wy) = ys[y - y0];
            let upper = &src.data[sy as usize * src.stride..][..src.width];
            let lower = &src.data[(sy as usize + 1) * src.stride..][..src.width];
            for (out, &(sx, wx)) in row[x0..x1].iter_mut().zip(&xs) {
                let sx = sx as usize;
                let a = upper[sx] as u32 * (256 - wx) + upper[sx + 1] as u32 * wx;
                let b = lower[sx] as u32 * (256 - wx) + lower[sx + 1] as u32 * wx;
                let sample = (a * (256 - wy) + b * wy + (1 << 15)) >> 16;
                *out = if alpha == 256 {
                    sample as u8
                } else {
                    ((sample * alpha + background as u32 * (256 - alpha) + 128) >> 8) as u8
                };
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_the_layer_centered_over_the_background() {
        let (w, h) = (64usize, 36usize);
        let mut y = vec![0u8; w * h];
        let mut u = vec![0u8; w * h / 4];
        let mut v = vec![0u8; w * h / 4];
        let mut dst = Yuv420Mut {
            width: w as u32,
            height: h as u32,
            planes: [&mut y, &mut u, &mut v],
            strides: [w as u32, w as u32 / 2, w as u32 / 2],
        };
        let luma = vec![200u8; 32 * 18];
        let chroma = vec![90u8; 16 * 9];
        let layer = Yuv420 {
            width: 32,
            height: 18,
            planes: [&luma, &chroma, &chroma],
            strides: [32, 16, 16],
        };
        composite(
            &mut dst,
            [16, 128, 128],
            &layer,
            Placement {
                scale: [0.5, 0.5],
                ..Default::default()
            },
        );

        assert_eq!(y[0], 16, "corner is background");
        assert_eq!(y[(h / 2) * w + w / 2], 200, "center is the layer");
        assert_eq!(y[9 * w + 16], 200, "layer starts at its top-left corner");
        assert_eq!(y[8 * w + 16], 16, "row above the layer is background");
        assert_eq!(u[(h / 4) * (w / 2) + w / 4], 90);
        assert_eq!(u[0], 128);
    }

    #[test]
    fn half_opacity_blends_with_the_background() {
        let mut planes = [vec![0u8; 16 * 16], vec![0u8; 64], vec![0u8; 64]];
        let [y, u, v] = &mut planes;
        let mut dst = Yuv420Mut {
            width: 16,
            height: 16,
            planes: [y, u, v],
            strides: [16, 8, 8],
        };
        let luma = vec![200u8; 64];
        let chroma = vec![128u8; 16];
        let layer = Yuv420 {
            width: 8,
            height: 8,
            planes: [&luma, &chroma, &chroma],
            strides: [8, 4, 4],
        };
        composite(
            &mut dst,
            [100, 128, 128],
            &layer,
            Placement {
                opacity: 0.5,
                ..Default::default()
            },
        );
        assert_eq!(planes[0][8 * 16 + 8], 150);
    }
}
