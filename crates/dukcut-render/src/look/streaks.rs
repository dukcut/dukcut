//! Blurs along lines and arcs: directional (motion streaks), zoom (along
//! lines through a center) and spin (along circles about one).

use rayon::prelude::*;

use super::planes::{Plane, by_rows, sample, spread};
use super::{BoxBlur, PARALLEL_WORK, Picture};

/// A blur along one direction. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Streak {
    /// How long the streak of a point is, in pixels of the picture.
    pub length: f32,
    /// Its direction, in degrees clockwise from pointing right.
    pub angle: f32,
}

impl Streak {
    pub fn is_neutral(&self) -> bool {
        self.length <= 1.0
    }
}

/// A blur along lines through a center. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zoom {
    /// From 0 to 1: each point is spread toward the center over this
    /// fraction of its distance from it.
    pub amount: f32,
    /// Where the center is, from the picture's center: `[1, 1]` is its
    /// bottom-right corner.
    pub center: [f32; 2],
}

impl Zoom {
    pub fn is_neutral(&self) -> bool {
        self.amount <= 0.0
    }
}

/// A blur along circles about a center. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spin {
    /// Degrees of arc each point is spread over, half each way.
    pub angle: f32,
    /// Where the center is, from the picture's center: `[1, 1]` is its
    /// bottom-right corner.
    pub center: [f32; 2],
}

impl Spin {
    pub fn is_neutral(&self) -> bool {
        self.angle == 0.0
    }
}

/// How far apart, in pixels, the samples of a zoom or spin blur are at
/// most, where its streaks are longest, unless that takes more than
/// [`MOST_TAPS`].
const TAP_SPACING: f32 = 1.5;

/// The most samples a zoom or spin blur takes along each streak: `log2`
/// of it passes over the picture. Past `TAP_SPACING × MOST_TAPS` pixels,
/// the longest streaks of fine bright detail show as separate copies.
const MOST_TAPS: usize = 128;

/// Blurs the picture along `streak.angle`, a box `streak.length` pixels
/// long centred on each point, like motion during a shutter. A picture
/// without transparency keeps its edges; one with transparency grows by
/// enough clear pixels for its outline to streak out, which is returned,
/// and its colors are weighted by opacity.
pub fn directional_blur(picture: &mut Picture, streak: &Streak) -> u32 {
    if streak.is_neutral() || !streak.length.is_finite() {
        return 0;
    }
    let margin = match picture.alpha {
        Some(_) => even((streak.length / 2.0).ceil() as usize + 2),
        None => 0,
    };
    spread(picture, margin, |plane| {
        directional_blur_plane(
            plane.values,
            plane.width,
            plane.height,
            streak.length / plane.step,
            streak.angle,
        );
    })
}

/// Blurs a `width`×`height` plane along a line `angle` degrees clockwise
/// from the x axis: each sample becomes the mean of the plane over a
/// segment `length` samples long centred on it, its two ends counted in
/// part when `length` is not whole. Past the edges the edge samples repeat.
/// The plane is sheared so that the lines run along its rows (or columns,
/// for lines steeper than 45°), blurred with a running sum, and sheared
/// back, each time interpolating linearly; the cost does not depend on
/// `length`.
pub fn directional_blur_plane(
    values: &mut Vec<f32>,
    width: usize,
    height: usize,
    length: f32,
    angle: f32,
) {
    if width == 0 || height == 0 || length <= 1.0 {
        return;
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    if cos.abs() >= sin.abs() {
        along_rows(values, width, height, length * cos.abs(), sin / cos);
        return;
    }
    let mut turned = transposed(values, width, height);
    along_rows(&mut turned, height, width, length * sin.abs(), cos / sin);
    *values = transposed(&turned, height, width);
}

/// `values`, a `width`×`height` plane, with rows and columns swapped.
fn transposed(values: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0f32; width * height];
    by_rows(&mut out, height, width, |x, line| {
        for (y, out) in line.iter_mut().enumerate() {
            *out = values[y * width + x];
        }
    });
    out
}

