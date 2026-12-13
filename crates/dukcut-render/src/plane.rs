//! Perspective projection of a textured rectangle. Intersect each camera ray
//! with the plane so even a rectangle crossing the eye has a finite image.
use crate::{Yuv420, cpu::Rect, text::Sprite};
use rayon::prelude::*;

type V = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    pub tilt: [f32; 2],
    pub camera_tilt: [f32; 2],
    pub camera_xy: [f32; 2],
    pub distance: f32,
    pub near: f32,
    pub focal: f32,
    pub anchor: [f32; 2],
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn rotate(mut v: V, i: usize, j: usize, angle: f32) -> V {
    let (s, c) = angle.sin_cos();
    (v[i], v[j]) = (c * v[i] - s * v[j], s * v[i] + c * v[j]);
    v
}

struct Geometry {
    u: V,
    v: V,
    n: V,
    center: V,
    corners: [V; 4],
}

impl Projection {
    fn geometry(self, rect: Rect, roll: f32, size: (u32, u32)) -> Geometry {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let view = |v| {
            rotate(
                rotate(v, 2, 0, -self.camera_tilt[1]),
                1,
                2,
                -self.camera_tilt[0],
            )
        };
        let tilt = |v| rotate(rotate(v, 1, 2, self.tilt[0]), 2, 0, self.tilt[1]);
        let axis = |v| view(tilt(rotate(v, 0, 1, roll)));
        let (u, v, n) = (axis([1., 0., 0.]), axis([0., 1., 0.]), axis([0., 0., 1.]));
        let pivot = rotate(
            [
                self.anchor[0] * rect.width / 2.,
                self.anchor[1] * rect.height / 2.,
                0.,
            ],
            0,
            1,
            roll,
        );
        let moved = tilt(pivot);
        let center = view([
            rect.x + (rect.width - w) / 2. - self.camera_xy[0] * h + pivot[0] - moved[0],
            rect.y + (rect.height - h) / 2. - self.camera_xy[1] * h + pivot[1] - moved[1],
            self.distance * h - moved[2],
        ]);
        let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[x, y]| {
            [0, 1, 2].map(|i| center[i] + u[i] * rect.width * x + v[i] * rect.height * y)
        });
        Geometry {
            u,
            v,
            n,
            center,
            corners,
        }
    }

    /// Corner travel in screen pixels for adaptive shutter sampling. Clamp
    /// to the near plane to keep rays through the eye finite.
    pub fn screen_corners(self, rect: Rect, roll: f32, size: (u32, u32)) -> [[f64; 2]; 4] {
        let h = size.1 as f32;
        self.geometry(rect, roll, size).corners.map(|[x, y, z]| {
            let scale = self.focal * h / z.max(self.near * h);
            [(x * scale) as f64, (y * scale) as f64]
        })
    }

    /// Project onto an even-aligned window of the output. The result is a
    /// straight-alpha layer for the regular shadow, matte and blend passes.
    pub fn project(
        self,
        src: &Yuv420<'_>,
        rect: Rect,
        roll: f32,
        size: (u32, u32),
    ) -> Option<(Sprite, Rect)> {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let Geometry {
            u,
            v,
            n,
            center,
            corners,
        } = self.geometry(rect, roll, size);
        let (near, f) = (self.near * h, self.focal * h);
        if corners.iter().all(|p| p[2] < near) {
            return None;
        }
        // A near-plane crossing may cover the entire screen. Otherwise the
        // four projected corners bound all samples.
        let (mut low, mut high) = ([0, 0], [size.0, size.1]);
        if corners.iter().all(|p| p[2] >= near) {
            for i in 0..2 {
                let screen = [w, h][i];
                let coords = corners.map(|p| screen / 2. + f * p[i] / p[2]);
                low[i] = (coords.into_iter().fold(screen, f32::min) as u32) & !1;
                high[i] = (coords.into_iter().fold(0., f32::max).min(screen).ceil() as u32)
                    .div_ceil(2)
                    * 2;
            }
        }
        if low[0] >= high[0] || low[1] >= high[1] {
            return None;
        }
        let (width, height) = (high[0] - low[0], high[1] - low[1]);
        let count = width as usize * height as usize;
        let mut alpha = vec![0; count];
        let mut luma = vec![16; count];
        let mut cb = vec![128; count / 4];
        let mut cr = cb.clone();
        let (cn, cu, cv) = (dot(center, n), dot(center, u), dot(center, v));
        // One independent pair of luma rows per chroma row. Keep the
        // interpolation order identical for single and multi-thread draws.
        let stride = width as usize;
        let draw = |row: usize, alpha: &mut [u8], luma: &mut [u8], cb: &mut [u8], cr: &mut [u8]| {
            let j = 2 * row as u32;
            for i in (0..width).step_by(2) {
                let mut chroma = [0.; 3];
                for dy in 0..2 {
                    for dx in 0..2 {
                        let ray = [
                            (low[0] + i + dx) as f32 + 0.5 - w / 2.,
                            (low[1] + j + dy) as f32 + 0.5 - h / 2.,
                            f,
                        ];
                        let t = cn / dot(ray, n);
                        if t * f < near || !t.is_finite() {
                            continue;
                        }
                        let x = (t * dot(ray, u) - cu) / rect.width + 0.5;
                        let y = (t * dot(ray, v) - cv) / rect.height + 0.5;
                        if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
                            continue;
                        }
                        let [a, l, b, r] = sample(src, x, y);
                        if a > 0. {
                            let k = (dy * width + i + dx) as usize;
                            alpha[k] = a.round() as u8;
                            luma[k] = (l / a).round() as u8;
                            chroma[0] += a;
                            chroma[1] += b;
                            chroma[2] += r;
                        }
                    }
                }
                if chroma[0] > 0. {
                    let k = (i / 2) as usize;
                    cb[k] = (chroma[1] / chroma[0]).round() as u8;
                    cr[k] = (chroma[2] / chroma[0]).round() as u8;
                }
            }
        };
        if count >= 65536 && rayon::current_num_threads() > 1 {
            alpha
                .par_chunks_mut(stride * 2)
                .zip(luma.par_chunks_mut(stride * 2))
                .zip(cb.par_chunks_mut(stride / 2))
                .zip(cr.par_chunks_mut(stride / 2))
                .enumerate()
                .with_min_len(8)
                .for_each(|(row, (((a, y), u), v))| draw(row, a, y, u, v));
        } else {
            alpha
                .chunks_mut(stride * 2)
                .zip(luma.chunks_mut(stride * 2))
                .zip(cb.chunks_mut(stride / 2))
                .zip(cr.chunks_mut(stride / 2))
                .enumerate()
                .for_each(|(row, (((a, y), u), v))| draw(row, a, y, u, v));
        }
        Some((
            Sprite::from_planes(width, height, [luma, cb, cr], alpha),
            Rect {
                x: low[0] as f32,
                y: low[1] as f32,
                width: width as f32,
                height: height as f32,
            },
        ))
    }
}

