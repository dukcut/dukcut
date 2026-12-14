//! Color correction and effects on one picture, before it is composited.
//!
//! Like the compositor, everything works on planar BT.709 limited-range
//! Y'CbCr. The color settings are defined on R'G'B' but each one only
//! scales, offsets or turns luma and chroma, so none needs a round trip.
//! Curves and LUTs do not, so [`tone`] goes to R'G'B' and back, one 2×2
//! block of luma with its chroma sample at a time.

use rayon::prelude::*;

use crate::Yuv420;

mod glow;
mod mosaic;
mod noise;
mod planes;
mod streaks;
mod warp;

pub use glow::{Glow, glow};
pub use mosaic::{Pixelate, pixelate};
pub use noise::{Glitch, Grain, ScanLines, glitch, grain, scan_lines};
pub use planes::sample;
pub use streaks::{
    Spin, Streak, Zoom, directional_blur, directional_blur_plane, spin_blur, zoom_blur,
};
pub use warp::{Displace, Split, displace, lens, rgb_split};

/// Below this many samples of work, one thread does all of it.
const PARALLEL_WORK: usize = 1 << 15;

/// Columns of a plane blurred together, top to bottom.
const BAND: usize = 64;

/// An 8-bit planar 4:2:0 picture with unpadded rows, changed in place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Y', Cb and Cr; the chroma planes are `width.div_ceil(2)` by
    /// `height.div_ceil(2)`.
    pub planes: [Vec<u8>; 3],
    /// Opacity of each pixel, `width` by `height`. Opaque when `None`.
    pub alpha: Option<Vec<u8>>,
}

impl Picture {
    /// Size of each chroma plane.
    pub fn chroma_size(&self) -> (usize, usize) {
        (
            self.width.div_ceil(2) as usize,
            self.height.div_ceil(2) as usize,
        )
    }

    /// Makes this a copy of `layer`, reusing its buffers.
    pub fn copy_from(&mut self, layer: &Yuv420<'_>) {
        self.width = layer.width;
        self.height = layer.height;
        let (w, h) = (layer.width as usize, layer.height as usize);
        let (cw, ch) = self.chroma_size();
        let copy = |into: &mut Vec<u8>, from: &[u8], stride: usize, (w, h): (usize, usize)| {
            into.clear();
            for row in 0..h {
                into.extend_from_slice(&from[row * stride..][..w]);
            }
        };
        for (p, plane) in self.planes.iter_mut().enumerate() {
            let size = if p == 0 { (w, h) } else { (cw, ch) };
            copy(plane, layer.planes[p], layer.strides[p] as usize, size);
        }
        match layer.alpha {
            None => self.alpha = None,
            Some((from, stride)) => {
                let alpha = self.alpha.get_or_insert_with(Vec::new);
                copy(alpha, from, stride as usize, (w, h));
            }
        }
    }

    /// Copies `layer` into this picture, mirroring horizontally when `flip_x`
    /// and vertically when `flip_y`.
    pub fn flip_from(&mut self, layer: &Yuv420<'_>, flip_x: bool, flip_y: bool) {
        self.width = layer.width;
        self.height = layer.height;
        let (w, h) = (layer.width as usize, layer.height as usize);
        let (cw, ch) = self.chroma_size();
        let copy = |into: &mut Vec<u8>, from: &[u8], stride: usize, (w, h): (usize, usize)| {
            into.clear();
            into.reserve(w * h);
            for row in 0..h {
                let src_row = if flip_y { h - 1 - row } else { row };
                let slice = &from[src_row * stride..][..w];
                if flip_x {
                    into.extend(slice.iter().rev().copied());
                } else {
                    into.extend_from_slice(slice);
                }
            }
        };
        for (p, plane) in self.planes.iter_mut().enumerate() {
            let size = if p == 0 { (w, h) } else { (cw, ch) };
            copy(plane, layer.planes[p], layer.strides[p] as usize, size);
        }
        match layer.alpha {
            None => self.alpha = None,
            Some((from, stride)) => {
                let alpha = self.alpha.get_or_insert_with(Vec::new);
                copy(alpha, from, stride as usize, (w, h));
            }
        }
    }

    /// The picture as a layer to draw.
    pub fn layer(&self) -> Yuv420<'_> {
        let [y, u, v] = &self.planes;
        let chroma = self.width.div_ceil(2);
        Yuv420 {
            width: self.width,
            height: self.height,
            planes: [y, u, v],
            strides: [self.width, chroma, chroma],
            alpha: self.alpha.as_deref().map(|alpha| (alpha, self.width)),
        }
    }
}

/// A color correction. The default changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    /// Added to R'G'B', as a fraction of the range from black to white.
    pub brightness: f32,
    /// Multiplies the distance of R'G'B' from mid gray.
    pub contrast: f32,
    /// Luma goes to the power `1 / gamma`, between black and white.
    pub gamma: f32,
    /// Multiplies chroma.
    pub saturation: f32,
    /// Turns chroma, in degrees.
    pub hue: f32,
    /// Shifts white toward orange (positive) or blue, and black not at all.
    pub temperature: f32,
    /// Shifts white toward magenta (positive) or green.
    pub tint: f32,
}

impl Default for Grade {
    fn default() -> Self {
        Grade {
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            hue: 0.0,
            temperature: 0.0,
            tint: 0.0,
        }
    }
}

impl Grade {
    pub fn is_neutral(&self) -> bool {
        *self == Grade::default()
    }

    fn changes_luma(&self) -> bool {
        self.brightness != 0.0 || self.contrast != 1.0 || self.gamma != 1.0
    }

    fn changes_chroma(&self) -> bool {
        self.contrast != 1.0
            || self.saturation != 1.0
            || self.hue != 0.0
            || self.temperature != 0.0
            || self.tint != 0.0
    }
}

/// Tone curves as `[input, output]` points from 0 to 1, inputs rising;
/// see [`curve`]. An empty curve leaves its components alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Curves<'a> {
    /// Applies to R', G' and B', before the curve of each.
    pub master: &'a [[f64; 2]],
    pub r: &'a [[f64; 2]],
    pub g: &'a [[f64; 2]],
    pub b: &'a [[f64; 2]],
}

impl Curves<'_> {
    pub fn is_identity(&self) -> bool {
        [self.master, self.r, self.g, self.b]
            .iter()
            .all(|points| is_identity(points))
    }
}

fn is_identity(points: &[[f64; 2]]) -> bool {
    points.is_empty()
        || (points.iter().all(|[x, y]| x == y)
            && points.first().is_some_and(|p| p[0] == 0.0)
            && points.last().is_some_and(|p| p[0] == 1.0))
}

/// A LUT on full-range R'G'B'.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lut<'a> {
    /// A 3D LUT, interpolated tetrahedrally, or one 1D curve per component.
    pub three_d: bool,
    /// Entries along each axis, at least 2.
    pub size: usize,
    /// Inputs that map to the first and the last entry, per component.
    pub domain: [[f32; 3]; 2],
    /// `size³` entries with red changing fastest, or `size` for 1D.
    pub table: &'a [[f32; 3]],
}

impl Lut<'_> {
    /// The LUT's output for `rgb`, inputs held inside its domain.
    #[inline]
    pub fn sample(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let last = (n - 1) as f32;
        let mut index = [0usize; 3];
        let mut frac = [0f32; 3];
        for c in 0..3 {
            let [low, high] = [self.domain[0][c], self.domain[1][c]];
            let t = ((rgb[c] - low) / (high - low)).clamp(0.0, 1.0) * last;
            let i = (t as usize).min(n - 2);
            index[c] = i;
            frac[c] = t - i as f32;
        }
        let t = self.table;
        if !self.three_d {
            return [0, 1, 2].map(|c| {
                let (a, b) = (t[index[c]][c], t[index[c] + 1][c]);
                a + (b - a) * frac[c]
            });
        }
        let (dr, dg, db) = (1, n, n * n);
        let base = index[0] + index[1] * dg + index[2] * db;
        let at = |offset: usize| t[base + offset];
        let [fr, fg, fb] = frac;
        let c000 = at(0);
        let c111 = at(dr + dg + db);
        // The tetrahedron of the cell that holds the point: from c000 to
        // c111 along the axes in order of how far the point is along each.
        let (first, second, w) = if fr > fg {
            if fg > fb {
                (at(dr), at(dr + dg), [fr, fg, fb])
            } else if fr > fb {
                (at(dr), at(dr + db), [fr, fb, fg])
            } else {
                (at(db), at(dr + db), [fb, fr, fg])
            }
        } else if fb > fg {
            (at(db), at(dg + db), [fb, fg, fr])
        } else if fb > fr {
            (at(dg), at(dg + db), [fg, fb, fr])
        } else {
            (at(dg), at(dr + dg), [fg, fr, fb])
        };
        [0, 1, 2].map(|c| {
            c000[c]
                + w[0] * (first[c] - c000[c])
                + w[1] * (second[c] - first[c])
                + w[2] * (c111[c] - second[c])
        })
    }
}