/// Blurs along lines that climb `slope` samples down per sample across,
/// from -1 to 1, over `span` samples across.
fn along_rows(values: &mut [f32], width: usize, height: usize, span: f32, slope: f32) {
    // A box `2 × half + 1` samples wide.
    let half = (span - 1.0) / 2.0;
    if half < 1.0 / 64.0 {
        return;
    }
    let boxed = BoxBlur {
        whole: half.floor() as usize,
        fraction: half.fract(),
    };
    let rows = |plane: &mut [f32], width: usize| match plane.len() < PARALLEL_WORK {
        true => {
            let mut spare = Vec::new();
            plane
                .chunks_mut(width)
                .for_each(|line| boxed.line(line, &mut spare));
        }
        false => plane
            .par_chunks_mut(width)
            .for_each_init(Vec::new, |spare, line| boxed.line(line, spare)),
    };
    if slope.abs() < 1e-6 {
        rows(values, width);
        return;
    }
    // Row `j` of the sheared plane holds, in column `x`, the plane at
    // row `j + shift[x]`: a line of the blur runs along each of its rows.
    let top = slope.max(0.0) * (width - 1) as f32;
    let tall = height + (slope.abs() * (width - 1) as f32).ceil() as usize + 1;
    let shift: Vec<f32> = (0..width).map(|x| x as f32 * slope - top).collect();
    let column = |plane: &[f32], rows: usize, x: usize, at: f32| {
        let top = at.floor();
        let (fraction, top) = (at - top, top as isize);
        let row = |r: isize| plane[r.clamp(0, rows as isize - 1) as usize * width + x];
        let (a, b) = (row(top), row(top + 1));
        a + (b - a) * fraction
    };
    let mut sheared = vec![0f32; width * tall];
    by_rows(&mut sheared, width, tall, |j, line| {
        for (x, out) in line.iter_mut().enumerate() {
            *out = column(values, height, x, j as f32 + shift[x]);
        }
    });
    rows(&mut sheared, width);
    let sheared = &sheared;
    by_rows(values, width, height, |y, line| {
        for (x, out) in line.iter_mut().enumerate() {
            *out = column(sheared, tall, x, y as f32 - shift[x]);
        }
    });
}

/// Blurs the picture along lines through `zoom.center`: each point becomes
/// the mean of the picture along the segment from it toward the center,
/// `zoom.amount` of the way there, so detail streaks outward and the
/// center stays sharp. Points are read at most [`MOST_TAPS`] places along
/// each segment, spaced evenly in scale, by passes that each average the
/// picture with itself scaled about the center. A picture without
/// transparency keeps its edges; one with transparency grows by enough
/// clear pixels for its outline to streak out (at most its own size), which
/// is returned, and its colors are weighted by opacity.
pub fn zoom_blur(picture: &mut Picture, zoom: &Zoom) -> u32 {
    zoom_blur_within(picture, zoom, 0)
}

/// [`zoom_blur`] with its center placed on the picture inside a border
/// `inset` pixels wide, which the picture has grown by.
pub(super) fn zoom_blur_within(picture: &mut Picture, zoom: &Zoom, inset: usize) -> u32 {
    let amount = zoom.amount.clamp(0.0, 1.0);
    if amount.is_nan() || amount <= 0.0 || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let center = center_of(picture, zoom.center, inset);
    let reach = reach(picture, center);
    // The scale the farthest samples are read at.
    let lowest = (1.0 - amount).max(1.0 / 64.0);
    let taps = taps(reach * (1.0 - lowest));
    let ratio = lowest.powf(1.0 / (taps - 1) as f32);
    let margin = match picture.alpha {
        Some(_) => {
            let size = picture.width.max(picture.height) as f32;
            even((reach * (1.0 / lowest - 1.0)).min(size).ceil() as usize + 2)
        }
        None => 0,
    };
    let center = center.map(|v| v + margin as f32);
    // Pass `n` reads the picture scaled by `ratio` to the power `2ⁿ`.
    let scales: Vec<f32> = std::iter::successors(Some(ratio), |s| Some(s * s))
        .take(taps.trailing_zeros() as usize)
        .collect();
    spread(picture, margin, |plane| {
        let [cx, cy] = plane.index(center);
        passes(plane, &scales, |from, (w, h), y, line, n| {
            let scale = scales[n];
            // The whole row reads one row of the picture, scaled.
            let sy = (cy + (y as f32 - cy) * scale).clamp(0.0, (h - 1) as f32);
            let top = sy as usize;
            let fy = sy - top as f32;
            let (upper, lower) = (
                &from[top * w..][..w],
                &from[(top + 1).min(h - 1) * w..][..w],
            );
            let here = &from[y * w..][..w];
            let last = (w - 1) as f32;
            for (x, out) in line.iter_mut().enumerate() {
                let sx = (cx + (x as f32 - cx) * scale).clamp(0.0, last);
                let left = sx as usize;
                let (right, fx) = ((left + 1).min(w - 1), sx - left as f32);
                let a = upper[left] + (upper[right] - upper[left]) * fx;
                let b = lower[left] + (lower[right] - lower[left]) * fx;
                *out = (here[x] + a + (b - a) * fy) * 0.5;
            }
        });
    })
}

