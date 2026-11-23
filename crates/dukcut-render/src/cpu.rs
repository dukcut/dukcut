//! CPU compositor that works directly on planar YUV.
//!
//! Y'CbCr is an affine transform of R'G'B', so scaling and alpha blending give
//! the same result in either space. Staying planar skips both color
//! conversions, which is what makes this path fast on machines without a GPU.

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
}
