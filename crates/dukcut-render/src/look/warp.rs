//! Effects that move a picture's samples: lens distortion and the RGB
//! split.

use rayon::prelude::*;

use super::planes::{between, by_rows, sample, spread};
use super::{PARALLEL_WORK, Picture, code, grow};

/// Bends the picture like a lens about its center, `amount` from -1 to 1.
/// Positive is barrel distortion, a bulge: the middle grows and lines
/// bow outward, its corners staying where they are. Negative is
/// pincushion, a pinch: the middle shrinks and lines bow inward. Distances
/// are measured from the center as fractions of half the diagonal, so
/// circles stay circles; the picture is read bilinearly, colors weighted
/// by opacity when it has transparency.
///
/// A picture without transparency keeps the frame covered: everything it
/// shows comes from inside the picture, a pinch enlarging it just enough
/// that the middles of its shorter sides stay where they are. One with
/// transparency (text, a shape) is never cut: a bulge grows it by enough
/// clear pixels for what swells past its edges, which is returned, and a
/// pinch keeps its corners where they are and draws the rest in, leaving
/// clear space around it.
pub fn lens(picture: &mut Picture, amount: f32) -> u32 {
    let k = amount.clamp(-1.0, 1.0);
    if k.is_nan() || k.abs() < 1e-4 || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let (w, h) = (picture.width as f32, picture.height as f32);
    let transparent = picture.alpha.is_some();
    let diagonal = (w * w + h * h) / 4.0;
    // The middle of a shorter side, as a fraction of half the diagonal;
    // with transparency, the corners stay instead.
    let near = match transparent {
        false => w.min(h) * w.min(h) / 4.0 / diagonal,
        true => 1.0,
    };
    // How much nearer the center each point reads the picture, by its
    // squared distance from it.
    let scale = move |r2: f32| match (k > 0.0, transparent) {
        (true, _) => 1.0 - k + k * r2,
        (false, false) => (1.0 - k * near) / (1.0 - k * r2),
        // Past the corners, where nothing of the picture is, the pinch
        // would turn back inward: it stops there.
        (false, true) => ((1.0 - k) / (1.0 - k * r2)).max(1.0),
    };
    // Clear pixels all round, so that what is read past the picture is
    // clear, and as many as a bulge pushes its edges out.
    let margin = match transparent {
        true => (swelling(k, w, h).ceil() as usize + 2).div_ceil(2) * 2,
        false => 0,
    };
    let center = [w / 2.0 + margin as f32, h / 2.0 + margin as f32];
    spread(picture, margin, |plane| {
        let from = plane.values.clone();
        let (pw, ph, step) = (plane.width, plane.height, plane.step);
        by_rows(plane.values, pw, ph, |y, line| {
            let dy = step * (y as f32 + 0.5) - center[1];
            for (x, out) in line.iter_mut().enumerate() {
                let dx = step * (x as f32 + 0.5) - center[0];
                let g = scale((dx * dx + dy * dy) / diagonal);
                let [sx, sy] = [center[0] + dx * g, center[1] + dy * g].map(|v| v / step - 0.5);
                *out = sample(&from, pw, ph, sx, sy);
            }
        });
    })
}

/// How many pixels a bulge of `k` pushes the edges of a `w`×`h` picture
/// past where they were, at most: the point of each edge at distance `ρ`
/// from the center (in half diagonals) shows at the `r` where
/// `r × (1 − k + k r²) = ρ`. Nothing for a pinch.
fn swelling(k: f32, w: f32, h: f32) -> f32 {
    if k <= 0.0 {
        return 0.0;
    }
    let half = (w * w + h * h).sqrt() / 2.0;
    let shown = |rho: f32| {
        // Bisection: the map rises from 0 and reaches 1 at the corners.
        let (mut low, mut high) = (rho, 1.0f32);
        for _ in 0..40 {
            let r = (low + high) / 2.0;
            match r * (1.0 - k + k * r * r) < rho {
                true => low = r,
                false => high = r,
            }
        }
        (low + high) / 2.0
    };
    let mut most = 0f32;
    for n in 0..=64 {
        let t = n as f32 / 64.0 - 0.5;
        // Along the top and bottom, then the sides, from the center.
        for (x, y) in [(t * w, h / 2.0), (w / 2.0, t * h)] {
            let rho = x.hypot(y) / half;
            let out = shown(rho) / rho;
            most = most
                .max(x.abs() * out - w / 2.0)
                .max(y.abs() * out - h / 2.0);
        }
    }
    most
}