/// Blurs the picture along circles about `spin.center`: each point becomes
/// the mean of the picture along an arc of `spin.angle` degrees centred on
/// it, so the center stays sharp and the edges whirl. Points are read at
/// most [`MOST_TAPS`] places along each arc, by passes that each average
/// the picture with itself turned about the center. A picture without
/// transparency keeps its edges; one with transparency grows by enough
/// clear pixels for its corners to sweep out, which is returned, and its
/// colors are weighted by opacity.
pub fn spin_blur(picture: &mut Picture, spin: &Spin) -> u32 {
    spin_blur_within(picture, spin, 0)
}

/// [`spin_blur`] with its center placed on the picture inside a border
/// `inset` pixels wide, which the picture has grown by.
pub(super) fn spin_blur_within(picture: &mut Picture, spin: &Spin, inset: usize) -> u32 {
    let arc = spin.angle.abs().min(360.0).to_radians();
    if arc.is_nan() || arc <= 0.0 || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let center = center_of(picture, spin.center, inset);
    let reach = reach(picture, center);
    let taps = taps(reach * arc);
    let step = arc / (taps - 1) as f32;
    let margin = match picture.alpha {
        // A point turned by half the arc moves along a chord.
        Some(_) => even((2.0 * reach * (arc / 4.0).sin()).ceil() as usize + 2),
        None => 0,
    };
    let center = center.map(|v| v + margin as f32);
    // The first pass reads the first two angles of the arc, each other the
    // picture where it is and turned twice as far as the one before: in
    // all, every angle from one end of the arc to the other.
    let turns: Vec<f32> = std::iter::successors(Some(step), |t| Some(t * 2.0))
        .take(taps.trailing_zeros() as usize)
        .collect();
    let start = -arc / 2.0;
    // Each pass's turns, as sines and cosines.
    // Each pass's two turns, as sines and cosines: `None` reads the
    // picture where it is.
    let turns: Vec<[Option<(f32, f32)>; 2]> = turns
        .iter()
        .enumerate()
        .map(|(n, &turn)| match n {
            0 => [Some(start.sin_cos()), Some((start + step).sin_cos())],
            _ => [None, Some(turn.sin_cos())],
        })
        .collect();
    spread(picture, margin, |plane| {
        let [cx, cy] = plane.index(center);
        passes(plane, &turns, |from, (w, h), y, line, n| {
            let dy = y as f32 - cy;
            let read = |turn: Option<(f32, f32)>, line: &mut [f32], first: bool| {
                for (x, out) in line.iter_mut().enumerate() {
                    let dx = x as f32 - cx;
                    let value = match turn {
                        None => from[y * w + x],
                        Some((sin, cos)) => sample(
                            from,
                            w,
                            h,
                            cx + dx * cos - dy * sin,
                            cy + dx * sin + dy * cos,
                        ),
                    };
                    *out = if first { value } else { (*out + value) * 0.5 };
                }
            };
            let [one, other] = turns[n];
            read(one, line, true);
            read(other, line, false);
        });
    })
}

/// Runs one pass over a plane for each of `settings`: in pass `n`,
/// `pass(previous, size, y, row, n)` fills row `y` from the plane as the
/// pass before left it.
fn passes<T: Sync>(
    plane: Plane<'_>,
    settings: &[T],
    pass: impl Fn(&[f32], (usize, usize), usize, &mut [f32], usize) + Sync,
) {
    let (w, h) = (plane.width, plane.height);
    let mut other = vec![0f32; w * h];
    for n in 0..settings.len() {
        let from = &*plane.values;
        by_rows(&mut other, w, h, |y, line| pass(from, (w, h), y, line, n));
        std::mem::swap(plane.values, &mut other);
    }
}

/// How many samples to read along streaks at most `longest` pixels long: a
/// power of two, from 2 to [`MOST_TAPS`].
fn taps(longest: f32) -> usize {
    let wanted = (longest / TAP_SPACING).ceil().min(MOST_TAPS as f32) as usize + 1;
    wanted.next_power_of_two().clamp(2, MOST_TAPS)
}

/// The point `center` (from the middle, `[1, 1]` at the bottom-right
/// corner) of the picture inside a border `inset` pixels wide, in pixels
/// from the top left of the whole picture.
fn center_of(picture: &Picture, center: [f32; 2], inset: usize) -> [f32; 2] {
    let inside = [picture.width, picture.height].map(|size| size as f32 - 2.0 * inset as f32);
    [0, 1].map(|n| inset as f32 + (center[n].clamp(-1.0, 1.0) + 1.0) / 2.0 * inside[n])
}