/// Curves, then a LUT mixed in by `intensity`. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone<'a> {
    pub curves: Curves<'a>,
    pub lut: Option<Lut<'a>>,
    /// How much of the LUT's change applies, from 0 to 1.
    pub intensity: f32,
}

impl Tone<'_> {
    pub fn is_neutral(&self) -> bool {
        self.curves.is_identity() && (self.lut.is_none() || self.intensity <= 0.0)
    }
}

/// Reduces each R'G'B' channel to `levels` tonal steps, optionally softened
/// across band boundaries for a painterly gouache/illustration look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posterize {
    /// Tonal steps per channel, 2 to 64.
    pub levels: f32,
    /// Smoothness of transitions between adjacent bands, 0 (hard) to 1 (soft).
    pub softness: f32,
    /// Mix with the original picture, 0 (off) to 1 (full).
    pub amount: f32,
}

impl Default for Posterize {
    fn default() -> Self {
        Posterize {
            levels: 6.0,
            softness: 0.0,
            amount: 0.0,
        }
    }
}

impl Posterize {
    pub fn is_neutral(&self) -> bool {
        self.amount <= 0.0 || self.levels < 2.0
    }
}

/// Everything [`apply`] does to a picture. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look<'a> {
    pub grade: Grade,
    /// Curves and LUT, after `grade`.
    pub tone: Tone<'a>,
    /// Strength of [`lens`].
    pub lens: f32,
    /// See [`displace`].
    pub displace: Displace,
    /// See [`rgb_split`].
    pub rgb_split: Split,
    /// Strength of [`sharpen`].
    pub sharpen: f32,
    /// See [`glow`].
    pub glow: Glow,
    /// Strength of [`vignette`].
    pub vignette: f32,
    /// Radius of [`blur`], in pixels of the picture.
    pub blur: f32,
    /// See [`directional_blur`].
    pub directional_blur: Streak,
    /// See [`zoom_blur`].
    pub zoom_blur: Zoom,
    /// See [`spin_blur`].
    pub spin_blur: Spin,
    /// See [`pixelate`].
    pub pixelate: Pixelate,
    /// See [`posterize`].
    pub posterize: Posterize,
    /// See [`glitch`].
    pub glitch: Glitch,
    /// See [`scan_lines`].
    pub scan_lines: ScanLines,
    /// See [`grain`].
    pub grain: Grain,
}

impl Look<'_> {
    pub fn is_neutral(&self) -> bool {
        self.grade.is_neutral()
            && self.tone.is_neutral()
            && self.lens == 0.0
            && self.displace.is_neutral()
            && self.rgb_split.is_neutral()
            && self.sharpen == 0.0
            && self.glow.is_neutral()
            && self.vignette == 0.0
            && self.blur == 0.0
            && self.directional_blur.is_neutral()
            && self.zoom_blur.is_neutral()
            && self.spin_blur.is_neutral()
            && self.pixelate.is_neutral()
            && self.posterize.is_neutral()
            && self.glitch.is_neutral()
            && self.scan_lines.is_neutral()
            && self.grain.is_neutral()
    }
}

/// Makes `picture` a copy of `layer` changed by `look`: the color
/// correction, the curves and the LUT, then the effects in a fixed order:
/// the lens, the RGB split, sharpening, the glow, the vignette, the blur,
/// the directional blur, the zoom blur, the spin blur, the mosaic, the
/// glitch, the scan lines and the grain. Returns how many
/// pixels the picture grew by on each side, which only the effects that
/// spread a picture with transparency past its edges do. The vignette and
/// the centers of the zoom and spin blurs stay where they are on the
/// picture as it was before it grew, and so do the blocks of the mosaic.
pub fn apply(layer: &Yuv420<'_>, look: &Look<'_>, picture: &mut Picture) -> u32 {
    picture.copy_from(layer);
    grade(picture, &look.grade);
    tone(picture, &look.tone);
    let mut grown = lens(picture, look.lens);
    grown += displace(picture, &look.displace);
    grown += rgb_split(picture, &look.rgb_split);
    sharpen(picture, look.sharpen);
    grown += glow(picture, &look.glow);
    vignette_within(picture, look.vignette, grown as usize);
    grown += blur(picture, look.blur);
    grown += directional_blur(picture, &look.directional_blur);
    grown += streaks::zoom_blur_within(picture, &look.zoom_blur, grown as usize);
    grown += streaks::spin_blur_within(picture, &look.spin_blur, grown as usize);
    let origin = look.pixelate.origin.map(|v| v + grown as f32);
    pixelate(
        picture,
        &Pixelate {
            origin,
            ..look.pixelate
        },
    );
    posterize(picture, &look.posterize);
    glitch(picture, &look.glitch);
    scan_lines(picture, &look.scan_lines);
    grain(picture, &look.grain);
    grown
}

/// How far from a pixel, at most, the picture can be that what [`apply`]
/// makes of that pixel depends on, for a picture without transparency:
/// `Some` when only the color correction, sharpening, the blur and the
/// mosaic are on, `None` when an effect works on the picture as a whole
/// or, as the glitch, the scan lines and the grain, by where a pixel is
/// on it.
/// The color correction works on 2×2 blocks, so a part of a picture
/// starting on even rows and columns, `reach` larger than a region on
/// every side, gives that region the pixels the whole picture would, but
/// for the rounding of the blur's running sums.
pub fn reach(look: &Look<'_>) -> Option<u32> {
    let local = look.lens == 0.0
        && look.displace.is_neutral()
        && look.rgb_split.is_neutral()
        && look.glow.is_neutral()
        && look.vignette == 0.0
        && look.directional_blur.is_neutral()
        && look.zoom_blur.is_neutral()
        && look.spin_blur.is_neutral()
        && look.glitch.is_neutral()
        && look.scan_lines.is_neutral()
        && look.grain.is_neutral();
    if !local {
        return None;
    }
    let deviation = look.blur.max(0.0) / 2.0;
    // Three boxes reach `3 × (whole + 1)` samples; chroma samples are two
    // pixels apart.
    let boxes = |deviation: f32| BoxBlur::new(deviation).map_or(0, |b| 3 * (b.whole + 1));
    let blur = boxes(deviation).max(2 * boxes(deviation / 2.0));
    let sharpen = if look.sharpen > 0.0 { 1 } else { 0 };
    let block = look.pixelate.block();
    Some((blur + sharpen + block + 2) as u32)
}

/// `v` rounded to a code value between `low` and `high`.
#[inline]
fn code(v: f32, low: f32, high: f32) -> u8 {
    // Truncating a positive number rounds it down.
    (v.clamp(low, high) + 0.5) as u8
}

/// How Cb and Cr of white change, as fractions of their range, when
/// `[r, g, b]` is added to its R'G'B'.
fn chroma_of([r, g, b]: [f32; 3]) -> [f32; 2] {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [(b - y) / 1.8556, (r - y) / 1.5748]
}