/// Organic turbulent displacement, see [`displace`]. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Displace {
    /// Maximum displacement distance in pixels of the picture.
    pub amount: f32,
    /// Wavelength of the displacement noise in pixels of the picture.
    pub size: f32,
    pub seed: u32,
    /// Pattern index (steps when `hold > 0` and `speed == 0`).
    pub pattern: i64,
    /// Continuous evolution offset in noise cycles.
    pub evolution: f32,
}

impl Displace {
    pub fn is_neutral(&self) -> bool {
        self.amount.is_nan() || self.amount <= 0.0
    }
}

/// Warps `picture` smoothly using deterministic 2-octave 2D value noise:
/// ideal for hand-drawn animation line boil, organic woodblock edges, heat
/// shimmer, or water ripple. Transparent pictures grow on every side by
/// enough clear pixels that displaced outlines are never clipped.
pub fn displace(picture: &mut Picture, spec: &Displace) -> u32 {
    if spec.is_neutral() || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let amount = spec.amount.max(0.0);
    let size = if spec.size.is_finite() {
        spec.size.max(2.0)
    } else {
        32.0
    };
    let evolution = if spec.evolution.is_finite() {
        spec.evolution
    } else {
        0.0
    };
    let transparent = picture.alpha.is_some();
    let margin = match transparent {
        true => (amount.ceil() as usize + 2).div_ceil(2) * 2,
        false => 0,
    };
    let base_key =
        mix64(mix64((spec.seed as u64) ^ 0x6469_7370_6c61_6365) ^ mix64(spec.pattern as u64));
    let key_x = mix64(base_key ^ 0x1111_2222_3333_4444);
    let key_y = mix64(base_key ^ 0x5555_6666_7777_8888);
    let inv_size = 1.0 / size;
    let margin_f = margin as f32;
    let drift_x = evolution * 0.35;
    let drift_y = -evolution;
    spread(picture, margin, |plane| {
        let from = plane.values.clone();
        let (pw, ph, step) = (plane.width, plane.height, plane.step);
        by_rows(plane.values, pw, ph, |y, line| {
            let py = step * (y as f32 + 0.5) - margin_f;
            let v = py * inv_size + drift_y;
            for (x, out) in line.iter_mut().enumerate() {
                let px = step * (x as f32 + 0.5) - margin_f;
                let u = px * inv_size + drift_x;
                let dx = fbm2(key_x, u, v) * amount;
                let dy = fbm2(key_y, u, v) * amount;
                let sx = (step * (x as f32 + 0.5) + dx) / step - 0.5;
                let sy = (step * (y as f32 + 0.5) + dy) / step - 0.5;
                *out = sample(&from, pw, ph, sx, sy);
            }
        });
    })
}

/// Two-octave smooth 2D value noise in `[-1, 1]`.
#[inline]
fn fbm2(key: u64, u: f32, v: f32) -> f32 {
    let n1 = value_noise2(key, u, v);
    let n2 = value_noise2(key ^ 0x9e37_79b9_7f4a_7c15, u * 2.03 + 11.7, v * 2.03 - 7.3);
    n1 * 0.72 + n2 * 0.28
}

/// Quintic-interpolated 2D lattice noise in `[-1, 1]`.
#[inline]
fn value_noise2(key: u64, x: f32, y: f32) -> f32 {
    let xi = x.floor() as i64;
    let yi = y.floor() as i64;
    let fx = x - xi as f32;
    let fy = y - yi as f32;
    let ux = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
    let uy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);
    let a = lattice(key, xi, yi);
    let b = lattice(key, xi + 1, yi);
    let c = lattice(key, xi, yi + 1);
    let d = lattice(key, xi + 1, yi + 1);
    let top = a + (b - a) * ux;
    let bottom = c + (d - c) * ux;
    top + (bottom - top) * uy
}

#[inline]
fn lattice(key: u64, x: i64, y: i64) -> f32 {
    let h = mix64(key ^ mix64(x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (y as u64));
    // Map top 24 bits evenly to [-1, 1].
    ((h >> 40) as f32) * (2.0 / 16_777_215.0) - 1.0
}

#[inline]
fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Red and blue pulled apart, as by a cheap lens: each moves `distance`
/// pixels of the picture, red along `angle` and blue the opposite way;
/// green stays. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Split {
    pub distance: f32,
    /// Degrees clockwise from pointing right.
    pub angle: f32,
}

