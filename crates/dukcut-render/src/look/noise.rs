//! Film grain, digital glitches and scan lines: noise laid over a picture.
//!
//! Every random number is a hash of a seed, a frame (or a pattern) and
//! where it is used: no generator carries state from one pixel, row, frame
//! or thread to the next, so a frame comes out the same however it is
//! reached. Only integer arithmetic and the four basic operations on
//! floats go into the noise, so every machine computes the same picture.

use rayon::prelude::*;

use super::{PARALLEL_WORK, Picture, Split, code, rgb_split};

/// Film grain, see [`grain`]. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grain {
    /// How strong it is, from 0 to 1.
    pub amount: f32,
    /// The side of a grain, in pixels of the picture: at 1 or less, every
    /// pixel is its own.
    pub size: f32,
    /// How much of it goes into chroma, from 0 to 1.
    pub chroma: f32,
    /// How much less of it there is in blacks and whites, from 0 to 1.
    pub response: f32,
    pub seed: u32,
    /// Which frame of the noise: each has its own.
    pub frame: i64,
}

impl Grain {
    pub fn is_neutral(&self) -> bool {
        self.amount.is_nan() || self.amount <= 0.0
    }
}

/// The standard deviation of grain at `amount` 1 in the midtones, in
/// code values of luma (of 219 from black to white).
const GRAIN_DEVIATION: f32 = 14.0;

/// Adds film grain to `picture`: noise with a standard deviation of
/// `14 × amount` code values of luma where the picture is mid gray, less
/// toward black and white by `response` (a weight of `1 − response × t²`,
/// `t` going from -1 at black to 1 at white), and `chroma` times as much
/// in each chroma plane, from noise of its own at chroma's resolution.
/// Grains `size` pixels across are noise on a grid of that size, read
/// bilinearly, its place moved on every frame so that no grid shows. Each
/// value is a hash of the seed, the frame and where it is, so a frame's
/// grain does not depend on how the picture is cut up or on what else is
/// drawn. Opacity is left alone.
pub fn grain(picture: &mut Picture, grain: &Grain) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if grain.is_neutral() || w == 0 || h == 0 {
        return;
    }
    let amount = grain.amount.min(1.0) * GRAIN_DEVIATION;
    let response = clamp_unit(grain.response);
    let chroma = clamp_unit(grain.chroma);
    let size = match grain.size.is_finite() {
        true => grain.size.max(0.0),
        false => 0.0,
    };
    let key = hash(hash(grain.seed as u64 ^ 0x6772_6169_6e00_0000) ^ mix(grain.frame as u64));
    // Less grain toward black and white.
    let weight = move |luma: u8| {
        let t = ((luma as f32 - 16.0) / 219.0 * 2.0 - 1.0).clamp(-1.0, 1.0);
        amount * (1.0 - response * t * t)
    };
    let parallel = w * h >= PARALLEL_WORK;
    // Chroma first, weighted by the luma it was drawn with.
    if chroma > 0.0 {
        let (cw, ch) = picture.chroma_size();
        let [lumas, us, vs] = &mut picture.planes;
        let lumas = &*lumas;
        for (n, plane) in [us, vs].into_iter().enumerate() {
            let field = Field::new(hash(key ^ (2 + n as u64)), size / 2.0);
            rows(&mut plane[..cw * ch], cw, parallel, |y, line, noise| {
                field.row(y, noise);
                for (x, (value, n)) in line.iter_mut().zip(noise.iter()).enumerate() {
                    let luma = lumas[(2 * y).min(h - 1) * w + (2 * x).min(w - 1)];
                    let change = chroma * weight(luma) * n;
                    *value = code(*value as f32 + change, 16.0, 240.0);
                }
            });
        }
    }
    let field = Field::new(hash(key ^ 1), size);
    rows(
        &mut picture.planes[0][..w * h],
        w,
        parallel,
        |y, line, noise| {
            field.row(y, noise);
            for (value, n) in line.iter_mut().zip(noise.iter()) {
                *value = code(*value as f32 + weight(*value) * n, 16.0, 235.0);
            }
        },
    );
}