/// Applies a color correction: luma through a table, then chroma turned,
/// scaled and shifted by each block's luma. Code values end inside the
/// limited range; what `grade` leaves alone is not touched.
pub fn grade(picture: &mut Picture, grade: &Grade) {
    if grade.changes_luma() {
        let mut table = [0u8; 256];
        for (value, out) in table.iter_mut().enumerate() {
            let mut y = (value as f64 - 16.0) / 219.0 + grade.brightness as f64;
            y = (y - 0.5) * grade.contrast as f64 + 0.5;
            if grade.gamma != 1.0 {
                y = y.max(0.0).powf(1.0 / grade.gamma as f64);
            }
            *out = code((16.0 + 219.0 * y) as f32, 16.0, 235.0);
        }
        let plane = &mut picture.planes[0];
        let work = |chunk: &mut [u8]| chunk.iter_mut().for_each(|v| *v = table[*v as usize]);
        match plane.len() < PARALLEL_WORK {
            true => work(plane),
            false => plane.par_chunks_mut(PARALLEL_WORK).for_each(work),
        }
    }
    if !grade.changes_chroma() {
        return;
    }
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    if w == 0 || h == 0 {
        return;
    }
    let k = grade.contrast * grade.saturation;
    let (sin, cos) = (grade.hue as f64).to_radians().sin_cos();
    let (a, b) = (k * cos as f32, k * sin as f32);
    // At white, temperature 1 makes the change of adding a fifth to red
    // and taking a fifth from blue; tint 1 that of adding a tenth to red
    // and blue and taking a fifth from green. Luma stays.
    let warm = chroma_of([0.2, 0.0, -0.2]);
    let magenta = chroma_of([0.1, -0.2, 0.1]);
    let shift = [0, 1].map(|n| (grade.temperature * warm[n] + grade.tint * magenta[n]) * 224.0);
    let [y, u, v] = &mut picture.planes;
    let y = &*y;
    let row = |r: usize, us: &mut [u8], vs: &mut [u8]| {
        let top = &y[2 * r * w..][..w];
        let bottom = &y[(2 * r + 1).min(h - 1) * w..][..w];
        for c in 0..cw {
            let (x0, x1) = (2 * c, (2 * c + 1).min(w - 1));
            let sum = top[x0] as u32 + top[x1] as u32 + bottom[x0] as u32 + bottom[x1] as u32;
            // How far the block is from black to white.
            let white = ((sum as f32 * 0.25 - 16.0) / 219.0).clamp(0.0, 1.0);
            let (cb, cr) = (us[c] as f32 - 128.0, vs[c] as f32 - 128.0);
            us[c] = code(128.0 + a * cb - b * cr + white * shift[0], 16.0, 240.0);
            vs[c] = code(128.0 + b * cb + a * cr + white * shift[1], 16.0, 240.0);
        }
    };
    match cw * ch < PARALLEL_WORK {
        true => u
            .chunks_mut(cw)
            .zip(v.chunks_mut(cw))
            .take(ch)
            .enumerate()
            .for_each(|(r, (us, vs))| row(r, us, vs)),
        false => u
            .par_chunks_mut(cw)
            .zip(v.par_chunks_mut(cw))
            .take(ch)
            .enumerate()
            .for_each(|(r, (us, vs))| row(r, us, vs)),
    }
}

/// Samples of a curve table, from input 0 to 1.
const CURVE_SAMPLES: usize = 1024;

/// The monotone cubic through `points` (`[input, output]`, inputs rising)
/// at `x`: Fritsch–Carlson slopes, so between two points the curve stays
/// between their outputs and never overshoots. Level before the first
/// point and after the last; `x` itself when there are no points.
pub fn curve(points: &[[f64; 2]], x: f64) -> f64 {
    match points {
        [] => x,
        [only] => only[1],
        _ => {
            let last = points.len() - 1;
            if x <= points[0][0] {
                return points[0][1];
            }
            if x >= points[last][0] {
                return points[last][1];
            }
            let k = points.partition_point(|p| p[0] <= x) - 1;
            let slopes = |k: usize| slope(points, k);
            let ([x0, y0], [x1, y1]) = (points[k], points[k + 1]);
            let h = x1 - x0;
            let t = (x - x0) / h;
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * y0
                + (t3 - 2.0 * t2 + t) * h * slopes(k)
                + (-2.0 * t3 + 3.0 * t2) * y1
                + (t3 - t2) * h * slopes(k + 1)
        }
    }
}

/// The curve's slope at point `k`: the secant at the ends, a weighted
/// harmonic mean of the secants on each side inside, and flat where they
/// differ in sign or one is level.
fn slope(points: &[[f64; 2]], k: usize) -> f64 {
    let secant = |k: usize| {
        let ([x0, y0], [x1, y1]) = (points[k], points[k + 1]);
        ((y1 - y0) / (x1 - x0), x1 - x0)
    };
    let last = points.len() - 1;
    if k == 0 {
        return secant(0).0;
    }
    if k == last {
        return secant(last - 1).0;
    }
    let ((before, h0), (after, h1)) = (secant(k - 1), secant(k));
    if before * after <= 0.0 {
        return 0.0;
    }
    let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w1 + w2) / (w1 / before + w2 / after)
}

/// One curve sampled evenly from input 0 to 1.
struct Table(Vec<f32>);

impl Table {
    /// Each component's curve after the master curve, or `None` for one
    /// left alone.
    fn of(master: &[[f64; 2]], own: &[[f64; 2]]) -> Option<Table> {
        if is_identity(master) && is_identity(own) {
            return None;
        }
        let last = (CURVE_SAMPLES - 1) as f64;
        Some(Table(
            (0..CURVE_SAMPLES)
                .map(|n| curve(own, curve(master, n as f64 / last)) as f32)
                .collect(),
        ))
    }

    #[inline]
    fn at(&self, v: f32) -> f32 {
        let t = v.clamp(0.0, 1.0) * (CURVE_SAMPLES - 1) as f32;
        let i = (t as usize).min(CURVE_SAMPLES - 2);
        let f = t - i as f32;
        self.0[i] + (self.0[i + 1] - self.0[i]) * f
    }
}

/// Applies curves and a LUT on R'G'B': the curves, then the LUT, its
/// change scaled by `tone.intensity`. Each 2×2 block of luma goes to
/// R'G'B' with its chroma sample and back; each pixel keeps its own luma
/// and the block's chroma becomes the mean of its pixels'. Code values end
/// inside the limited range; a neutral `tone` changes nothing.
pub fn tone(picture: &mut Picture, tone: &Tone<'_>) {
    if tone.is_neutral() {
        return;
    }
    let curves = &tone.curves;
    let tables = [curves.r, curves.g, curves.b].map(|own| Table::of(curves.master, own));
    let lut = tone.lut.filter(|_| tone.intensity > 0.0);
    let mix = tone.intensity.min(1.0);
    map_rgb(picture, |mut rgb| {
        for (value, table) in rgb.iter_mut().zip(&tables) {
            if let Some(table) = table {
                *value = table.at(*value);
            }
        }
        if let Some(lut) = &lut {
            let looked = lut.sample(rgb);
            for (value, looked) in rgb.iter_mut().zip(looked) {
                *value += (looked - *value) * mix;
            }
        }
        rgb
    });
}

/// Posterizes each R'G'B' channel to `posterize.levels` steps, optionally
/// softened across band boundaries via Hermite smoothstep and blended back
/// with the original by `posterize.amount`.
pub fn posterize(picture: &mut Picture, posterize: &Posterize) {
    if posterize.is_neutral() {
        return;
    }
    let steps = (posterize.levels - 1.0).max(1.0);
    let softness = posterize.softness.clamp(0.0, 1.0);
    let amount = posterize.amount.clamp(0.0, 1.0);
    let quant = |x: f32| -> f32 {
        let clamped = x.clamp(0.0, 1.0);
        let s = clamped * steps;
        let q = if softness <= 0.0 {
            s.round() / steps
        } else {
            let base = s.floor();
            if base >= steps {
                1.0
            } else {
                let frac = s - base;
                let half = 0.5 * softness;
                let u = ((frac - (0.5 - half)) / (2.0 * half)).clamp(0.0, 1.0);
                let smooth = u * u * (3.0 - 2.0 * u);
                ((base + smooth) / steps).clamp(0.0, 1.0)
            }
        };
        clamped + (q - clamped) * amount
    };
    map_rgb(picture, |[r, g, b]| [quant(r), quant(g), quant(b)]);
}