impl Split {
    pub fn is_neutral(&self) -> bool {
        self.distance.is_nan() || self.distance <= 0.0
    }
}

/// Shifts the picture's red and blue apart, see [`Split`]. Each pixel goes
/// to R'G'B' with its chroma read between the half-size samples, as the
/// chroma key does; red and blue are read bilinearly where they come from;
/// luma and chroma are made again as [`super::tone`] makes them, each
/// block's chroma the mean of its pixels'. A flat picture stays as it is. A
/// picture without transparency repeats its edges; one with transparency
/// grows by enough clear pixels for its fringes, which is returned, and a
/// pixel is as opaque as the most opaque of the three places it reads.
pub fn rgb_split(picture: &mut Picture, split: &Split) -> u32 {
    let distance = split.distance;
    if split.is_neutral() || !distance.is_finite() || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let margin = match picture.alpha {
        Some(_) => (distance.ceil() as usize + 2).div_ceil(2) * 2,
        None => 0,
    };
    if margin > 0 {
        grow(picture, margin);
    }
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    let (sin, cos) = split.angle.to_radians().sin_cos();
    let (dx, dy) = (distance * cos, distance * sin);
    let ([red, green, blue], opacity) = channels(picture);
    // Red reads `(dx, dy)` back, blue as far ahead.
    let (behind, ahead) = (Shift::new(-dx, -dy, w, h), Shift::new(dx, dy, w, h));
    let rows = |cy: usize,
                lumas: &mut [u8],
                us: &mut [u8],
                vs: &mut [u8],
                mut alpha: Option<&mut [u8]>| {
        let lines = lumas.len() / w;
        let mut block = vec![[0f32; 3]; cw];
        for line in 0..lines {
            let y = 2 * cy + line;
            let (red_rows, blue_rows) = (behind.rows(y), ahead.rows(y));
            for x in 0..w {
                let at = y * w + x;
                let (mut r, mut g, mut b) = (
                    behind.read(&red, red_rows, x),
                    green[at],
                    ahead.read(&blue, blue_rows, x),
                );
                let mut a = 1.0;
                if let Some(o) = &opacity {
                    a = o[at]
                        .max(behind.read(o, red_rows, x))
                        .max(ahead.read(o, blue_rows, x));
                    let unweighted = if a > 1e-3 { 1.0 / a } else { 0.0 };
                    (r, g, b) = (r * unweighted, g * unweighted, b * unweighted);
                }
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                lumas[line * w + x] = match a > 1e-3 {
                    true => code(16.0 + 219.0 * luma, 16.0, 235.0),
                    false => 16,
                };
                if let Some(alpha) = alpha.as_deref_mut() {
                    alpha[line * w + x] = code(a * 255.0, 0.0, 255.0);
                }
                let sum = &mut block[x / 2];
                sum[0] += (b - luma) / 1.8556 * a;
                sum[1] += (r - luma) / 1.5748 * a;
                sum[2] += a;
            }
        }
        for (cx, [cb, cr, weight]) in block.into_iter().enumerate() {
            (us[cx], vs[cx]) = match weight > 1e-3 {
                true => (
                    code(128.0 + 224.0 * cb / weight, 16.0, 240.0),
                    code(128.0 + 224.0 * cr / weight, 16.0, 240.0),
                ),
                false => (128, 128),
            };
        }
    };
    let [y, u, v] = &mut picture.planes;
    let (y, u, v) = (&mut y[..w * h], &mut u[..cw * ch], &mut v[..cw * ch]);
    let parallel = w * h >= PARALLEL_WORK;
    match picture.alpha.as_deref_mut() {
        None if parallel => y
            .par_chunks_mut(2 * w)
            .zip(u.par_chunks_mut(cw).zip(v.par_chunks_mut(cw)))
            .enumerate()
            .for_each(|(cy, (l, (u, v)))| rows(cy, l, u, v, None)),
        None => y
            .chunks_mut(2 * w)
            .zip(u.chunks_mut(cw).zip(v.chunks_mut(cw)))
            .enumerate()
            .for_each(|(cy, (l, (u, v)))| rows(cy, l, u, v, None)),
        Some(alpha) if parallel => y
            .par_chunks_mut(2 * w)
            .zip(u.par_chunks_mut(cw).zip(v.par_chunks_mut(cw)))
            .zip(alpha.par_chunks_mut(2 * w))
            .enumerate()
            .for_each(|(cy, ((l, (u, v)), a))| rows(cy, l, u, v, Some(a))),
        Some(alpha) => y
            .chunks_mut(2 * w)
            .zip(u.chunks_mut(cw).zip(v.chunks_mut(cw)))
            .zip(alpha.chunks_mut(2 * w))
            .enumerate()
            .for_each(|(cy, ((l, (u, v)), a))| rows(cy, l, u, v, Some(a))),
    }
    margin as u32
}