/// Calls `each` with every row of `plane`, `width` samples long, its index
/// and a buffer of that length to use, on many threads if `parallel`.
fn rows(
    plane: &mut [u8],
    width: usize,
    parallel: bool,
    each: impl Fn(usize, &mut [u8], &mut [f32]) + Sync,
) {
    let buffer = || vec![0f32; width];
    match parallel {
        true => plane
            .par_chunks_mut(width)
            .enumerate()
            .for_each_init(buffer, |noise, (y, line)| each(y, line, noise)),
        false => {
            let mut noise = buffer();
            for (y, line) in plane.chunks_mut(width).enumerate() {
                each(y, line, &mut noise);
            }
        }
    }
}

/// Noise with a standard deviation of about 1 on a grid of `cell`-pixel
/// squares, its corner moved by `offset`.
struct Field {
    key: u64,
    cell: f32,
    offset: [f32; 2],
}

impl Field {
    fn new(key: u64, cell: f32) -> Self {
        let offset = [unit(hash(key ^ 0xa)) * cell, unit(hash(key ^ 0xb)) * cell];
        Field { key, cell, offset }
    }

    /// The value at a grid point.
    fn at(&self, i: i64, j: i64) -> f32 {
        normal(hash(hash(self.key ^ mix(i as u64)) ^ mix(!(j as u64))))
    }

    /// Fills `out` with row `y` of the noise.
    fn row(&self, y: usize, out: &mut [f32]) {
        if self.cell <= 1.0 {
            for (x, value) in out.iter_mut().enumerate() {
                *value = self.at(x as i64, y as i64);
            }
            return;
        }
        let [ox, oy] = self.offset;
        let v = (y as f32 + 0.5 + oy) / self.cell;
        let j = v.floor();
        let fy = v - j;
        let first = ((0.5 + ox) / self.cell).floor() as i64;
        let last = ((out.len() as f32 - 0.5 + ox) / self.cell).floor() as i64 + 1;
        let line = |j: i64| -> Vec<f32> { (first..=last).map(|i| self.at(i, j)).collect() };
        let (top, bottom) = (line(j as i64), line(j as i64 + 1));
        for (x, value) in out.iter_mut().enumerate() {
            let u = (x as f32 + 0.5 + ox) / self.cell;
            let i = u.floor();
            let fx = u - i;
            let k = (i as i64 - first) as usize;
            let a = top[k] + (top[k + 1] - top[k]) * fx;
            let b = bottom[k] + (bottom[k + 1] - bottom[k]) * fx;
            // Bilinear reading keeps 4/9 of the variance on average.
            *value = (a + (b - a) * fy) * 1.5;
        }
    }
}

/// Digital damage, see [`glitch`]. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glitch {
    /// How much, from 0 to 1.
    pub amount: f32,
    /// How far red and blue part on a torn band, from 0 to 1, as a share
    /// of how far it moves.
    pub split: f32,
    /// How many damaged blocks, from 0 to 1, along with `amount`.
    pub blocks: f32,
    /// Pixels of the picture per canvas height, which sizes everything.
    pub unit: f32,
    pub seed: u32,
    /// Which pattern: each has its own.
    pub pattern: i64,
}

impl Glitch {
    pub fn is_neutral(&self) -> bool {
        self.amount.is_nan() || self.amount <= 0.0
    }
}