/// Runs `change` on every pixel in full-range R'G'B', processing one 2×2
/// luma block with its shared chroma sample at a time.
fn map_rgb(picture: &mut Picture, change: impl Fn([f32; 3]) -> [f32; 3] + Sync) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let (cw, ch) = picture.chroma_size();
    let [y, u, v] = &mut picture.planes;
    let rows = |(lumas, (us, vs)): (&mut [u8], (&mut [u8], &mut [u8]))| {
        let lines = lumas.len() / w;
        for c in 0..cw {
            let (cb, cr) = (
                (us[c] as f32 - 128.0) / 224.0,
                (vs[c] as f32 - 128.0) / 224.0,
            );
            let (red, green, blue) = (1.5748 * cr, -0.187_324 * cb - 0.468_124 * cr, 1.8556 * cb);
            let (mut sum_cb, mut sum_cr, mut count) = (0f32, 0f32, 0f32);
            for line in 0..lines {
                for x in 2 * c..(2 * c + 2).min(w) {
                    let at = line * w + x;
                    let luma = (lumas[at] as f32 - 16.0) / 219.0;
                    let [r, g, b] = change([luma + red, luma + green, luma + blue]);
                    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    lumas[at] = code(16.0 + 219.0 * luma, 16.0, 235.0);
                    sum_cb += (b - luma) / 1.8556;
                    sum_cr += (r - luma) / 1.5748;
                    count += 1.0;
                }
            }
            us[c] = code(128.0 + 224.0 * sum_cb / count, 16.0, 240.0);
            vs[c] = code(128.0 + 224.0 * sum_cr / count, 16.0, 240.0);
        }
    };
    let y = &mut y[..w * h];
    match w * h < PARALLEL_WORK {
        true => y
            .chunks_mut(2 * w)
            .zip(u.chunks_mut(cw).zip(v.chunks_mut(cw)))
            .take(ch)
            .for_each(rows),
        false => y
            .par_chunks_mut(2 * w)
            .zip(u.par_chunks_mut(cw).zip(v.par_chunks_mut(cw)))
            .take(ch)
            .for_each(rows),
    }
}

/// A chroma key: which color of a picture to make transparent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromaKey {
    /// The screen's color, in R'G'B'.
    pub color: [u8; 3],
    /// Chroma distance from the key within which a pixel is removed
    /// entirely; Cb and Cr each span 1 from one end of their range to the other.
    pub tolerance: f32,
    /// How much farther its opacity rises from 0 to 1. A hard edge when 0.
    pub softness: f32,
    /// From 0 to 1, how much of the chroma that leans toward the key's to
    /// take out of every sample.
    pub spill: f32,
}

/// The chroma of an R'G'B' color, from -0.5 to 0.5.
fn chroma_of_color(color: [u8; 3]) -> [f32; 2] {
    let [r, g, b] = color.map(|c| c as f32 / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [(b - y) / 1.8556, (r - y) / 1.5748]
}

/// Keys out the color of `key.color`: each pixel's opacity is multiplied by
/// how far its chroma is from the key's, 0 within `tolerance` and rising
/// to 1 over `softness` beyond it. Chroma is read between the half-size
/// samples, so the matte has the luma's resolution and a smooth edge. Then
/// `spill` takes the part that leans toward the key out of every chroma
/// sample, which removes the screen's cast from what is kept; luma stays.
pub fn chroma_key(picture: &mut Picture, key: &ChromaKey) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let (cw, ch) = picture.chroma_size();
    let target = chroma_of_color(key.color);
    let (tolerance, softness) = (key.tolerance.max(0.0), key.softness.max(0.0));
    // Where between two chroma samples each pixel's center falls: chroma
    // sits in the middle of its 2×2 block.
    let taps = |count: usize, size: usize| -> Vec<(usize, usize, f32)> {
        (0..count)
            .map(|n| {
                let at = ((n as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (size - 1) as f32);
                let first = at as usize;
                (first, (first + 1).min(size - 1), at - first as f32)
            })
            .collect()
    };
    let (across, down) = (taps(w, cw), taps(h, ch));
    let [_, u, v] = &picture.planes;
    let sample =
        |plane: &[u8], (x0, x1, fx): (usize, usize, f32), (y0, y1, fy): (usize, usize, f32)| {
            let at = |x: usize, y: usize| plane[y * cw + x] as f32;
            let upper = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
            let lower = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
            (upper + (lower - upper) * fy - 128.0) / 224.0
        };
    let row = |y: usize, out: &mut [u8]| {
        for (x, out) in out.iter_mut().enumerate() {
            let cb = sample(u, across[x], down[y]) - target[0];
            let cr = sample(v, across[x], down[y]) - target[1];
            let distance = cb.hypot(cr);
            let shown = match softness > 0.0 {
                true => ((distance - tolerance) / softness).clamp(0.0, 1.0),
                false => (distance > tolerance) as u8 as f32,
            };
            *out = code(shown * 255.0, 0.0, 255.0);
        }
    };
    let mut matte = vec![0u8; w * h];
    match w * h < PARALLEL_WORK {
        true => matte
            .chunks_mut(w)
            .enumerate()
            .for_each(|(y, out)| row(y, out)),
        false => matte
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, out)| row(y, out)),
    }
    match &mut picture.alpha {
        None => picture.alpha = Some(matte),
        Some(alpha) => {
            for (alpha, shown) in alpha.iter_mut().zip(&matte) {
                *alpha = ((*alpha as u32 * *shown as u32 + 127) / 255) as u8;
            }
        }
    }
    let length = target[0].hypot(target[1]);
    let spill = key.spill.clamp(0.0, 1.0);
    if spill <= 0.0 || length < 1e-4 {
        return;
    }
    let toward = target.map(|t| t / length);
    let [_, u, v] = &mut picture.planes;
    for (cb, cr) in u[..cw * ch].iter_mut().zip(&mut v[..cw * ch]) {
        let c = [(*cb as f32 - 128.0) / 224.0, (*cr as f32 - 128.0) / 224.0];
        let along = c[0] * toward[0] + c[1] * toward[1];
        if along > 0.0 {
            let take = spill * along;
            *cb = code(128.0 + 224.0 * (c[0] - take * toward[0]), 16.0, 240.0);
            *cr = code(128.0 + 224.0 * (c[1] - take * toward[1]), 16.0, 240.0);
        }
    }
}

/// A luma key: which end of the brightness of a picture to make transparent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LumaKey {
    /// Removes what is bright instead of what is dark.
    pub keep_dark: bool,
    /// How close to black (with `keep_dark`, white) a pixel may be and
    /// still be removed entirely, as a fraction of the range from black to
    /// white.
    pub threshold: f32,
    /// How much farther its opacity rises from 0 to 1. A hard edge when 0.
    pub softness: f32,
    /// Takes the black (with `keep_dark`, white) out of the colors of what
    /// is left partly transparent.
    pub unmultiply: bool,
}

/// Keys out the dark (or, with `keep_dark`, the bright) end of the
/// picture: each pixel's opacity is multiplied by how far its luma (black
/// 0, white 1) is from that end, 0 within `threshold` and rising to 1 over
/// `softness` beyond it. With `unmultiply`, the colors of what is left
/// partly transparent are taken as mixes of their own with black (or
/// white) by that opacity, and given their own back: luma per pixel, the
/// chroma of each 2×2 block by its pixels' mean opacity.
pub fn luma_key(picture: &mut Picture, key: &LumaKey) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let (threshold, softness) = (key.threshold.clamp(0.0, 1.0), key.softness.clamp(0.0, 1.0));
    let shown = |luma: u8| {
        let level = (luma as f32 - 16.0) / 219.0;
        let away = match key.keep_dark {
            true => 1.0 - level,
            false => level,
        };
        let shown = match softness > 0.0 {
            true => ((away - threshold) / softness).clamp(0.0, 1.0),
            false => (away > threshold) as u8 as f32,
        };
        code(shown * 255.0, 0.0, 255.0)
    };
    let table: Vec<u8> = (0..=255u8).map(shown).collect();
    let matte: Vec<u8> = picture.planes[0][..w * h]
        .iter()
        .map(|&luma| table[luma as usize])
        .collect();
    if key.unmultiply {
        // What the partly clear pixels were mixed with.
        let under = match key.keep_dark {
            true => 235.0,
            false => 16.0,
        };
        let own = |value: u8, under: f32, opacity: f32, (low, high): (f32, f32)| {
            code(under + (value as f32 - under) / opacity, low, high)
        };
        for (luma, &opacity) in picture.planes[0][..w * h].iter_mut().zip(&matte) {
            if opacity != 0 && opacity != 255 {
                *luma = own(*luma, under, opacity as f32 / 255.0, (16.0, 235.0));
            }
        }
        let (cw, ch) = picture.chroma_size();
        let [_, u, v] = &mut picture.planes;
        for cy in 0..ch {
            for cx in 0..cw {
                let (mut sum, mut count) = (0u32, 0u32);
                for y in 2 * cy..(2 * cy + 2).min(h) {
                    for x in 2 * cx..(2 * cx + 2).min(w) {
                        sum += matte[y * w + x] as u32;
                        count += 1;
                    }
                }
                if sum == 0 || sum == 255 * count {
                    continue;
                }
                let opacity = sum as f32 / (255 * count) as f32;
                let at = cy * cw + cx;
                u[at] = own(u[at], 128.0, opacity, (16.0, 240.0));
                v[at] = own(v[at], 128.0, opacity, (16.0, 240.0));
            }
        }
    }
    match &mut picture.alpha {
        None => picture.alpha = Some(matte),
        Some(alpha) => {
            for (alpha, shown) in alpha.iter_mut().zip(&matte) {
                *alpha = ((*alpha as u32 * *shown as u32 + 127) / 255) as u8;
            }
        }
    }
}