// Bilinear filtering in premultiplied color avoids dark fringes on cutouts.
fn sample(src: &Yuv420<'_>, x: f32, y: f32) -> [f32; 4] {
    let taps = |v: f32, len: u32| {
        let x = (v * len as f32 - 0.5).max(0.);
        let i = x as u32;
        [(i, 1. - x.fract()), ((i + 1).min(len - 1), x.fract())]
    };
    let mut out = [0.; 4];
    for (j, wy) in taps(y, src.height) {
        for (i, wx) in taps(x, src.width) {
            let a = src
                .alpha
                .map_or(255, |(data, stride)| data[(j * stride + i) as usize])
                as f32
                * wx
                * wy;
            out[0] += a;
            for p in 0..3 {
                let shift = usize::from(p > 0);
                out[p + 1] += a * src.planes[p]
                    [((j >> shift) * src.strides[p] + (i >> shift)) as usize]
                    as f32;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Projection {
        Projection {
            tilt: [0.; 2],
            camera_tilt: [0.; 2],
            camera_xy: [0.; 2],
            distance: 1.,
            near: 0.01,
            focal: 1.,
            anchor: [0.; 2],
        }
    }

    #[test]
    fn parallel_rows_match_serial_projection_with_alpha_and_tilt() {
        let source = Sprite::solid(
            320,
            240,
            [250, 95, 42],
            (0..320 * 240).map(|p| (p % 237) as u8).collect(),
        );
        let mut projection = camera();
        projection.tilt = [0.14, -0.24];
        let draw = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| {
                    let rect = Rect {
                        x: 15.,
                        y: 20.,
                        width: 450.,
                        height: 350.,
                    };
                    projection
                        .project(&source.layer(), rect, 0.15, (480, 380))
                        .unwrap()
                        .0
                })
        };
        let (a, b) = (draw(1), draw(3));
        assert!(a.width * a.height >= 65536);
        assert_eq!(a.layer().planes, b.layer().planes);
        assert_eq!(a.layer().alpha, b.layer().alpha);
    }

    #[test]
    fn perspective_preserves_straight_color_at_transparent_edges() {
        let src = Yuv420 {
            width: 2,
            height: 2,
            planes: [&[235, 16, 235, 16], &[128], &[128]],
            strides: [2, 1, 1],
            alpha: Some((&[255, 0, 255, 0], 2)),
        };
        let rect = Rect {
            x: 0.,
            y: 0.,
            width: 8.,
            height: 8.,
        };
        let (sprite, _) = camera().project(&src, rect, 0., (8, 8)).unwrap();
        for x in 2..6 {
            assert!((1..255).contains(&sprite.alpha_at(x, 4)));
            assert_eq!(sprite.layer().planes[0][32 + x as usize], 235);
        }
    }

    #[test]
    fn a_tilt_keeps_the_pivot_and_clips_the_near_edge() {
        let source = Sprite::solid(8, 8, [255; 3], vec![255; 64]);
        let rect = Rect {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 100.,
        };
        let mut p = camera();
        p.tilt = [0., std::f32::consts::FRAC_PI_4];
        p.near = 1.;
        let (half, placed) = p.project(&source.layer(), rect, 0., (100, 100)).unwrap();
        assert_eq!(placed.x, 0.);
        assert_eq!(half.alpha_at(40, 50), 255);
        assert_eq!(half.alpha_at(60, 50), 0);
        p.anchor = [1., 0.];
        let (whole, placed) = p.project(&source.layer(), rect, 0., (100, 100)).unwrap();
        assert_eq!(placed.x + placed.width, 100.);
        assert_eq!(whole.alpha_at(whole.width - 1, 50 - placed.y as u32), 255);
    }
}
