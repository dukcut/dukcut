//! Color correction and effects on one picture, before it is composited.
//!
//! Like the compositor, everything works on planar BT.709 limited-range
//! Y'CbCr. The color settings are defined on R'G'B' but each one only
//! scales, offsets or turns luma and chroma, so none needs a round trip.

use rayon::prelude::*;

use crate::Yuv420;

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

/// Everything [`apply`] does to a picture. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub grade: Grade,
    /// Strength of [`sharpen`].
    pub sharpen: f32,
    /// Strength of [`vignette`].
    pub vignette: f32,
    /// Radius of [`blur`], in pixels of the picture.
    pub blur: f32,
}

impl Look {
    pub fn is_neutral(&self) -> bool {
        *self == Look::default()
    }
}

/// Makes `picture` a copy of `layer` changed by `look`: the color
/// correction, then sharpening, the vignette and the blur. Returns how many
/// pixels the picture grew by on each side, which only a blur of a picture
/// with transparency does.
pub fn apply(layer: &Yuv420<'_>, look: &Look, picture: &mut Picture) -> u32 {
    picture.copy_from(layer);
    grade(picture, &look.grade);
    sharpen(picture, look.sharpen);
    vignette(picture, look.vignette);
    blur(picture, look.blur)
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
    let amount = amount.clamp(0.0, 1.0);
    let (w, h) = (picture.width as usize, picture.height as usize);
    if amount == 0.0 || w == 0 || h == 0 {
        return;
    }
    let (cw, ch) = picture.chroma_size();
    // Squared distance from the middle along one side, at pixel centers
    // `step` apart: 1 at the edges.
    let squares = |count: usize, step: f32, size: usize| -> Vec<f32> {
        (0..count)
            .map(|n| ((n as f32 + 0.5) * step * 2.0 / size as f32 - 1.0).powi(2))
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
}