/// Unsharp masking of luma: each pixel moves away from the mean of its
/// 3×3 neighbourhood (weights 1-2-1 both ways, edges repeated) by
/// `amount` times the difference.
pub fn sharpen(picture: &mut Picture, amount: f32) {
    let k = (amount.max(0.0) * 256.0).round() as i32;
    let (w, h) = (picture.width as usize, picture.height as usize);
    if k == 0 || w == 0 || h == 0 {
        return;
    }
    let source = picture.planes[0].clone();
    let line = |r: usize| &source[r.min(h - 1) * w..][..w];
    let row = |r: usize, out: &mut [u8]| {
        let (above, middle, below) = (line(r.saturating_sub(1)), line(r), line(r + 1));
        let column = |x: usize| above[x] as i32 + 2 * middle[x] as i32 + below[x] as i32;
        for (x, out) in out.iter_mut().enumerate() {
            let around = column(x.saturating_sub(1)) + 2 * column(x) + column((x + 1).min(w - 1));
            let detail = 16 * middle[x] as i32 - around;
            let moved = middle[x] as i32 + ((k * detail + 2048) >> 12);
            *out = moved.clamp(16, 235) as u8;
        }
    };
    let plane = &mut picture.planes[0][..w * h];
    match w * h < PARALLEL_WORK {
        true => plane
            .chunks_mut(w)
            .enumerate()
            .for_each(|(r, out)| row(r, out)),
        false => plane
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(r, out)| row(r, out)),
    }
}

/// Darkens the picture toward its corners, `amount` from 0 to 1: R'G'B'
/// is multiplied by a factor that falls smoothly from 1 inside an ellipse
/// matching the picture to `1 - amount` at the corners.
pub fn vignette(picture: &mut Picture, amount: f32) {
    vignette_within(picture, amount, 0);
}

/// [`vignette`] of the picture inside a border `inset` pixels wide, which
/// the picture has grown by: the ellipse matches what is inside it.
fn vignette_within(picture: &mut Picture, amount: f32, inset: usize) {
    let amount = amount.clamp(0.0, 1.0);
    let (w, h) = (picture.width as usize, picture.height as usize);
    if amount == 0.0 || w <= 2 * inset || h <= 2 * inset {
        return;
    }
    let (cw, ch) = picture.chroma_size();
    let margin = inset as f32;
    // Squared distance from the middle along one side, at pixel centers
    // `step` apart: 1 at the edges.
    let squares = |count: usize, step: f32, size: usize| -> Vec<f32> {
        let inside = (size - 2 * inset) as f32;
        (0..count)
            .map(|n| (((n as f32 + 0.5) * step - margin) * 2.0 / inside - 1.0).powi(2))
            .collect()
    };
    let factor = move |x2: f32, y2: f32| {
        let r = ((x2 + y2) * 0.5).sqrt();
        let t = ((r - 0.4) / 0.6).clamp(0.0, 1.0);
        1.0 - amount * t * t * (3.0 - 2.0 * t)
    };
    for (p, plane) in picture.planes.iter_mut().enumerate() {
        let (pw, ph, step, center) = match p {
            0 => (w, h, 1.0, 16.0),
            _ => (cw, ch, 2.0, 128.0),
        };
        let (across, down) = (squares(pw, step, w), squares(ph, step, h));
        let row = |r: usize, out: &mut [u8]| {
            for (value, &x2) in out.iter_mut().zip(&across) {
                let moved = center + (*value as f32 - center) * factor(x2, down[r]);
                *value = code(moved, 0.0, 255.0);
            }
        };
        let plane = &mut plane[..pw * ph];
        match pw * ph < PARALLEL_WORK {
            true => plane
                .chunks_mut(pw)
                .enumerate()
                .for_each(|(r, out)| row(r, out)),
            false => plane
                .par_chunks_mut(pw)
                .enumerate()
                .for_each(|(r, out)| row(r, out)),
        }
    }
}

/// Blurs the picture like a CSS shadow with a blur radius of `radius`
/// pixels: a Gaussian with a deviation of half that, as three box blurs
/// whose width can be any fraction. A picture without transparency keeps
/// its edges, its edge pixels repeated outward. One with transparency
/// softens its outline too: it grows by enough transparent pixels on each
/// side for the blur to fade out, and its color is blurred weighted by
/// opacity, so clear pixels do not tint it. Returns that growth.
pub fn blur(picture: &mut Picture, radius: f32) -> u32 {
    let deviation = radius.max(0.0) / 2.0;
    let Some(luma) = BoxBlur::new(deviation) else {
        return 0;
    };
    if picture.width == 0 || picture.height == 0 {
        return 0;
    }
    // Chroma has half as many samples each way.
    let chroma = BoxBlur::new(deviation / 2.0);
    let pass = |p: usize| match p {
        0 => Some(&luma),
        _ => chroma.as_ref(),
    };
    if picture.alpha.is_none() {
        let (w, h) = (picture.width as usize, picture.height as usize);
        let (cw, ch) = picture.chroma_size();
        for (p, plane) in picture.planes.iter_mut().enumerate() {
            let Some(pass) = pass(p) else { continue };
            let (pw, ph) = if p == 0 { (w, h) } else { (cw, ch) };
            let mut values: Vec<f32> = plane[..pw * ph].iter().map(|&v| v as f32).collect();
            pass.plane(&mut values, pw, ph);
            for (out, value) in plane.iter_mut().zip(&values) {
                *out = code(*value, 0.0, 255.0);
            }
        }
        return 0;
    }

    // Far enough for three boxes to fade out, and even for chroma.
    let margin = (3 * (luma.whole + 1)).div_ceil(2) * 2;
    grow(picture, margin);
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    let alpha = picture.alpha.as_mut().expect("checked above");
    let mut opacity: Vec<f32> = alpha.iter().map(|&a| a as f32).collect();
    // Each chroma sample's opacity is that of its block.
    let mut block_opacity = vec![0f32; cw * ch];
    for (n, out) in block_opacity.iter_mut().enumerate() {
        let (x, y) = (n % cw * 2, n / cw * 2);
        let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
        *out =
            (opacity[y * w + x] + opacity[y * w + x1] + opacity[y1 * w + x] + opacity[y1 * w + x1])
                / 4.0;
    }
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
    luma.plane(&mut opacity, w, h);
    if let Some(chroma) = &chroma {
        chroma.plane(&mut block_opacity, cw, ch);
    }
    for (p, color) in colors.iter_mut().enumerate() {
        let (pw, ph, weights, empty) = match p {
            0 => (w, h, &opacity, 16.0),
            _ => (cw, ch, &block_opacity, 128.0),
        };
        if let Some(pass) = pass(p) {
            pass.plane(color, pw, ph);
        }
        let (low, high) = if p == 0 { (16.0, 235.0) } else { (16.0, 240.0) };
        for ((out, &sum), &weight) in picture.planes[p].iter_mut().zip(color.iter()).zip(weights) {
            // Where nothing is left to see, the color does not matter.
            *out = match weight > 1e-3 {
                true => code(sum / weight, low, high),
                false => empty as u8,
            };
        }
    }
    for (out, &value) in alpha.iter_mut().zip(&opacity) {
        *out = code(value, 0.0, 255.0);
    }
    margin as u32
}