/// Damages `picture` as a bad digital signal does, in the pattern its
/// seed and `pattern` choose, sized by `unit` and grown by `amount`: up
/// to 12 bands of rows (each an even number of rows from an even row, from
/// 0.8% to 8% of `unit` tall) torn sideways by up to 20% of `unit` times
/// `amount`, an even number of pixels, wrapping around, their red and blue
/// pulled apart by `split` times a seventh of that with [`rgb_split`];
/// then up to 8 blocks along with `blocks`, each its colors flattened to a
/// few levels or its top two rows smeared down over it. Opacity moves with
/// the colors. At `amount` 0 nothing changes.
pub fn glitch(picture: &mut Picture, glitch: &Glitch) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if glitch.is_neutral() || w < 2 || h < 2 {
        return;
    }
    let amount = glitch.amount.min(1.0);
    let unit = match glitch.unit.is_finite() {
        true => glitch.unit.max(1.0),
        false => 1.0,
    };
    let mut draw = Draws {
        key: hash(hash(glitch.seed as u64 ^ 0x676c_6974_6368_0000) ^ mix(glitch.pattern as u64)),
        count: 0,
    };
    // An even count of pixels, at least `least`, at most `most`.
    let even = |v: f32, least: usize, most: usize| ((v as usize) & !1).clamp(least, most & !1);
    let bands = (amount * 12.0 * (0.4 + 0.6 * draw.unit())).ceil() as usize;
    for _ in 0..bands {
        let rows = even(unit * (0.008 + 0.07 * draw.unit().powi(2)), 2, h);
        let top = even(draw.unit() * h as f32, 0, h - 1);
        let magnitude = unit * amount * (0.02 + 0.18 * draw.unit());
        let right = draw.unit() < 0.5;
        let shift = (magnitude.round() as i64 / 2 * 2) * if right { 1 } else { -1 };
        let fringe = clamp_unit(glitch.split) * magnitude / 7.0;
        if shift == 0 {
            continue;
        }
        tear(picture, top..(top + rows).min(h), shift, fringe);
    }
    let blocks = (amount * clamp_unit(glitch.blocks) * 8.0 * draw.unit()).round() as usize;
    for _ in 0..blocks {
        let width = even(unit * (0.04 + 0.2 * draw.unit()), 2, w);
        let height = even(unit * (0.02 + 0.08 * draw.unit()), 2, h);
        let x = even(draw.unit() * (w - width) as f32, 0, w - width);
        let y = even(draw.unit() * (h - height) as f32, 0, h - height);
        let block = [x, y, width, height];
        match draw.unit() < 0.5 {
            true => flatten(picture, block),
            false => smear(picture, block),
        }
    }
}

/// Moves `rows` of `picture` (from an even row) `shift` pixels sideways, an
/// even count, wrapping around, then pulls their red and blue `fringe`
/// pixels apart the way they moved.
fn tear(picture: &mut Picture, rows: std::ops::Range<usize>, shift: i64, fringe: f32) {
    let w = picture.width as usize;
    let (cw, _) = picture.chroma_size();
    let chroma_rows = rows.start / 2..rows.end.div_ceil(2);
    let turn = |plane: &mut [u8], width: usize, rows: &std::ops::Range<usize>, by: i64| {
        let by = by.rem_euclid(width as i64) as usize;
        for line in plane[rows.start * width..rows.end * width].chunks_mut(width) {
            line.rotate_right(by);
        }
    };
    turn(&mut picture.planes[0], w, &rows, shift);
    if let Some(alpha) = &mut picture.alpha {
        turn(alpha, w, &rows, shift);
    }
    for plane in &mut picture.planes[1..] {
        turn(plane, cw, &chroma_rows, shift / 2);
    }
    if fringe < 0.5 {
        return;
    }
    // The band alone, without its opacity so that it does not grow.
    let [y, u, v] = &picture.planes;
    let mut band = Picture {
        width: picture.width,
        height: rows.len() as u32,
        planes: [
            y[rows.start * w..rows.end * w].to_vec(),
            u[chroma_rows.start * cw..chroma_rows.end * cw].to_vec(),
            v[chroma_rows.start * cw..chroma_rows.end * cw].to_vec(),
        ],
        alpha: None,
    };
    let split = Split {
        distance: fringe,
        angle: if shift > 0 { 0.0 } else { 180.0 },
    };
    rgb_split(&mut band, &split);
    let [y, u, v] = &mut picture.planes;
    y[rows.start * w..rows.end * w].copy_from_slice(&band.planes[0]);
    u[chroma_rows.start * cw..chroma_rows.end * cw].copy_from_slice(&band.planes[1]);
    v[chroma_rows.start * cw..chroma_rows.end * cw].copy_from_slice(&band.planes[2]);
}

/// Flattens the colors of the `[x, y, width, height]` block (even
/// numbers) of `picture` to a few levels: luma to steps of 48, chroma of
/// 32.
fn flatten(picture: &mut Picture, [x, y, width, height]: [usize; 4]) {
    let w = picture.width as usize;
    let (cw, ch) = picture.chroma_size();
    let level = |v: u8, middle: f32, step: f32, low: f32, high: f32| {
        code(
            middle + ((v as f32 - middle) / step).round() * step,
            low,
            high,
        )
    };
    for row in y..y + height {
        for value in &mut picture.planes[0][row * w + x..row * w + x + width] {
            *value = level(*value, 16.0, 48.0, 16.0, 235.0);
        }
    }
    for plane in &mut picture.planes[1..] {
        for row in y / 2..((y + height) / 2).min(ch) {
            let line = &mut plane[row * cw + x / 2..row * cw + ((x + width) / 2).min(cw)];
            for value in line {
                *value = level(*value, 128.0, 32.0, 16.0, 240.0);
            }
        }
    }
}