/// The picture's red, green and blue at full size, each pixel's chroma
/// read between the half-size samples, weighted by opacity, and that
/// opacity from 0 to 1 when it has transparency.
fn channels(picture: &Picture) -> ([Vec<f32>; 3], Option<Vec<f32>>) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    let opacity: Option<Vec<f32>> = picture
        .alpha
        .as_ref()
        .map(|alpha| alpha.iter().map(|&a| a as f32 / 255.0).collect());
    // Chroma sample `c` is centred on pixel `2c + 0.5`: pixel `x` reads
    // `x / 2 - 0.25` of the way along.
    let across: Vec<(usize, usize, f32)> =
        (0..w).map(|x| between(x as f32 / 2.0 - 0.25, cw)).collect();
    let [lumas, us, vs] = &picture.planes;
    let mut rgb = [vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]];
    let row = |y: usize, (r, (g, b)): (&mut [f32], (&mut [f32], &mut [f32]))| {
        let (top, bottom, fy) = between(y as f32 / 2.0 - 0.25, ch);
        let chroma = |plane: &[u8], c: usize| {
            let (a, b) = (plane[top * cw + c] as f32, plane[bottom * cw + c] as f32);
            (a + (b - a) * fy - 128.0) / 224.0
        };
        let (cbs, crs): (Vec<f32>, Vec<f32>) =
            (0..cw).map(|c| (chroma(us, c), chroma(vs, c))).unzip();
        for x in 0..w {
            let (left, right, fx) = across[x];
            let cb = cbs[left] + (cbs[right] - cbs[left]) * fx;
            let cr = crs[left] + (crs[right] - crs[left]) * fx;
            let luma = (lumas[y * w + x] as f32 - 16.0) / 219.0;
            let a = opacity.as_ref().map_or(1.0, |o| o[y * w + x]);
            r[x] = (luma + 1.5748 * cr) * a;
            g[x] = (luma - 0.187_324 * cb - 0.468_124 * cr) * a;
            b[x] = (luma + 1.8556 * cb) * a;
        }
    };
    let [r, g, b] = &mut rgb;
    match w * h < PARALLEL_WORK {
        true => r
            .chunks_mut(w)
            .zip(g.chunks_mut(w).zip(b.chunks_mut(w)))
            .enumerate()
            .for_each(|(y, rows)| row(y, rows)),
        false => r
            .par_chunks_mut(w)
            .zip(g.par_chunks_mut(w).zip(b.par_chunks_mut(w)))
            .enumerate()
            .for_each(|(y, rows)| row(y, rows)),
    }
    (rgb, opacity)
}

/// Reading a `width`×`height` plane a fixed distance away, bilinearly,
/// the edge samples repeating past the edges.
struct Shift {
    width: usize,
    height: usize,
    dy: f32,
    across: Vec<(usize, usize, f32)>,
}

impl Shift {
    fn new(dx: f32, dy: f32, width: usize, height: usize) -> Shift {
        Shift {
            width,
            height,
            dy,
            across: (0..width).map(|x| between(x as f32 + dx, width)).collect(),
        }
    }

    /// The rows that row `y` reads, and how far between them.
    fn rows(&self, y: usize) -> (usize, usize, f32) {
        between(y as f32 + self.dy, self.height)
    }

    #[inline]
    fn read(&self, plane: &[f32], (top, bottom, fy): (usize, usize, f32), x: usize) -> f32 {
        let (left, right, fx) = self.across[x];
        let (upper, lower) = (&plane[top * self.width..], &plane[bottom * self.width..]);
        let a = upper[left] + (upper[right] - upper[left]) * fx;
        let b = lower[left] + (lower[right] - lower[left]) * fx;
        a + (b - a) * fy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: u32, height: u32, [y, u, v]: [u8; 3]) -> Picture {
        let chroma = width.div_ceil(2) as usize * height.div_ceil(2) as usize;
        Picture {
            width,
            height,
            planes: [
                vec![y; (width * height) as usize],
                vec![u; chroma],
                vec![v; chroma],
            ],
            alpha: None,
        }
    }