/// Adds `margin` transparent pixels around a picture with transparency.
fn grow(picture: &mut Picture, margin: usize) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = picture.chroma_size();
    let (nw, nh) = (w + 2 * margin, h + 2 * margin);
    let padded = |plane: &[u8], (pw, ph): (usize, usize), margin: usize, fill: u8| {
        let width = pw + 2 * margin;
        let mut out = vec![fill; width * (ph + 2 * margin)];
        for row in 0..ph {
            out[(row + margin) * width + margin..][..pw].copy_from_slice(&plane[row * pw..][..pw]);
        }
        out
    };
    let [y, u, v] = &picture.planes;
    picture.planes = [
        padded(y, (w, h), margin, 16),
        padded(u, (cw, ch), margin / 2, 128),
        padded(v, (cw, ch), margin / 2, 128),
    ];
    let alpha = picture
        .alpha
        .as_deref()
        .expect("only pictures with transparency grow");
    picture.alpha = Some(padded(alpha, (w, h), margin, 0));
    (picture.width, picture.height) = (nw as u32, nh as u32);
}

/// Three passes of a box filter `2 × (whole + fraction) + 1` samples wide:
/// the samples up to `whole` away count fully, the next on each side by
/// `fraction`. Past the ends of a line its end samples repeat.
struct BoxBlur {
    whole: usize,
    fraction: f32,
}

impl BoxBlur {
    /// The passes that blur like a Gaussian with `deviation`, if it is
    /// large enough to show.
    fn new(deviation: f32) -> Option<Self> {
        // Three boxes of width `2r + 1` have a variance of `(2r + 1)² - 1) / 4`.
        let half = ((4.0 * deviation * deviation + 1.0).sqrt() - 1.0) / 2.0;
        (half >= 1.0 / 64.0).then(|| BoxBlur {
            whole: half.floor() as usize,
            fraction: half.fract(),
        })
    }

    /// Blurs a `width` by `height` plane, rows then columns.
    fn plane(&self, values: &mut [f32], width: usize, height: usize) {
        let rows = |line: &mut [f32], spare: &mut Vec<f32>| {
            for _ in 0..3 {
                self.line(line, spare);
            }
        };
        match width * height < PARALLEL_WORK {
            true => {
                let mut spare = Vec::new();
                values
                    .chunks_mut(width)
                    .for_each(|line| rows(line, &mut spare));
            }
            false => values
                .par_chunks_mut(width)
                .for_each_init(Vec::new, |spare, line| rows(line, spare)),
        }
        // Columns a band at a time, each band gathered row after row.
        let values_ref = &*values;
        let band = |n: usize| {
            let left = n * BAND;
            let lanes = BAND.min(width - left);
            let mut lines: Vec<[f32; BAND]> = (0..height)
                .map(|y| {
                    let mut line = [0f32; BAND];
                    line[..lanes].copy_from_slice(&values_ref[y * width + left..][..lanes]);
                    line
                })
                .collect();
            let mut spare = Vec::new();
            for _ in 0..3 {
                self.lanes(&mut lines, &mut spare);
            }
            lines
        };
        let count = width.div_ceil(BAND);
        let bands: Vec<Vec<[f32; BAND]>> = match width * height < PARALLEL_WORK {
            true => (0..count).map(band).collect(),
            false => (0..count).into_par_iter().map(band).collect(),
        };
        for (y, row) in values.chunks_mut(width).enumerate() {
            for (n, band) in bands.iter().enumerate() {
                let left = n * BAND;
                let lanes = BAND.min(width - left);
                row[left..][..lanes].copy_from_slice(&band[y][..lanes]);
            }
        }
    }

    /// One pass along `line`.
    fn line(&self, line: &mut [f32], padded: &mut Vec<f32>) {
        let (n, m) = (line.len(), self.whole);
        padded.clear();
        padded.extend(std::iter::repeat_n(line[0], m + 1));
        padded.extend_from_slice(line);
        padded.extend(std::iter::repeat_n(line[n - 1], m + 1));
        let scale = 1.0 / ((2 * m + 1) as f32 + 2.0 * self.fraction);
        // The samples counted fully for output `i` are `padded[i + 1..=i + 2m + 1]`.
        let mut sum: f32 = padded[1..2 * m + 2].iter().sum();
        for (i, out) in line.iter_mut().enumerate() {
            let (before, after) = (padded[i], padded[i + 2 * m + 2]);
            *out = (sum + self.fraction * (before + after)) * scale;
            sum += after - padded[i + 1];
        }
    }

    /// One pass down each of `L` lanes of `lines` side by side.
    fn lanes<const L: usize>(&self, lines: &mut Vec<[f32; L]>, spare: &mut Vec<[f32; L]>) {
        let (n, m) = (lines.len(), self.whole as isize);
        let at = |i: isize| &lines[i.clamp(0, n as isize - 1) as usize];
        let scale = 1.0 / ((2 * m + 1) as f32 + 2.0 * self.fraction);
        let mut sum = [0f32; L];
        for i in -m..=m {
            sum.iter_mut().zip(at(i)).for_each(|(s, v)| *s += v);
        }
        spare.clear();
        #[allow(clippy::needless_range_loop)]
        for i in 0..n as isize {
            let (before, after, leaving) = (at(i - m - 1), at(i + m + 1), at(i - m));
            let mut out = [0f32; L];
            for lane in 0..L {
                out[lane] = (sum[lane] + self.fraction * (before[lane] + after[lane])) * scale;
                sum[lane] += after[lane] - leaving[lane];
            }
            spare.push(out);
        }
        std::mem::swap(lines, spare);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: u32, height: u32, [y, u, v]: [u8; 3], alpha: Option<u8>) -> Picture {
        let (w, h) = (width as usize, height as usize);
        let chroma = width.div_ceil(2) as usize * height.div_ceil(2) as usize;
        Picture {
            width,
            height,
            planes: [vec![y; w * h], vec![u; chroma], vec![v; chroma]],
            alpha: alpha.map(|a| vec![a; w * h]),
        }
    }

    #[test]
    fn the_default_grade_changes_nothing() {
        let mut picture = flat(6, 4, [200, 90, 170], None);
        picture.planes[0][3] = 7;
        let before = picture.clone();
        grade(&mut picture, &Grade::default());
        sharpen(&mut picture, 0.0);
        vignette(&mut picture, 0.0);
        assert_eq!(blur(&mut picture, 0.0), 0);
        assert_eq!(picture, before);
    }

    #[test]
    fn saturation_zero_leaves_luma_and_takes_out_color() {
        let mut picture = flat(4, 4, [120, 60, 200], None);
        grade(
            &mut picture,
            &Grade {
                saturation: 0.0,
                ..Grade::default()
            },
        );
        assert!(picture.planes[0].iter().all(|&v| v == 120));
        assert!(picture.planes[1..].iter().flatten().all(|&v| v == 128));
    }

    #[test]
    fn brightness_and_contrast_follow_rgb() {
        // Mid gray (125.5) plus a tenth of the range (21.9).
        let mut picture = flat(2, 2, [126, 128, 128], None);
        grade(
            &mut picture,
            &Grade {
                brightness: 0.1,
                ..Grade::default()
            },
        );
        assert_eq!(picture.planes[0][0], 148);
        // Contrast 1.5 makes the distance from mid gray half as large
        // again, chroma's included.
        let mut picture = flat(2, 2, [180, 138, 118], None);
        grade(
            &mut picture,
            &Grade {
                contrast: 1.5,
                ..Grade::default()
            },
        );
        assert_eq!(
            [
                picture.planes[0][0],
                picture.planes[1][0],
                picture.planes[2][0]
            ],
            [207, 143, 113]
        );
    }

    #[test]
    fn warmth_grows_toward_white_and_spares_black() {
        let mut picture = flat(4, 2, [16, 128, 128], None);
        picture.planes[0][2..4].fill(235);
        picture.planes[0][6..8].fill(235);
        grade(
            &mut picture,
            &Grade {
                temperature: 1.0,
                ..Grade::default()
            },
        );
        // The black block keeps neutral chroma; the white one goes orange:
        // less blue, more red.
        assert_eq!((picture.planes[1][0], picture.planes[2][0]), (128, 128));
        let (cb, cr) = (picture.planes[1][1], picture.planes[2][1]);
        assert!(cb < 110 && cr > 145, "{cb} {cr}");
    }

    #[test]
    fn hue_turns_chroma() {
        let mut picture = flat(2, 2, [100, 160, 128], None);
        grade(
            &mut picture,
            &Grade {
                hue: 90.0,
                ..Grade::default()
            },
        );
        assert_eq!((picture.planes[1][0], picture.planes[2][0]), (128, 160));
    }

