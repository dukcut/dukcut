//! Glow: light bleeding from the bright parts of a picture.

use rayon::prelude::*;

use super::planes::between;
use super::{BoxBlur, PARALLEL_WORK, Picture, code, grow};

/// A glow. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glow {
    /// How strong the light is, from 0 to 4.
    pub amount: f32,
    /// How far it spreads, as the radius of a [`super::blur`], in pixels
    /// of the picture.
    pub radius: f32,
    /// From 0 to 1: how bright the brightest R'G'B' component of a pixel
    /// must be for it to give off light.
    pub threshold: f32,
}

impl Glow {
    pub fn is_neutral(&self) -> bool {
        self.amount.is_nan()
            || self.amount <= 0.0
            || self.threshold.is_nan()
            || self.threshold >= 1.0
    }
}

/// Each luma code value as a fraction of the range from black to white.
static LUMA: [f32; 256] = {
    let mut table = [0f32; 256];
    let mut n = 0;
    while n < 256 {
        table[n] = (n as f32 - 16.0) / 219.0;
        n += 1;
    }
    table
};

/// Light below this, as a fraction of white, changes nothing.
const DARK: f32 = 1.0 / 1024.0;

/// Makes the bright parts of the picture give off light. Each pixel's
/// light is its R'G'B' scaled so that its brightest component is how far
/// that is above `threshold`, as a fraction of the way from `threshold` to
/// 1; the light is blurred like [`super::blur`] by `radius`, multiplied by
/// `amount`, and screened onto the picture (`1 − (1 − picture) × (1 −
/// light)`, each component held to 1), so highlights stay below white and
/// do not clip. A wide glow is worked out on a grid two or four times
/// coarser than the picture (a radius of at least 16 or 32 pixels), which
/// its blur hides, and read back bilinearly. Blocks the light does not
/// reach stay exactly as they were. A picture without transparency keeps
/// its edges; one with transparency grows like a blur does, which is
/// returned, and the light shows beyond its outline as much as it is
/// bright.
pub fn glow(picture: &mut Picture, glow: &Glow) -> u32 {
    if glow.is_neutral() || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let threshold = glow.threshold.max(0.0);
    let amount = glow.amount.min(4.0);
    let deviation = glow.radius.max(0.0) / 2.0;
    let margin = match (&picture.alpha, BoxBlur::new(deviation)) {
        (Some(_), Some(luma)) => (3 * (luma.whole + 1) + 4).div_ceil(2) * 2,
        _ => 0,
    };
    if margin > 0 {
        grow(picture, margin);
    }
    let cell = match deviation {
        d if d >= 16.0 => 4,
        d if d >= 8.0 => 2,
        _ => 1,
    };
    let mut light = Light::of(picture, threshold, cell);
    if let Some(boxes) = BoxBlur::new(deviation / cell as f32) {
        for plane in &mut light.planes {
            boxes.plane(plane, light.width, light.height);
        }
    }
    screen(picture, &light, amount);
    margin as u32
}

/// The light a picture gives off, on a grid of cells `cell` pixels wide:
/// luma, Cb and Cr as fractions of their range, weighted by opacity.
struct Light {
    cell: usize,
    width: usize,
    height: usize,
    planes: [Vec<f32>; 3],
}

impl Light {
    /// The mean light of each cell of `picture`.
    fn of(picture: &Picture, threshold: f32, cell: usize) -> Light {
        let (w, h) = (picture.width as usize, picture.height as usize);
        let cw = w.div_ceil(2);
        let (gw, gh) = (w.div_ceil(cell), h.div_ceil(cell));
        let [lumas, us, vs] = &picture.planes;
        let alpha = picture.alpha.as_deref();
        let beyond = 1.0 / (1.0 - threshold);
        let row = |gy: usize, (ly, (lcb, lcr)): (&mut [f32], (&mut [f32], &mut [f32]))| {
            let mut sums = vec![[0f32; 3]; gw];
            let rows = gy * cell..((gy + 1) * cell).min(h);
            let count = rows.len();
            // What each chroma sample of a row adds to red, green and blue.
            let mut offsets = vec![[0f32; 3]; cw];
            for y in rows {
                if y % 2 == 0 || y == gy * cell {
                    for (c, offset) in offsets.iter_mut().enumerate() {
                        let cb = (us[y / 2 * cw + c] as f32 - 128.0) / 224.0;
                        let cr = (vs[y / 2 * cw + c] as f32 - 128.0) / 224.0;
                        *offset = [1.5748 * cr, -0.187_324 * cb - 0.468_124 * cr, 1.8556 * cb];
                    }
                }
                for x in 0..w {
                    let luma = LUMA[lumas[y * w + x] as usize];
                    let [r, g, b] = offsets[x / 2];
                    let rgb = [luma + r, luma + g, luma + b];
                    let brightest = rgb[0].max(rgb[1]).max(rgb[2]).min(1.0);
                    let over = (brightest - threshold).max(0.0);
                    let a = alpha.map_or(1.0, |alpha| alpha[y * w + x] as f32 / 255.0);
                    let pass = over * beyond / brightest.max(1e-6) * a;
                    let [r, g, b] = rgb.map(|c| c.clamp(0.0, 1.0) * pass);
                    let sum = &mut sums[x / cell];
                    sum[0] += r;
                    sum[1] += g;
                    sum[2] += b;
                }
            }
            for (gx, [r, g, b]) in sums.into_iter().enumerate() {
                let pixels = (count * (((gx + 1) * cell).min(w) - gx * cell)) as f32;
                let (r, g, b) = (r / pixels, g / pixels, b / pixels);
                let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                ly[gx] = y;
                lcb[gx] = (b - y) / 1.8556;
                lcr[gx] = (r - y) / 1.5748;
            }
        };
        let mut planes = [
            vec![0f32; gw * gh],
            vec![0f32; gw * gh],
            vec![0f32; gw * gh],
        ];
        let [ly, lcb, lcr] = &mut planes;
        match w * h < PARALLEL_WORK {
            true => ly
                .chunks_mut(gw)
                .zip(lcb.chunks_mut(gw).zip(lcr.chunks_mut(gw)))
                .enumerate()
                .for_each(|(gy, rows)| row(gy, rows)),
            false => ly
                .par_chunks_mut(gw)
                .zip(lcb.par_chunks_mut(gw).zip(lcr.par_chunks_mut(gw)))
                .enumerate()
                .for_each(|(gy, rows)| row(gy, rows)),
        }
        Light {
            cell,
            width: gw,
            height: gh,
            planes,
        }
    }