/// How far the picture's farthest corner is from `center`, in pixels.
fn reach(picture: &Picture, [x, y]: [f32; 2]) -> f32 {
    let (w, h) = (picture.width as f32, picture.height as f32);
    x.max(w - x).hypot(y.max(h - y))
}

/// `n` rounded up to an even number.
fn even(n: usize) -> usize {
    n.div_ceil(2) * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `width`×`height` picture of luma `background` with neutral
    /// chroma, opaque.
    fn plain(width: u32, height: u32, background: u8) -> Picture {
        let (w, h) = (width as usize, height as usize);
        let chroma = width.div_ceil(2) as usize * height.div_ceil(2) as usize;
        Picture {
            width,
            height,
            planes: [
                vec![background; w * h],
                vec![128; chroma],
                vec![128; chroma],
            ],
            alpha: None,
        }
    }

    #[test]
    fn a_directional_blur_turns_a_point_into_a_line_and_keeps_its_light() {
        let (w, h) = (41usize, 41usize);
        let mut values = vec![0f32; w * h];
        values[20 * w + 20] = 900.0;
        directional_blur_plane(&mut values, w, h, 9.0, 0.0);
        // Nine samples in the middle row, a ninth each.
        for x in 0..w {
            let want = if (16..=24).contains(&x) { 100.0 } else { 0.0 };
            assert!((values[20 * w + x] - want).abs() < 1e-3, "{x}");
        }
        assert!(values[19 * w..20 * w].iter().all(|&v| v.abs() < 1e-3));

        // Down and to the right at 45°: along the diagonal through the point.
        let mut values = vec![0f32; w * h];
        values[20 * w + 20] = 1000.0;
        directional_blur_plane(&mut values, w, h, 12.0, 45.0);
        let total: f32 = values.iter().sum();
        assert!((total - 1000.0).abs() < 0.5, "the light is kept: {total}");
        let at = |x: usize, y: usize| values[y * w + x];
        assert!(at(23, 23) > 50.0 && at(17, 17) > 50.0);
        assert!(at(23, 17) < 1.0 && at(17, 23) < 1.0, "not across it");
        assert!(at(26, 26) < 1.0 && at(14, 14) < 1.0, "only so long");
        // Steeper than 45°: straight down at 90°.
        let mut values = vec![0f32; w * h];
        values[20 * w + 20] = 500.0;
        directional_blur_plane(&mut values, w, h, 5.0, 90.0);
        for y in 0..h {
            let want = if (18..=22).contains(&y) { 100.0 } else { 0.0 };
            assert!((values[y * w + 20] - want).abs() < 1e-3, "{y}");
        }
    }

    #[test]
    fn streak_blurs_keep_flat_pictures_flat() {
        for (n, mut picture) in [plain(30, 20, 90), plain(31, 17, 200)]
            .into_iter()
            .enumerate()
        {
            picture.planes[1].fill(100);
            picture.planes[2].fill(170);
            let before = picture.clone();
            let streak = Streak {
                length: 12.0,
                angle: 30.0 + 40.0 * n as f32,
            };
            assert_eq!(directional_blur(&mut picture, &streak), 0);
            assert_eq!(picture, before, "directional");
            let zoom = Zoom {
                amount: 0.5,
                center: [0.3, -0.2],
            };
            assert_eq!(zoom_blur(&mut picture, &zoom), 0);
            assert_eq!(picture, before, "zoom");
            let spin = Spin {
                angle: 40.0,
                center: [-0.5, 0.5],
            };
            assert_eq!(spin_blur(&mut picture, &spin), 0);
            assert_eq!(picture, before, "spin");
        }
    }

    /// A 61×61 picture with white rings 3 pixels wide about its middle,
    /// every 6 pixels, and a white middle pixel.
    fn target() -> Picture {
        let mut picture = plain(61, 61, 16);
        for y in 0..61 {
            for x in 0..61 {
                let r = ((x as f32 - 30.0).powi(2) + (y as f32 - 30.0).powi(2)).sqrt();
                if r < 0.5 || (r.round() as i32 % 6 < 3 && r > 3.0) {
                    picture.planes[0][y * 61 + x] = 235;
                }
            }
        }
        picture
    }

    #[test]
    fn zoom_and_spin_blurs_leave_the_center_alone() {
        // A zoom blur spreads along lines through the middle; rings cross
        // them and soften. A spin blur spreads along circles: rings stay.
        let mut zoomed = target();
        zoom_blur(
            &mut zoomed,
            &Zoom {
                amount: 0.4,
                center: [0.0, 0.0],
            },
        );
        assert_eq!(zoomed.planes[0][30 * 61 + 30], 235, "the middle stays");
        // On the ring 25 pixels out, along a line through the middle.
        let ring = zoomed.planes[0][30 * 61 + 55];
        assert!(ring < 180, "rings far out soften: {ring}");
        // A line of the picture through the middle reads as more of the
        // same: a picture that only changes with angle keeps its value.
        let mut spun = target();
        spin_blur(
            &mut spun,
            &Spin {
                angle: 60.0,
                center: [0.0, 0.0],
            },
        );
        assert_eq!(spun.planes[0][30 * 61 + 30], 235, "the middle stays");
        let ring = spun.planes[0][30 * 61 + 55];
        assert!(ring > 200, "rings stay: {ring}");

        // Spokes are the other way round.
        let mut spokes = plain(61, 61, 16);
        for y in 0..61 {
            for x in 0..61 {
                let angle = (y as f32 - 30.0).atan2(x as f32 - 30.0).to_degrees();
                if angle.rem_euclid(45.0) < 20.0 {
                    spokes.planes[0][y * 61 + x] = 235;
                }
            }
        }
        let before = spokes.clone();
        zoom_blur(
            &mut spokes,
            &Zoom {
                amount: 0.5,
                center: [0.0, 0.0],
            },
        );
        // Inside a spoke, away from its edges, nothing changes along it.
        let (x, y) = (52usize, 33);
        assert_eq!(before.planes[0][y * 61 + x], 235);
        assert!(spokes.planes[0][y * 61 + x] >= 225);
        spin_blur(
            &mut spokes,
            &Spin {
                angle: 90.0,
                center: [0.0, 0.0],
            },
        );
        let value = spokes.planes[0][y * 61 + x];
        assert!((60..140).contains(&value), "spokes smear round: {value}");
    }

    #[test]
    fn transparent_pictures_streak_past_their_outline() {
        // A white square, opaque, in a clear border.
        let mut picture = plain(20, 20, 235);
        let mut alpha = vec![0u8; 400];
        for y in 6..14 {
            alpha[y * 20 + 6..y * 20 + 14].fill(255);
        }
        picture.alpha = Some(alpha);
        let mut streaked = picture.clone();
        let grown = directional_blur(
            &mut streaked,
            &Streak {
                length: 10.0,
                angle: 0.0,
            },
        ) as usize;
        assert!(grown >= 5 && grown.is_multiple_of(2), "{grown}");
        let w = 20 + 2 * grown;
        let alpha = streaked.alpha.as_ref().unwrap();
        let row = (grown + 10) * w;
        // Out to the left and right, not up or down.
        assert!(alpha[row + grown + 3] > 40, "{}", alpha[row + grown + 3]);
        assert!(alpha[(grown + 3) * w + grown + 10] == 0);
        // What spreads keeps its color: clear pixels do not darken it.
        assert!(streaked.planes[0][row + grown + 3] >= 233);

        let mut zoomed = picture.clone();
        let grown = zoom_blur(
            &mut zoomed,
            &Zoom {
                amount: 0.5,
                center: [0.0, 0.0],
            },
        ) as usize;
        assert!(grown > 0 && grown.is_multiple_of(2));
        let w = 20 + 2 * grown;
        let alpha = zoomed.alpha.as_ref().unwrap();
        // Just outside the square's right edge, the square's light reaches.
        assert!(alpha[(grown + 10) * w + grown + 16] > 0);
        assert_eq!(alpha[(grown + 10) * w + grown + 10], 255, "the middle");
    }

    #[test]
    fn a_spun_box_keeps_the_middles_of_its_edges() {
        // A white box 160×90 in a clear 320×180 picture, as a shape is.
        let (w, h) = (320usize, 180usize);
        let mut picture = Picture {
            width: w as u32,
            height: h as u32,
            planes: [vec![235; w * h], vec![128; w * h / 4], vec![128; w * h / 4]],
            alpha: Some(vec![0; w * h]),
        };
        for y in 45..135 {
            picture.alpha.as_mut().unwrap()[y * w + 80..y * w + 240].fill(255);
        }
        let grown = spin_blur(
            &mut picture,
            &Spin {
                angle: 40.0,
                center: [0.0, 0.0],
            },
        ) as usize;
        let width = w + 2 * grown;
        let alpha = picture.alpha.as_ref().unwrap();
        let at = |x: usize, y: usize| alpha[(y + grown) * width + x + grown];
        assert_eq!(at(160, 90), 255);
        assert!(at(160, 50) > 250, "top middle: {}", at(160, 50));
        assert!(at(100, 90) > 250, "left middle: {}", at(100, 90));
    }
}