    /// R'G'B' at pixel `(x, y)`, its block's chroma with its own luma.
    fn rgb(picture: &Picture, x: usize, y: usize) -> [f32; 3] {
        let cw = picture.width.div_ceil(2) as usize;
        let luma = (picture.planes[0][y * picture.width as usize + x] as f32 - 16.0) / 219.0;
        let at = (y / 2) * cw + x / 2;
        let cb = (picture.planes[1][at] as f32 - 128.0) / 224.0;
        let cr = (picture.planes[2][at] as f32 - 128.0) / 224.0;
        [
            luma + 1.5748 * cr,
            luma - 0.187_324 * cb - 0.468_124 * cr,
            luma + 1.8556 * cb,
        ]
    }

    #[test]
    fn lens_at_zero_changes_nothing_and_keeps_flat_pictures_flat() {
        let mut picture = plain(30, 20, [90, 100, 170]);
        picture.planes[0][45] = 200;
        let before = picture.clone();
        lens(&mut picture, 0.0);
        assert_eq!(picture, before);
        for amount in [-1.0, -0.4, 0.3, 1.0] {
            let mut flat = plain(31, 17, [90, 100, 170]);
            let before = flat.clone();
            lens(&mut flat, amount);
            assert_eq!(flat, before, "{amount}");
        }
    }

    #[test]
    fn a_barrel_lens_bulges_the_middle_and_keeps_the_corners() {
        // A vertical white line 10 pixels right of the middle of a 61×41
        // picture: barrel distortion pushes it outward, pincushion pulls
        // it in.
        let line = || {
            let mut picture = plain(61, 41, [16, 128, 128]);
            for y in 0..41 {
                picture.planes[0][y * 61 + 40] = 235;
            }
            picture
        };
        let column = |picture: &Picture| {
            (0..61)
                .max_by_key(|&x| picture.planes[0][20 * 61 + x])
                .unwrap()
        };
        let mut bulged = line();
        lens(&mut bulged, 0.5);
        assert!(column(&bulged) > 41, "{}", column(&bulged));
        let mut pinched = line();
        lens(&mut pinched, -0.5);
        assert!(column(&pinched) < 40, "{}", column(&pinched));
        // A corner stays at a barrel's corner.
        let mut corner = plain(61, 41, [16, 128, 128]);
        for y in 0..3 {
            corner.planes[0][y * 61..y * 61 + 3].fill(235);
        }
        lens(&mut corner, 0.5);
        assert_eq!(corner.planes[0][0], 235);
    }

    #[test]
    fn a_lens_never_cuts_a_picture_with_transparency() {
        // Opaque right up to its edges, as a title's tight box can be.
        let solid = || {
            let mut picture = plain(81, 21, [235, 128, 128]);
            picture.alpha = Some(vec![255; 81 * 21]);
            picture
        };
        let mass = |picture: &Picture| {
            (picture.alpha.as_ref().unwrap().iter())
                .map(|&a| a as u64)
                .sum::<u64>()
        };
        let before = mass(&solid());
        for amount in [0.3, 0.6, 1.0, -0.5, -1.0] {
            let mut picture = solid();
            let grown = lens(&mut picture, amount) as usize;
            assert!(grown >= 2 && grown.is_multiple_of(2), "{amount}: {grown}");
            let (w, h) = (picture.width as usize, picture.height as usize);
            assert_eq!((w, h), (81 + 2 * grown, 21 + 2 * grown));
            let alpha = picture.alpha.as_ref().unwrap();
            // Nothing reaches the edges: nothing was cut.
            let edge = (0..w)
                .flat_map(|x| [alpha[x], alpha[(h - 1) * w + x]])
                .chain((0..h).flat_map(|y| [alpha[y * w], alpha[y * w + w - 1]]));
            assert!(edge.into_iter().all(|a| a == 0), "{amount}");
            let after = mass(&picture);
            assert!(
                after * 2 > before && after < before * 3,
                "{amount}: {before} → {after}"
            );
            // The middle and, for a moderate pinch, the corners stay.
            assert_eq!(alpha[(grown + 10) * w + grown + 40], 255, "{amount}");
            if amount == -0.5 {
                assert!(alpha[(grown + 1) * w + grown + 1] > 100, "{amount}");
            }
        }
        // A bulge pushes the middles of the long sides out the most.
        let mut bulged = solid();
        let grown = lens(&mut bulged, 0.6) as usize;
        assert!(grown > 4, "{grown}");
        let w = bulged.width as usize;
        let alpha = bulged.alpha.as_ref().unwrap();
        assert!(
            alpha[(grown - 2) * w + grown + 40] > 100,
            "above the old top"
        );
    }