    /// Where on the grid each of `count` points, `step` pixels apart from
    /// `first` pixels in, falls: see [`between`].
    fn taps(&self, count: usize, first: f32, step: f32) -> Vec<(usize, usize, f32)> {
        (0..count)
            .map(|n| {
                between(
                    (first + step * n as f32) / self.cell as f32 - 0.5,
                    self.width,
                )
            })
            .collect()
    }

    /// Plane `p` along the row `y` pixels down, at the points `across`
    /// (from [`Self::taps`]), times `amount`, into `out`.
    fn row(&self, p: usize, y: f32, across: &[(usize, usize, f32)], amount: f32, out: &mut [f32]) {
        let (top, bottom, fy) = between(y / self.cell as f32 - 0.5, self.height);
        let plane = &self.planes[p];
        let (upper, lower) = (&plane[top * self.width..], &plane[bottom * self.width..]);
        for (out, &(left, right, fx)) in out.iter_mut().zip(across) {
            let a = upper[left] + (upper[right] - upper[left]) * fx;
            let b = lower[left] + (lower[right] - lower[left]) * fx;
            *out = (a + (b - a) * fy) * amount;
        }
    }
}

/// Screens `light` times `amount` onto the picture, one block of four
/// pixels and their chroma sample at a time; blocks it does not reach are
/// left alone.
fn screen(picture: &mut Picture, light: &Light, amount: f32) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    let pixel_taps = light.taps(w, 0.5, 1.0);
    let chroma_taps = light.taps(cw, 1.0, 2.0);
    let rows = |cy: usize,
                lumas: &mut [u8],
                us: &mut [u8],
                vs: &mut [u8],
                mut alpha: Option<&mut [u8]>| {
        let lines = lumas.len() / w;
        // The light along each of the rows, and at each chroma sample.
        let mut lights = [vec![0f32; w], vec![0f32; w]];
        for (line, out) in lights.iter_mut().enumerate().take(lines) {
            light.row(0, (2 * cy + line) as f32 + 0.5, &pixel_taps, amount, out);
        }
        let mut chroma = [vec![0f32; cw], vec![0f32; cw]];
        for (p, out) in chroma.iter_mut().enumerate() {
            light.row(p + 1, (2 * cy + 1) as f32, &chroma_taps, amount, out);
        }
        for cx in 0..cw {
            let (lcb, lcr) = (chroma[0][cx], chroma[1][cx]);
            let mut pixels = [(0usize, [0f32; 3]); 4];
            let mut count = 0;
            let mut bright = false;
            for (line, row) in lights.iter().enumerate().take(lines) {
                for (x, &ly) in row
                    .iter()
                    .enumerate()
                    .take((2 * cx + 2).min(w))
                    .skip(2 * cx)
                {
                    let rgb = [
                        ly + 1.5748 * lcr,
                        ly - 0.187_324 * lcb - 0.468_124 * lcr,
                        ly + 1.8556 * lcb,
                    ]
                    .map(|c| c.clamp(0.0, 1.0));
                    bright |= rgb.iter().any(|&c| c >= DARK);
                    pixels[count] = (line * w + x, rgb);
                    count += 1;
                }
            }
            if !bright {
                continue;
            }
            let (cb, cr) = (
                (us[cx] as f32 - 128.0) / 224.0,
                (vs[cx] as f32 - 128.0) / 224.0,
            );
            let (mut sum_cb, mut sum_cr, mut weight) = (0f32, 0f32, 0f32);
            for &(at, light) in &pixels[..count] {
                let luma = LUMA[lumas[at] as usize];
                let a = alpha
                    .as_deref()
                    .map_or(1.0, |alpha| alpha[at] as f32 / 255.0);
                let base = [
                    luma + 1.5748 * cr,
                    luma - 0.187_324 * cb - 0.468_124 * cr,
                    luma + 1.8556 * cb,
                ];
                // Screened, both weighted by their opacity.
                let mut out = [0f32; 3];
                for c in 0..3 {
                    let below = base[c] * a;
                    out[c] = below + light[c] - below * light[c];
                }
                let given = light[0].max(light[1]).max(light[2]);
                let shown = match alpha {
                    None => 1.0,
                    Some(_) => a + given - a * given,
                };
                if alpha.is_some() && shown > 1e-3 {
                    out = out.map(|c| c / shown);
                }
                let y = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
                lumas[at] = code(16.0 + 219.0 * y, 16.0, 235.0);
                if let Some(alpha) = alpha.as_deref_mut() {
                    alpha[at] = code(shown * 255.0, 0.0, 255.0);
                }
                sum_cb += (out[2] - y) / 1.8556 * shown;
                sum_cr += (out[0] - y) / 1.5748 * shown;
                weight += shown;
            }
            if weight > 1e-3 {
                us[cx] = code(128.0 + 224.0 * sum_cb / weight, 16.0, 240.0);
                vs[cx] = code(128.0 + 224.0 * sum_cr / weight, 16.0, 240.0);
            }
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

    const SOFT: Glow = Glow {
        amount: 1.0,
        radius: 6.0,
        threshold: 0.5,
    };

    #[test]
    fn a_bright_point_glows_evenly_all_round() {
        for radius in [6.0, 20.0, 40.0] {
            // A 4×4 white point in the middle of a 64×64 black picture.
            let mut picture = plain(64, 64, [16, 128, 128]);
            for y in 30..34 {
                picture.planes[0][y * 64 + 30..y * 64 + 34].fill(235);
            }
            let glow_of = Glow { radius, ..SOFT };
            assert_eq!(glow(&mut picture, &glow_of), 0);
            let at = |x: usize, y: usize| picture.planes[0][y * 64 + x];
            assert_eq!(at(31, 31), 235, "white stays white");
            // The same light the same distance away on every side.
            let d = 4 + radius as usize / 4;
            let around = [
                at(33 + d, 31),
                at(30 - d, 32),
                at(32, 33 + d),
                at(31, 30 - d),
            ];
            assert!(
                around.iter().all(|&v| v == around[0]),
                "{radius}: {around:?}"
            );
            assert!(around[0] > 16, "{radius}: {around:?}");
            assert!(at(34, 31) >= at(33 + d, 31) && at(33 + d, 31) >= at(63, 31));
            // White light stays neutral.
            assert!(picture.planes[1..].iter().flatten().all(|&c| c == 128));
        }
    }

    #[test]
    fn nothing_below_the_threshold_glows_and_flat_pictures_stay_flat() {
        let mut dim = plain(30, 20, [100, 140, 120]);
        dim.planes[0][33] = 120;
        let before = dim.clone();
        glow(&mut dim, &SOFT);
        assert_eq!(dim, before);
        // White screened with its own light stays white.
        let mut white = plain(30, 20, [235, 128, 128]);
        let before = white.clone();
        glow(&mut white, &SOFT);
        assert_eq!(white, before);
        // A flat light gray brightens, and stays flat.
        for radius in [6.0, 40.0] {
            let mut gray = plain(30, 21, [180, 128, 128]);
            glow(&mut gray, &Glow { radius, ..SOFT });
            let first = gray.planes[0][0];
            assert!(first > 180, "{first}");
            assert!(gray.planes[0].iter().all(|&v| v == first), "it stays flat");
            assert!(gray.planes[1..].iter().flatten().all(|&c| c == 128));
        }
    }

    #[test]
    fn a_colored_light_glows_in_its_own_color_past_a_transparent_outline() {
        // An opaque red square in a clear border.
        let red = crate::cpu::rgb_to_yuv709([255, 40, 40]);
        let mut picture = plain(20, 20, red);
        let mut alpha = vec![0u8; 400];
        for y in 8..12 {
            alpha[y * 20 + 8..y * 20 + 12].fill(255);
        }
        picture.alpha = Some(alpha);
        let grown = glow(&mut picture, &SOFT) as usize;
        assert!(grown > 0 && grown.is_multiple_of(2));
        let w = 20 + 2 * grown;
        let alpha = picture.alpha.as_ref().unwrap();
        let outside = (grown + 10) * w + grown + 14;
        assert!(
            alpha[outside] > 10 && alpha[outside] < 255,
            "{}",
            alpha[outside]
        );
        // Reddish: Cr high.
        let block = (grown + 10) / 2 * w.div_ceil(2) + (grown + 14) / 2;
        assert!(
            picture.planes[2][block] > 160,
            "{}",
            picture.planes[2][block]
        );
        assert_eq!(alpha[0], 0);
    }
}