/// Repeats the top two rows of the `[x, y, width, height]` block (even
/// numbers) of `picture` down over the rest of it, as a decoder that lost
/// the data does.
fn smear(picture: &mut Picture, [x, y, width, height]: [usize; 4]) {
    let w = picture.width as usize;
    let (cw, ch) = picture.chroma_size();
    let copy = |plane: &mut [u8], stride: usize, (x, width): (usize, usize), rows, from: usize| {
        for row in rows {
            plane.copy_within(
                from * stride + x..from * stride + x + width,
                row * stride + x,
            );
        }
    };
    for row in (y + 2..y + height).step_by(2) {
        copy(&mut picture.planes[0], w, (x, width), row..row + 1, y);
        copy(
            &mut picture.planes[0],
            w,
            (x, width),
            row + 1..row + 2,
            y + 1,
        );
        if let Some(alpha) = &mut picture.alpha {
            copy(alpha, w, (x, width), row..row + 1, y);
            copy(alpha, w, (x, width), row + 1..row + 2, y + 1);
        }
    }
    let chroma = (x / 2, (width / 2).min(cw - x / 2));
    for plane in &mut picture.planes[1..] {
        copy(
            plane,
            cw,
            chroma,
            y / 2 + 1..((y + height) / 2).min(ch),
            y / 2,
        );
    }
}

/// Scan lines, see [`scan_lines`]. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScanLines {
    /// How dark the dark lines are, from 0 to 1.
    pub amount: f32,
    /// Pixels of the picture per canvas height, which sizes the lines.
    pub unit: f32,
}

impl ScanLines {
    pub fn is_neutral(&self) -> bool {
        self.amount.is_nan() || self.amount <= 0.0
    }

    /// How many rows tall each band of lines is: 1/540 of `unit`, at least
    /// one.
    pub fn band(&self) -> usize {
        match self.unit.is_finite() {
            true => ((self.unit / 540.0).round() as usize).max(1),
            false => 1,
        }
    }
}

/// Darkens every other band of [`ScanLines::band`] rows of `picture`, from
/// its second, by taking `amount / 2` of the way from their luma to black.
pub fn scan_lines(picture: &mut Picture, lines: &ScanLines) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if lines.is_neutral() || w == 0 {
        return;
    }
    let keep = 1.0 - clamp_unit(lines.amount) / 2.0;
    let band = lines.band();
    let dark = |y: &usize| (y / band) % 2 == 1;
    for y in (0..h).filter(dark) {
        for value in &mut picture.planes[0][y * w..(y + 1) * w] {
            *value = code(16.0 + (*value as f32 - 16.0) * keep, 16.0, 235.0);
        }
    }
}

/// `v` from 0 to 1, 0 if it is not a number.
fn clamp_unit(v: f32) -> f32 {
    match v.is_nan() {
        true => 0.0,
        false => v.clamp(0.0, 1.0),
    }
}

/// Random numbers drawn one after another from a key: the `n`th is a
/// hash of the key and `n`, whatever was drawn before.
struct Draws {
    key: u64,
    count: u64,
}

impl Draws {
    /// The next number, from 0 up to 1.
    fn unit(&mut self) -> f32 {
        self.count += 1;
        unit(hash(self.key ^ mix(self.count)))
    }
}