    #[test]
    fn rgb_split_puts_red_and_blue_fringes_on_opposite_sides() {
        // A white bar from x = 20 to 39 on black; red moves 4 pixels right.
        let mut picture = plain(60, 8, [16, 128, 128]);
        for row in picture.planes[0].chunks_mut(60) {
            row[20..40].fill(235);
        }
        let grown = rgb_split(
            &mut picture,
            &Split {
                distance: 4.0,
                angle: 0.0,
            },
        );
        assert_eq!(grown, 0);
        let near = |found: [f32; 3], want: [f32; 3]| {
            found.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.12)
        };
        // Luma is exact; chroma is shared by two pixels, so check the
        // middle of each fringe's blocks.
        let at = |x| rgb(&picture, x, 4);
        // Past the right end: red only, four pixels wide.
        assert!(near(at(41), [1.0, 0.0, 0.0]), "{:?}", at(41));
        let luma = |x: usize| picture.planes[0][4 * 60 + x];
        assert_eq!((luma(43), luma(44)), (63, 16), "red is 4 wide");
        // Before the left end: blue only.
        assert!(near(at(17), [0.0, 0.0, 1.0]), "{:?}", at(17));
        assert_eq!((luma(15), luma(16)), (16, 32), "blue is 4 wide");
        // Just inside each end: cyan on the left, yellow on the right.
        assert!(near(at(21), [0.0, 1.0, 1.0]), "{:?}", at(21));
        assert!(near(at(37), [1.0, 1.0, 0.0]), "{:?}", at(37));
        // The middle and the far background stay.
        assert_eq!(luma(30), 235);
        assert_eq!(picture.planes[1][2 * 30 + 15], 128);
        assert_eq!(luma(2), 16);

        // A flat picture stays flat, at any angle.
        let mut flat = plain(31, 17, [90, 100, 170]);
        let before = flat.clone();
        rgb_split(
            &mut flat,
            &Split {
                distance: 3.3,
                angle: 37.0,
            },
        );
        assert_eq!(flat, before);
    }

    #[test]
    fn rgb_split_spreads_the_fringes_of_transparent_pictures() {
        let mut picture = plain(20, 10, [235, 128, 128]);
        let mut alpha = vec![0u8; 200];
        for row in alpha.chunks_mut(20) {
            row[8..12].fill(255);
        }
        picture.alpha = Some(alpha);
        let grown = rgb_split(
            &mut picture,
            &Split {
                distance: 2.0,
                angle: 0.0,
            },
        ) as usize;
        assert_eq!(grown, 4);
        let w = 28;
        let alpha = picture.alpha.as_ref().unwrap();
        let row = 9 * w;
        // Two pixels of red past the right edge, opaque; then clear.
        assert_eq!(alpha[row + grown + 13], 255);
        assert_eq!(alpha[row + grown + 14], 0);
        assert_eq!(alpha[row + grown + 5], 0);
        let [r, g, b] = rgb(&picture, grown + 13, 9);
        assert!(r > 0.85 && g < 0.15 && b < 0.15, "{r} {g} {b}");
    }

    #[test]
    fn displace_preserves_flat_pictures_and_grows_transparent_ones() {
        let mut flat = plain(32, 24, [120, 110, 150]);
        let before = flat.clone();
        let grown = displace(
            &mut flat,
            &Displace {
                amount: 4.0,
                size: 16.0,
                seed: 7,
                pattern: 0,
                evolution: 0.25,
            },
        );
        assert_eq!(grown, 0);
        assert_eq!(flat, before);

        let mut picture = plain(24, 24, [235, 128, 128]);
        let mut alpha = vec![0u8; 24 * 24];
        for y in 8..16 {
            for x in 8..16 {
                alpha[y * 24 + x] = 255;
            }
        }
        picture.alpha = Some(alpha);
        let grown = displace(
            &mut picture,
            &Displace {
                amount: 3.0,
                size: 10.0,
                seed: 3,
                pattern: 1,
                evolution: 0.0,
            },
        );
        assert!(grown >= 4, "{grown}");
        assert_eq!(picture.width, 24 + 2 * grown);
        assert_eq!(picture.height, 24 + 2 * grown);
    }
}