    #[test]
    fn blur_keeps_flat_pictures_and_the_edges_of_opaque_ones() {
        let mut picture = flat(40, 30, [90, 100, 150], None);
        let before = picture.clone();
        assert_eq!(blur(&mut picture, 12.0), 0);
        assert_eq!(picture, before);

        // Left half black, right half white: a ramp around the middle.
        let mut picture = flat(40, 4, [16, 128, 128], None);
        for row in picture.planes[0].chunks_mut(40) {
            row[20..].fill(235);
        }
        blur(&mut picture, 8.0);
        let row = &picture.planes[0][..40];
        assert_eq!((row[0], row[39]), (16, 235));
        assert!(row.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!((row[19] as i32 + row[20] as i32 - 251).abs() <= 2);
        assert!(row[17] > 16 && row[22] < 235);
    }

    #[test]
    fn blur_softens_the_outline_of_transparent_pictures() {
        // An opaque white square in a clear border.
        let mut picture = flat(20, 20, [16, 128, 128], Some(0));
        for row in 5..15 {
            for x in 5..15 {
                picture.planes[0][row * 20 + x] = 235;
                picture.alpha.as_mut().unwrap()[row * 20 + x] = 255;
            }
        }
        let margin = blur(&mut picture, 6.0) as usize;
        assert!(margin > 0 && margin.is_multiple_of(2));
        let w = 20 + 2 * margin;
        assert_eq!(picture.width as usize, w);
        let alpha = picture.alpha.as_ref().unwrap();
        let middle = (margin + 10) * w + margin + 10;
        assert!(alpha[middle] > 180, "{}", alpha[middle]);
        assert!(
            alpha[(margin + 10) * w + margin + 4] > 0,
            "the edge spreads out"
        );
        assert_eq!(alpha[0], 0);
        // The clear black border does not darken what spreads: still white.
        assert!(picture.planes[0][(margin + 10) * w + margin + 4] >= 233);
    }

    #[test]
    fn sharpen_steepens_edges_and_keeps_flat_areas() {
        let mut picture = flat(8, 2, [100, 128, 128], None);
        for row in picture.planes[0].chunks_mut(8) {
            row[4..].fill(140);
        }
        sharpen(&mut picture, 1.0);
        let row = &picture.planes[0][..8];
        assert_eq!((row[0], row[7]), (100, 140));
        assert!(row[3] < 100 && row[4] > 140, "{row:?}");
    }

    /// A LUT of `size` entries per axis made by `f` on R'G'B'.
    fn lut_table(size: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> Vec<[f32; 3]> {
        let step = 1.0 / (size - 1) as f32;
        let mut table = Vec::new();
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    table.push(f([r as f32 * step, g as f32 * step, b as f32 * step]));
                }
            }
        }
        table
    }

    fn lut(table: &[[f32; 3]], size: usize) -> Lut<'_> {
        Lut {
            three_d: true,
            size,
            domain: [[0.0; 3], [1.0; 3]],
            table,
        }
    }

    #[test]
    fn curves_pass_through_their_points_without_overshooting() {
        let points = [
            [0.0, 0.0],
            [0.25, 0.1],
            [0.5, 0.9],
            [0.75, 0.95],
            [1.0, 1.0],
        ];
        for [x, y] in points {
            assert!((curve(&points, x) - y).abs() < 1e-12, "{x}");
        }
        let samples: Vec<f64> = (0..=1000)
            .map(|n| curve(&points, n as f64 / 1000.0))
            .collect();
        assert!(
            samples.windows(2).all(|pair| pair[1] >= pair[0] - 1e-12),
            "monotone"
        );
        // Between two points it stays between their outputs.
        assert!(
            samples[500..=750]
                .iter()
                .all(|v| (0.9 - 1e-12..=0.95 + 1e-12).contains(v))
        );
        // A flat stretch stays flat: no bump past a plateau.
        let plateau = [[0.0, 0.0], [0.3, 0.5], [0.7, 0.5], [1.0, 1.0]];
        assert!((0..=40).all(|n| (curve(&plateau, 0.3 + n as f64 * 0.01) - 0.5).abs() < 1e-12));
        // Two points make a straight line; outside the points it is level.
        assert!((curve(&[[0.0, 0.2], [1.0, 0.8]], 0.5) - 0.5).abs() < 1e-12);
        assert_eq!(curve(&[[0.2, 0.3], [0.8, 0.9]], 0.1), 0.3);
        assert_eq!(curve(&[[0.2, 0.3], [0.8, 0.9]], 0.95), 0.9);
        assert_eq!(curve(&[], 0.37), 0.37);
        assert!(is_identity(&[[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]]));
        assert!(!is_identity(&[[0.1, 0.1], [1.0, 1.0]]));
    }

    #[test]
    fn tetrahedral_interpolation_reproduces_linear_luts() {
        let table = lut_table(5, |[r, g, b]| [1.0 - r, 0.5 * g + 0.25, b * 0.8 + r * 0.2]);
        let lut = lut(&table, 5);
        for rgb in [
            [0.13, 0.77, 0.42],
            [0.9, 0.1, 0.5],
            [0.33, 0.33, 0.95],
            [1.0, 1.0, 1.0],
        ] {
            let [r, g, b] = rgb;
            let want = [1.0 - r, 0.5 * g + 0.25, b * 0.8 + r * 0.2];
            let got = lut.sample(rgb);
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5),
                "{got:?}"
            );
        }
        // Outside the domain the edge holds.
        assert_eq!(lut.sample([-1.0, 2.0, 0.0])[0], 1.0);
        let one_d = Lut {
            three_d: false,
            size: 2,
            domain: [[0.0; 3], [2.0; 3]],
            table: &[[1.0, 0.0, 0.0], [0.0, 1.0, 1.0]],
        };
        assert_eq!(one_d.sample([1.0, 1.0, 2.0]), [0.5, 0.5, 1.0]);
    }

    #[test]
    fn an_identity_tone_leaves_pictures_alone_and_a_lut_mixes_by_intensity() {
        let mut picture = flat(6, 3, [120, 100, 150], None);
        picture.planes[0][4] = 200;
        let before = picture.clone();
        let identity = lut_table(2, |rgb| rgb);
        let neutral = Tone {
            curves: Curves {
                master: &[[0.0, 0.0], [1.0, 1.0]],
                ..Curves::default()
            },
            lut: Some(lut(&identity, 2)),
            intensity: 0.0,
        };
        tone(&mut picture, &neutral);
        assert_eq!(picture, before, "neutral is skipped");
        tone(
            &mut picture,
            &Tone {
                intensity: 1.0,
                ..neutral
            },
        );
        let near = |a: &Picture, b: &Picture| {
            a.planes
                .iter()
                .flatten()
                .zip(b.planes.iter().flatten())
                .all(|(x, y)| (*x as i32 - *y as i32).abs() <= 1)
        };
        assert!(near(&picture, &before), "{picture:?}");

        // An inverting LUT takes white to black; at half intensity, gray.
        let inverted = lut_table(2, |rgb| rgb.map(|c| 1.0 - c));
        let mut white = flat(2, 2, [235, 128, 128], None);
        let full = Tone {
            lut: Some(lut(&inverted, 2)),
            intensity: 1.0,
            ..Tone::default()
        };
        tone(&mut white, &full);
        assert_eq!(white.planes[0][0], 16);
        let mut white = flat(2, 2, [235, 128, 128], None);
        tone(
            &mut white,
            &Tone {
                intensity: 0.5,
                ..full
            },
        );
        assert!(
            (white.planes[0][0] as i32 - 126).abs() <= 1,
            "{:?}",
            white.planes
        );
        assert!(white.planes[1..].iter().flatten().all(|&v| v == 128));
    }

    #[test]
    fn curves_map_levels_per_component() {
        // Gray at 50 % through a master curve that lifts it to 75 %.
        let mut gray = flat(2, 2, [126, 128, 128], None);
        tone(
            &mut gray,
            &Tone {
                curves: Curves {
                    master: &[[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
                    ..Curves::default()
                },
                ..Tone::default()
            },
        );
        assert!(
            (gray.planes[0][0] as i32 - 180).abs() <= 1,
            "{:?}",
            gray.planes
        );
        // A blue curve that takes blue out turns white yellow.
        let mut white = flat(2, 2, [235, 128, 128], None);
        tone(
            &mut white,
            &Tone {
                curves: Curves {
                    b: &[[0.0, 0.0], [1.0, 0.0]],
                    ..Curves::default()
                },
                ..Tone::default()
            },
        );
        let (cb, cr) = (white.planes[1][0], white.planes[2][0]);
        assert!(cb == 16 && cr > 128, "{cb} {cr}");
    }

    /// Y'CbCr of an R'G'B' color, as the compositor converts it.
    fn yuv(rgb: [u8; 3]) -> [u8; 3] {
        crate::cpu::rgb_to_yuv709(rgb)
    }

    #[test]
    fn a_chroma_key_removes_the_screen_and_keeps_the_rest() {
        let green = yuv([0x00, 0xb1, 0x40]);
        let skin = yuv([220, 170, 140]);
        // Green on the left half, skin on the right, 16 pixels each.
        let mut picture = flat(32, 4, green, None);
        for row in picture.planes[0].chunks_mut(32) {
            row[16..].fill(skin[0]);
        }
        for plane in 1..3 {
            for row in picture.planes[plane].chunks_mut(16) {
                row[8..].fill(skin[plane]);
            }
        }
        let key = ChromaKey {
            color: [0x00, 0xb1, 0x40],
            tolerance: 0.15,
            softness: 0.1,
            spill: 0.0,
        };
        chroma_key(&mut picture, &key);
        let alpha = picture.alpha.as_ref().unwrap();
        assert_eq!(
            (alpha[0], alpha[14], alpha[17], alpha[31]),
            (0, 0, 255, 255)
        );
        // Across the edge the opacity only rises.
        assert!(alpha[..32].windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(
            &picture.planes[1][8..16],
            &[skin[1]; 8],
            "spill 0 keeps colors"
        );

        // A picture's own transparency stays: the key only takes away.
        let mut half = flat(4, 2, skin, Some(128));
        chroma_key(&mut half, &key);
        assert!(half.alpha.unwrap().iter().all(|&a| a == 128));

        // Softness 0 is a hard edge.
        let mut hard = flat(4, 2, green, None);
        chroma_key(
            &mut hard,
            &ChromaKey {
                softness: 0.0,
                ..key
            },
        );
        assert!(hard.alpha.unwrap().iter().all(|&a| a == 0));
    }

    #[test]
    fn spill_takes_the_screens_cast_out_of_what_is_kept() {
        // Gray with a green cast, too far from the key to be removed.
        let tinted = [140, 118, 112];
        let key = ChromaKey {
            color: [0x00, 0xb1, 0x40],
            tolerance: 0.1,
            softness: 0.05,
            spill: 1.0,
        };
        let mut picture = flat(4, 4, tinted, None);
        chroma_key(&mut picture, &key);
        assert!(picture.alpha.as_ref().unwrap().iter().all(|&a| a == 255));
        let (cb, cr) = (picture.planes[1][0] as i32, picture.planes[2][0] as i32);
        let before = (118 - 128i32).pow(2) + (112 - 128i32).pow(2);
        let after = (cb - 128).pow(2) + (cr - 128).pow(2);
        assert!(after < before / 4, "{cb} {cr}");
        assert!(picture.planes[0].iter().all(|&y| y == 140), "luma stays");
        // Chroma leaning away from the key is not touched: magenta stays.
        let magenta = yuv([200, 60, 200]);
        let mut picture = flat(4, 4, magenta, None);
        chroma_key(&mut picture, &key);
        assert_eq!(
            (picture.planes[1][0], picture.planes[2][0]),
            (magenta[1], magenta[2])
        );
    }

    #[test]
    fn vignette_darkens_corners_not_the_middle() {
        let mut picture = flat(100, 60, [235, 170, 90], None);
        vignette(&mut picture, 1.0);
        assert_eq!(picture.planes[0][30 * 100 + 50], 235);
        let corner = picture.planes[0][0];
        assert!(corner < 30, "{corner}");
        // Toward black is toward neutral chroma too.
        assert!(picture.planes[1][0] < 135 && picture.planes[2][0] > 120);
    }

    #[test]
    fn flip_from_mirrors_horizontally_vertically_and_both_with_alpha() {
        // 4x4 layer with distinct quadrants in luma, chroma and alpha.
        let y: Vec<u8> = vec![
            10, 20, 30, 40, // row 0
            50, 60, 70, 80, // row 1
            90, 100, 110, 120, // row 2
            130, 140, 150, 160, // row 3
        ];
        let u: Vec<u8> = vec![11, 22, 33, 44];
        let v: Vec<u8> = vec![55, 66, 77, 88];
        let alpha: Vec<u8> = vec![
            1, 2, 3, 4, // row 0
            5, 6, 7, 8, // row 1
            9, 10, 11, 12, // row 2
            13, 14, 15, 16, // row 3
        ];
        let layer = Yuv420 {
            width: 4,
            height: 4,
            planes: [&y, &u, &v],
            strides: [4, 2, 2],
            alpha: Some((&alpha, 4)),
        };

        let mut out = Picture::default();
        out.flip_from(&layer, true, false);
        assert_eq!(&out.planes[0][0..4], &[40, 30, 20, 10]);
        assert_eq!(&out.planes[0][12..16], &[160, 150, 140, 130]);
        assert_eq!(&out.planes[1][..], &[22, 11, 44, 33]);
        assert_eq!(&out.planes[2][..], &[66, 55, 88, 77]);
        assert_eq!(&out.alpha.as_ref().unwrap()[0..4], &[4, 3, 2, 1]);

        out.flip_from(&layer, false, true);
        assert_eq!(&out.planes[0][0..4], &[130, 140, 150, 160]);
        assert_eq!(&out.planes[0][12..16], &[10, 20, 30, 40]);
        assert_eq!(&out.planes[1][..], &[33, 44, 11, 22]);
        assert_eq!(&out.planes[2][..], &[77, 88, 55, 66]);
        assert_eq!(&out.alpha.as_ref().unwrap()[0..4], &[13, 14, 15, 16]);

        out.flip_from(&layer, true, true);
        assert_eq!(&out.planes[0][0..4], &[160, 150, 140, 130]);
        assert_eq!(&out.planes[0][12..16], &[40, 30, 20, 10]);
        assert_eq!(&out.planes[1][..], &[44, 33, 22, 11]);
        assert_eq!(&out.planes[2][..], &[88, 77, 66, 55]);
        assert_eq!(&out.alpha.as_ref().unwrap()[0..4], &[16, 15, 14, 13]);
    }

    #[test]
    fn posterize_quantizes_softens_and_respects_neutral() {
        // Horizontal luma ramp across 32x2 neutral gray image.
        let mut ramp = Picture {
            width: 32,
            height: 2,
            planes: [
                (0..64)
                    .map(|i| 16 + ((i % 32) as u32 * 219 / 31) as u8)
                    .collect(),
                vec![128; 16],
                vec![128; 16],
            ],
            alpha: None,
        };
        let original = ramp.clone();
        posterize(&mut ramp, &Posterize::default());
        assert_eq!(ramp, original, "default amount 0 is neutral");

        // Hard 4-level posterize produces only 4 distinct luma steps.
        let mut hard = original.clone();
        posterize(
            &mut hard,
            &Posterize {
                levels: 4.0,
                softness: 0.0,
                amount: 1.0,
            },
        );
        let mut distinct: Vec<u8> = hard.planes[0][..32].to_vec();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            4,
            "4 levels => 4 distinct bands: {distinct:?}"
        );
        assert_eq!(hard.planes[0][0], 16);
        assert_eq!(hard.planes[0][31], 235);

        // Soft posterize stays monotonic and produces intermediate tones between bands.
        let mut soft = original.clone();
        posterize(
            &mut soft,
            &Posterize {
                levels: 4.0,
                softness: 0.5,
                amount: 1.0,
            },
        );
        let row = &soft.planes[0][..32];
        assert!(
            row.windows(2).all(|w| w[0] <= w[1]),
            "soft posterize stays monotonic"
        );
        let mut soft_distinct = row.to_vec();
        soft_distinct.sort_unstable();
        soft_distinct.dedup();
        assert!(
            soft_distinct.len() > 4,
            "softness blends across band boundaries"
        );
    }
}