/// Spreads the bits of `x` across a word, so that nearby counts give
/// unrelated keys.
fn mix(x: u64) -> u64 {
    x.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// SplitMix64's finalizer: every bit of `x` changes about half of the
/// bits of the result.
fn hash(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The top 24 bits of `bits` as a number from 0 up to 1, exactly.
fn unit(bits: u64) -> f32 {
    (bits >> 40) as f32 / (1u32 << 24) as f32
}

/// About normally distributed, mean 0 and standard deviation 1: the sum of
/// the four 16-bit parts of `bits`, which never goes past 3.5.
fn normal(bits: u64) -> f32 {
    let sum: u64 = (0..4).map(|k| (bits >> (16 * k)) & 0xffff).sum();
    // Each part has a variance of 65536² / 12.
    (sum as f32 - 2.0 * 65535.0) / 37_837.23
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: u32, height: u32, luma: u8) -> Picture {
        let chroma = (width.div_ceil(2) * height.div_ceil(2)) as usize;
        Picture {
            width,
            height,
            planes: [
                vec![luma; (width * height) as usize],
                vec![128; chroma],
                vec![128; chroma],
            ],
            alpha: None,
        }
    }

    /// Mean and standard deviation of `values`.
    fn stats(values: &[u8]) -> (f64, f64) {
        let n = values.len() as f64;
        let mean = values.iter().map(|&v| v as f64).sum::<f64>() / n;
        let var = values
            .iter()
            .map(|&v| (v as f64 - mean).powi(2))
            .sum::<f64>()
            / n;
        (mean, var.sqrt())
    }

    #[test]
    fn normal_noise_has_unit_deviation() {
        let values: Vec<f32> = (0..20_000).map(|n| normal(hash(n))).collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32;
        assert!(
            mean.abs() < 0.03 && (var.sqrt() - 1.0).abs() < 0.03,
            "{mean} {var}"
        );
    }

    #[test]
    fn grain_keeps_the_mean_and_grows_with_its_amount_and_spares_black() {
        let grained = |amount: f32, size: f32, luma: u8| {
            let mut picture = flat(128, 96, luma);
            let settings = Grain {
                amount,
                size,
                response: 0.8,
                frame: 3,
                ..Default::default()
            };
            grain(&mut picture, &settings);
            picture
        };
        for size in [0.0, 3.0] {
            let (mean, light) = stats(&grained(0.3, size, 126).planes[0]);
            let (_, heavy) = stats(&grained(1.0, size, 126).planes[0]);
            assert!((mean - 126.0).abs() < 0.3, "{mean}");
            assert!((3.4..4.8).contains(&light), "size {size}: {light}");
            assert!((heavy / light - 1.0 / 0.3).abs() < 0.25, "{heavy} {light}");
        }
        // Weighed by 1 − 0.8 at black, and clipped there.
        let (_, black) = stats(&grained(1.0, 0.0, 16).planes[0]);
        assert!(black < 2.0, "{black}");
        assert_eq!(grained(1.0, 0.0, 126).planes[1], vec![128; 64 * 48]);
        assert_eq!(grained(0.0, 0.0, 126), flat(128, 96, 126));
    }

    #[test]
    fn glitch_at_zero_changes_nothing_and_tears_rows_sideways_by_even_steps() {
        // Every pixel of a row different, every row different.
        let mut picture = flat(96, 64, 0);
        for (n, value) in picture.planes[0].iter_mut().enumerate() {
            *value = (16 + n % 96 * 2 + n / 96 % 3) as u8;
        }
        let source = picture.clone();
        let mut settings = Glitch {
            amount: 0.0,
            unit: 64.0,
            seed: 1,
            ..Default::default()
        };
        glitch(&mut picture, &settings);
        assert_eq!(picture, source);
        settings.amount = 1.0;
        let mut moved = 0;
        for pattern in 0..6 {
            settings.pattern = pattern;
            let mut torn = source.clone();
            glitch(&mut torn, &settings);
            for (row, (a, b)) in (source.planes[0].chunks(96))
                .zip(torn.planes[0].chunks(96))
                .enumerate()
            {
                let shift = (0..96).step_by(2).find(|&s| {
                    let mut turned = a.to_vec();
                    turned.rotate_right(s);
                    turned == b
                });
                assert!(
                    shift.is_some(),
                    "pattern {pattern} row {row} moved by an even step"
                );
                moved += (shift != Some(0)) as usize;
            }
        }
        assert!(moved > 20, "{moved}");
    }

    #[test]
    fn scan_lines_darken_every_other_band() {
        let mut picture = flat(4, 8, 200);
        let lines = ScanLines {
            amount: 1.0,
            unit: 1080.0,
        };
        assert_eq!(lines.band(), 2);
        scan_lines(&mut picture, &lines);
        let rows: Vec<u8> = picture.planes[0].chunks(4).map(|row| row[0]).collect();
        assert_eq!(rows, [200, 200, 108, 108, 200, 200, 108, 108]);
    }
}
