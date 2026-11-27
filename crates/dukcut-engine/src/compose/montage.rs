//! The pixel work of the montage transitions, `zoom`, `whip` and `spin`:
//! the two pictures moved as one camera move, with the motion blur of that
//! move.
//!
//! The move eases in and out as one: where the pictures are at `τ` of the
//! way through is `u = (2τ)³` for the outgoing one, from 0 at rest to 1 at
//! the cut, and `u = -(2 - 2τ)³` for the incoming one, from -1 at the cut to
//! 0 at rest, so the speed is the same either side of the cut. `u` scales
//! the move: pixels across for a whip, the logarithm of the scale for a
//! zoom, the angle for a spin.
//!
//! The shutter is open for `shutter` of a frame, centred on the frame's
//! time. That time is cut in [`SHARES`] equal shares, and once more at the
//! cut: a share before it shows the outgoing picture, after it the
//! incoming one, so a frame whose exposure spans the cut mixes the two as
//! a camera would. Within a share the picture is taken to move evenly
//! from where it is at its start to where it is at its end, and what each
//! pixel sees is the mean of the picture along that path: a box along each
//! line of a whip, an arc about the center for a spin, and a stretch of a
//! line through the center for a zoom, from running sums of the picture
//! read every pixel along those lines and arcs. Where a spin or zoom moves
//! a point only a few pixels, the picture is read directly instead, at
//! moments a pixel or less apart; where it moves it farther, the means are
//! made at points an eighth of the streak apart and read between them.
//! The streaks are smooth however long they are: no copies of the picture
//! show in them.
//!
//! Outside the picture its mirror images go on in every direction, so the
//! moved picture always fills the frame.

use std::f64::consts::TAU;

use dukcut_core::project::{Direction, Transition, Zoom};
use dukcut_render::cpu::Yuv420Mut;
use rayon::prelude::*;

/// The power of the ease in and out.
const EASE: i32 = 3;
/// Equal shares the exposure is cut in.
const SHARES: usize = 6;
/// How far a whip takes each picture, in frame widths (or heights).
const WHIP_TRAVEL: f32 = 1.5;
/// How much a zoom scales each picture by at the cut.
const ZOOM: f32 = 3.0;

/// The move a montage transition makes, at `u = 1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Move {
    /// Pixels across and down, at the size of the frame.
    Whip([f32; 2]),
    /// The natural logarithm of the scale.
    Zoom(f32),
    /// Radians clockwise.
    Spin(f32),
}

impl Move {
    /// The move of `style` on a frame of `size`; `None` for the kinds that
    /// do not move the picture as a camera would.
    pub(super) fn of(style: &Transition, size: (u32, u32)) -> Option<Self> {
        let (width, height) = (size.0 as f32, size.1 as f32);
        Some(match style {
            Transition::Whip { direction, .. } => Move::Whip(match direction {
                Direction::Left => [-WHIP_TRAVEL * width, 0.0],
                Direction::Right => [WHIP_TRAVEL * width, 0.0],
                Direction::Up => [0.0, -WHIP_TRAVEL * height],
                Direction::Down => [0.0, WHIP_TRAVEL * height],
            }),
            Transition::Zoom { zoom, .. } => Move::Zoom(match zoom {
                Zoom::In => ZOOM.ln(),
                Zoom::Out => -ZOOM.ln(),
            }),
            // Half the turn by the cut.
            Transition::Spin { angle, .. } => Move::Spin((angle / 2.0).to_radians() as f32),
            _ => return None,
        })
    }
}

/// One share of a frame's exposure: which picture it shows, where along
/// the move (`u`) it starts and ends, and its part of the exposure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Share {
    pub(super) incoming: bool,
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) weight: f32,
}

/// Where the outgoing or `incoming` picture is along the move at `at` of
/// the way through the transition; each holds still outside its half.
fn eased(at: f64, incoming: bool) -> f64 {
    match incoming {
        false => (2.0 * at.clamp(0.0, 0.5)).powi(EASE),
        true => -(2.0 - 2.0 * at.clamp(0.5, 1.0)).powi(EASE),
    }
}

/// The shares of the exposure of the frame `progress` of the way through
/// a transition `frames` long, the shutter open `shutter` of a frame.
pub(super) fn shares(progress: f64, frames: i64, shutter: f64) -> Vec<Share> {
    let half = shutter / frames.max(1) as f64 / 2.0;
    if half <= 0.0 {
        let incoming = progress >= 0.5;
        let at = eased(progress, incoming) as f32;
        return vec![Share {
            incoming,
            from: at,
            to: at,
            weight: 1.0,
        }];
    }
    let (open, close) = (progress - half, progress + half);
    let mut cuts: Vec<f64> = (0..=SHARES)
        .map(|i| open + (close - open) * i as f64 / SHARES as f64)
        .collect();
    if open < 0.5 && 0.5 < close && !cuts.contains(&0.5) {
        let at = cuts.partition_point(|&cut| cut < 0.5);
        cuts.insert(at, 0.5);
    }
    cuts.windows(2)
        .filter(|pair| pair[1] > pair[0])
        .map(|pair| {
            let incoming = pair[0] >= 0.5;
            Share {
                incoming,
                from: eased(pair[0], incoming) as f32,
                to: eased(pair[1], incoming) as f32,
                weight: ((pair[1] - pair[0]) / (close - open)) as f32,
            }
        })
        .collect()
}

/// One plane of a picture.
#[derive(Clone, Copy)]
struct Plane<'a> {
    values: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
}

impl<'a> Plane<'a> {
    /// Plane `p` of `canvas`.
    fn of(canvas: &'a Yuv420Mut<'_>, p: usize) -> Self {
        let stride = canvas.strides[p] as usize;
        let (width, height) = match p {
            0 => (canvas.width as usize, canvas.height as usize),
            _ => (
                (canvas.width.div_ceil(2) as usize).min(stride),
                canvas.height.div_ceil(2) as usize,
            ),
        };
        let height = height.min(canvas.planes[p].len() / stride.max(1));
        Plane {
            values: &canvas.planes[p][..],
            width,
            height,
            stride,
        }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.values[y * self.stride + x] as f32
    }

    /// The picture at `(x, y)`, in pixels from its top left corner, read
    /// between the centers of its pixels, its mirror images all round it.
    fn sample(&self, x: f64, y: f64) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (floor(x), floor(y));
        let (fx, fy) = ((x - left as f64) as f32, (y - top as f64) as f32);
        let inside = |i: isize, n: usize| match i >= 0 && i + 1 < n as isize {
            true => (i as usize, i as usize + 1),
            false => (reflect(i, n), reflect(i + 1, n)),
        };
        let ((x0, x1), (y0, y1)) = (inside(left, self.width), inside(top, self.height));
        let upper = self.at(x0, y0) + (self.at(x1, y0) - self.at(x0, y0)) * fx;
        let lower = self.at(x0, y1) + (self.at(x1, y1) - self.at(x0, y1)) * fx;
        upper + (lower - upper) * fy
    }
}

/// The whole number at or below `x`, without a call into the C library.
fn floor(x: f64) -> isize {
    let whole = x as isize;
    whole - ((whole as f64) > x) as isize
}

/// Index `i` of a row of `n` mirrored at both ends, again and again.
fn reflect(i: isize, n: usize) -> usize {
    let twice = 2 * n as isize;
    let m = i.rem_euclid(twice);
    match m >= n as isize {
        true => (twice - 1 - m) as usize,
        false => m as usize,
    }
}

/// Values that repeat every `len` samples, read between samples as
/// straight lines, with running sums of that line for means over any
/// stretch.
struct Periodic {
    values: Vec<f32>,
    /// The integral from sample 0 to each sample, and over a whole period.
    sums: Vec<f64>,
}

impl Periodic {
    fn new(values: Vec<f32>) -> Self {
        let len = values.len();
        let mut sums = Vec::with_capacity(len + 1);
        let mut sum = 0f64;
        sums.push(0.0);
        for i in 0..len {
            sum += (values[i] as f64 + values[(i + 1) % len] as f64) / 2.0;
            sums.push(sum);
        }
        Periodic { values, sums }
    }

    /// A place on the line: sample `whole` and `part` (0 to 1) of the way
    /// to the next.
    fn cursor(&self, whole: isize, part: f64) -> Cursor {
        let len = self.values.len() as isize;
        Cursor {
            periods: whole.div_euclid(len) as f64,
            i: whole.rem_euclid(len) as usize,
            part,
        }
    }

    /// The samples either side of `cursor`.
    fn pair(&self, cursor: &Cursor) -> (f64, f64) {
        let next = if cursor.i + 1 == self.values.len() {
            0
        } else {
            cursor.i + 1
        };
        (self.values[cursor.i] as f64, self.values[next] as f64)
    }

    /// The line at `cursor`.
    fn value(&self, cursor: &Cursor) -> f64 {
        let (a, b) = self.pair(cursor);
        a + (b - a) * cursor.part
    }

    /// The integral from sample 0 to `cursor`.
    fn integral(&self, cursor: &Cursor) -> f64 {
        let (a, b) = self.pair(cursor);
        let period = self.sums[self.values.len()];
        let part = cursor.part;
        cursor.periods * period + self.sums[cursor.i] + part * a + part * part / 2.0 * (b - a)
    }

    /// Moves `cursor` on by `by` samples, at most a period.
    fn step(&self, cursor: &mut Cursor, by: usize) {
        cursor.i += by;
        if cursor.i >= self.values.len() {
            cursor.i -= self.values.len();
            cursor.periods += 1.0;
        }
    }

    /// Adds to each of `out` the mean of the line over the exposure:
    /// output `n` reads the line at `n × stride - offset`, the offset (in
    /// samples) going from each of `offsets` to the next for a share of
    /// the exposure weighing what `weights` says.
    fn smear(&self, offsets: &[f64], weights: &[f64], stride: usize, out: &mut [f32]) {
        let start = |offset: f64| {
            let at = -offset;
            let whole = at.floor();
            self.cursor(whole as isize, at - whole)
        };
        let mut ends: Vec<Cursor> = offsets.iter().map(|&o| start(o)).collect();
        // A share that hardly moves is read where it is, halfway.
        let mut still: Vec<Option<Cursor>> = offsets
            .windows(2)
            .map(|pair| {
                ((pair[1] - pair[0]).abs() < 1e-3).then(|| start((pair[0] + pair[1]) / 2.0))
            })
            .collect();
        let inverses: Vec<f64> = offsets
            .windows(2)
            .map(|pair| 1.0 / (pair[1] - pair[0]))
            .collect();
        let mut integrals = vec![0f64; ends.len()];
        for out in out.iter_mut() {
            for (integral, end) in integrals.iter_mut().zip(&mut ends) {
                *integral = self.integral(end);
                self.step(end, stride);
            }
            let mut value = 0f64;
            for k in 0..weights.len() {
                value += weights[k]
                    * match &mut still[k] {
                        Some(cursor) => {
                            let value = self.value(cursor);
                            self.step(cursor, stride);
                            value
                        }
                        None => (integrals[k] - integrals[k + 1]) * inverses[k],
                    };
            }
            *out += value as f32;
        }
    }
}

/// A place on a [`Periodic`] line.
struct Cursor {
    periods: f64,
    i: usize,
    part: f64,
}

/// The pictures of a transition, outgoing and incoming, as far as the
/// shares need them, moved by `motion` over the exposure `shares` make:
/// into `out`, one unpadded plane each.
pub(super) fn expose(
    pictures: [Option<&Yuv420Mut<'_>>; 2],
    motion: Move,
    shares: &[Share],
    out: &mut [Vec<u8>; 3],
) {
    let luma_width = pictures.iter().flatten().next().map_or(1, |p| p.width) as f32;
    for (p, out) in out.iter_mut().enumerate() {
        let planes = pictures.map(|picture| picture.map(|picture| Plane::of(picture, p)));
        let Some(first) = planes.iter().flatten().next() else {
            continue;
        };
        let (width, height) = (first.width, first.height);
        let mut sum = vec![0f32; width * height];
        for (side, plane) in planes.iter().enumerate() {
            let mine: Vec<Share> = shares
                .iter()
                .filter(|share| share.incoming == (side == 1))
                .copied()
                .collect();
            let Some(plane) = plane.filter(|_| !mine.is_empty()) else {
                continue;
            };
            // The shares of one picture follow on: where each starts and
            // the last ends, along the move.
            let path: Vec<f64> = std::iter::once(mine[0].from)
                .chain(mine.iter().map(|share| share.to))
                .map(f64::from)
                .collect();
            let weights: Vec<f64> = mine.iter().map(|share| share.weight as f64).collect();
            let exposure = Exposure {
                path: &path,
                weights: &weights,
            };
            match motion {
                Move::Whip(along) => {
                    let scale = width as f32 / luma_width;
                    whip(plane, along.map(|v| v * scale), &exposure, &mut sum);
                }
                Move::Zoom(log) => turn_or_zoom(plane, Polar::Zoom(log), &exposure, &mut sum),
                Move::Spin(angle) => turn_or_zoom(plane, Polar::Spin(angle), &exposure, &mut sum),
            }
        }
        out.clear();
        out.extend(sum.iter().map(|v| v.round().clamp(0.0, 255.0) as u8));
    }
}

/// One picture's part of an exposure: where along the move (`u`) each of
/// its shares starts and the last ends, and what each weighs.
struct Exposure<'e> {
    path: &'e [f64],
    weights: &'e [f64],
}

/// Puts unpadded planes `from`, made by [`expose`], into `canvas`.
pub(super) fn put(canvas: &mut Yuv420Mut<'_>, from: &[Vec<u8>; 3]) {
    for (p, from) in from.iter().enumerate() {
        let (width, height) = {
            let plane = Plane::of(canvas, p);
            (plane.width, plane.height)
        };
        let stride = canvas.strides[p] as usize;
        for (row, line) in from.chunks(width.max(1)).take(height).enumerate() {
            canvas.planes[p][row * stride..][..width].copy_from_slice(line);
        }
    }
}

/// Adds to `sum` what `plane` shows over `exposure`, moved `along` pixels
/// at `u = 1`, across or down.
fn whip(plane: Plane<'_>, along: [f32; 2], exposure: &Exposure<'_>, sum: &mut [f32]) {
    let (width, height) = (plane.width, plane.height);
    let across = along[1] == 0.0;
    let (length, distance) = match across {
        true => (width, along[0]),
        false => (height, along[1]),
    };
    let offsets: Vec<f64> = exposure.path.iter().map(|u| u * distance as f64).collect();
    let streak = |n: usize, out: &mut [f32]| {
        // The line and its mirror image: one period of the mirrored line.
        let mut values: Vec<f32> = (0..length)
            .map(|i| match across {
                true => plane.at(i, n),
                false => plane.at(n, i),
            })
            .collect();
        let mirrored: Vec<f32> = values.iter().rev().copied().collect();
        values.extend(mirrored);
        Periodic::new(values).smear(&offsets, exposure.weights, 1, out);
    };
    if across {
        sum.par_chunks_mut(width)
            .enumerate()
            .for_each(|(n, row)| streak(n, row));
        return;
    }
    let mut columns = vec![0f32; width * height];
    columns
        .par_chunks_mut(height)
        .enumerate()
        .for_each(|(n, column)| streak(n, column));
    sum.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        for (x, sum) in row.iter_mut().enumerate() {
            *sum += columns[x * height + y];
        }
    });
}

/// A move about the center of the picture.
#[derive(Clone, Copy)]
enum Polar {
    /// The natural logarithm of the scale at `u = 1`.
    Zoom(f32),
    /// Radians clockwise at `u = 1`.
    Spin(f32),
}

impl Polar {
    /// How far a point moves for each unit of `u`: radians, or the
    /// logarithm of the scale; either times its distance from the center
    /// is about the pixels it goes.
    fn rate(self) -> f64 {
        match self {
            Polar::Zoom(log) => log as f64,
            Polar::Spin(angle) => angle as f64,
        }
    }

    /// Where the move takes a point `m` along it (radians or logarithm),
    /// as the complex number that multiplies a point's offset from the
    /// center to give where it reads the picture.
    fn reading(self, m: f64) -> [f64; 2] {
        match self {
            Polar::Zoom(_) => [(-m).exp(), 0.0],
            Polar::Spin(_) => {
                let (sin, cos) = m.sin_cos();
                [cos, -sin]
            }
        }
    }
}

/// `a` times `b`, as complex numbers.
fn times(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// Pixels a point streaks over a frame up to which a spin or zoom reads
/// the picture directly, at moments a pixel or less apart; from there to
/// twice as far that gives way to reading it along circles or lines,
/// which are read at an eighth of the streak.
const DIRECT: f64 = 8.0;
/// The most moments a share is read at directly: a power of two, past
/// `2 × DIRECT` pixels.
const DIRECT_LEVELS: usize = 5;

/// Points read around a circle `radius` pixels out, a pixel or less apart.
fn around(radius: f64) -> usize {
    ((TAU * radius).ceil() as usize).max(8)
}

/// What a picture shows over an exposure, on circles about its center a
/// pixel apart, the first `first + 0.5` pixels out, each read at an eighth
/// of the streak or a pixel, whichever is shorter: the spin's blur is
/// along each circle.
struct Rings {
    first: usize,
    rings: Vec<Vec<f32>>,
}

impl Rings {
    /// `plane` turned by `angles` (radians, where each share starts and
    /// the last ends) with `weights`, from `from` to `reach` pixels out.
    fn of(
        plane: Plane<'_>,
        center: [f64; 2],
        (from, reach): (f64, f64),
        angles: &[f64],
        weights: &[f64],
    ) -> Self {
        let span = (angles[angles.len() - 1] - angles[0]).abs();
        let first = (from - 1.5).max(0.0) as usize;
        let count = reach.ceil() as usize + 3 - first;
        // At most eight points along the arc a point streaks over.
        let most = (8.0 * TAU / span.max(1e-9)).ceil().max(8.0) as usize;
        let rings = (first..first + count)
            .into_par_iter()
            .map(|j| {
                let radius = j as f64 + 0.5;
                // The circle is read every pixel or less, and its exposure
                // made at every `stride`-th of those points.
                let len = around(radius).min(most);
                let stride = around(radius).div_ceil(len);
                let fine = len * stride;
                let step = TAU / fine as f64;
                // Round the circle a step at a time.
                let (sin, cos) = step.sin_cos();
                let mut along = [radius, 0.0];
                let values = (0..fine)
                    .map(|_| {
                        let value = plane.sample(center[0] + along[0], center[1] + along[1]);
                        along = [
                            along[0] * cos - along[1] * sin,
                            along[0] * sin + along[1] * cos,
                        ];
                        value
                    })
                    .collect();
                let offsets: Vec<f64> = angles.iter().map(|a| a / step).collect();
                let mut out = vec![0f32; len];
                Periodic::new(values).smear(&offsets, weights, stride, &mut out);
                out
            })
            .collect();
        Rings { first, rings }
    }

    /// The exposure `r` pixels from the center at `turn` of the way round
    /// (0 to 1) from pointing right, clockwise.
    fn at(&self, r: f64, turn: f64) -> f64 {
        let ring = (r - 0.5 - self.first as f64).max(0.0);
        let j = (ring as usize).min(self.rings.len() - 2);
        let f = (ring - j as f64).min(1.0);
        let read = |values: &[f32]| {
            let at = turn * values.len() as f64;
            let i = (at as usize).min(values.len() - 1);
            let next = if i + 1 == values.len() { 0 } else { i + 1 };
            let part = at - i as f64;
            values[i] as f64 + (values[next] as f64 - values[i] as f64) * part
        };
        let (inner, outer) = (read(&self.rings[j]), read(&self.rings[j + 1]));
        inner + (outer - inner) * f
    }
}

/// What a picture shows over an exposure, on lines from its center a pixel
/// or less apart where they end, each with points evenly spaced in the
/// logarithm of their distance from the center, an eighth of the streak
/// apart: the zoom's blur is along each line.
struct Rays {
    rays: Vec<f32>,
    around: usize,
    /// Points on each line, the logarithm of the first one's distance, and
    /// the step between them.
    count: usize,
    first: f64,
    step: f64,
}

impl Rays {
    /// `plane` scaled by the exponentials of `logs` (where each share
    /// starts and the last ends) with `weights`, from `from` to `reach`
    /// pixels out.
    fn of(
        plane: Plane<'_>,
        center: [f64; 2],
        (from, reach): (f64, f64),
        logs: &[f64],
        weights: &[f64],
    ) -> Self {
        let (low, high) = logs.iter().fold((f64::MAX, f64::MIN), |(low, high), &l| {
            (low.min(l), high.max(l))
        });
        let step = ((high - low) / 8.0).max(1e-9);
        let first = from.max(0.5).ln() - step;
        let count = ((reach.ln() - first) / step).ceil() as usize + 3;
        let distances: Vec<(f64, f64)> = (0..count)
            .map(|q| {
                let log = first + q as f64 * step;
                (log.exp(), log)
            })
            .collect();
        // Each line is read from where the most grown share reads its first
        // point to where the most shrunk reads its last: every pixel, or
        // farther out, where the streaks are longer than 64 pixels, at a
        // 64th of the streak.
        let near = distances[0].0 * (-high).exp() - 1.0;
        let far = distances[count - 1].0 * (-low).exp() + 2.0;
        let points = Points::between(near.max(0.5), far, (high - low) / 64.0);
        let factors: Vec<f64> = logs.iter().map(|l| (-l).exp()).collect();
        let readings: Vec<Reading> = logs
            .windows(2)
            .map(|pair| match (pair[1] - pair[0]).abs() < 1e-5 {
                true => Reading::Still((-(pair[0] + pair[1]) / 2.0).exp()),
                false => Reading::Moving(1.0 / (pair[1] - pair[0])),
            })
            .collect();
        let around = around(reach);
        let mut rays = vec![0f32; around * count];
        rays.par_chunks_mut(count).enumerate().for_each(|(i, out)| {
            let (sin, cos) = (TAU * i as f64 / around as f64).sin_cos();
            let values: Vec<f32> = (points.distances.iter())
                .map(|u| plane.sample(center[0] + u * cos, center[1] + u * sin))
                .collect();
            let line = Line::new(values, &points);
            let mut integrals = vec![0f64; logs.len()];
            for (out, &(r, log_r)) in out.iter_mut().zip(&distances) {
                for ((integral, &l), &factor) in integrals.iter_mut().zip(logs).zip(&factors) {
                    *integral = line.integral(r * factor, log_r - l);
                }
                let mut value = 0f64;
                for (k, reading) in readings.iter().enumerate() {
                    value += weights[k]
                        * match *reading {
                            Reading::Still(factor) => {
                                line.value(r * factor, log_r - (logs[k] + logs[k + 1]) / 2.0)
                            }
                            Reading::Moving(inverse) => (integrals[k] - integrals[k + 1]) * inverse,
                        };
                }
                *out = value as f32;
            }
        });
        Rays {
            rays,
            around,
            count,
            first,
            step,
        }
    }

    /// The exposure `r` pixels from the center at `turn` of the way round
    /// (0 to 1) from pointing right, clockwise.
    fn at(&self, r: f64, turn: f64) -> f64 {
        let at = turn * self.around as f64;
        let i = (at as usize).min(self.around - 1);
        let next = if i + 1 == self.around { 0 } else { i + 1 };
        let part = at - i as f64;
        let along = ((r.ln() - self.first) / self.step).clamp(0.0, (self.count - 1) as f64);
        let q = (along as usize).min(self.count - 2);
        let f = along - q as f64;
        let read = |ray: usize| {
            let values = &self.rays[ray * self.count..][..self.count];
            values[q] as f64 + (values[q + 1] as f64 - values[q] as f64) * f
        };
        let (a, b) = (read(i), read(next));
        a + (b - a) * part
    }
}

/// How one share of an exposure reads a [`Line`]: at one scale, when it
/// hardly zooms, or as the mean over a stretch of it, given the inverse of
/// the logarithm of how far it zooms.
#[derive(Clone, Copy)]
enum Reading {
    Still(f64),
    Moving(f64),
}

/// The distances from the center a line is read at: every pixel from
/// `near`, then, past where a step of the logarithm `step` is wider than a
/// pixel, every `step` of the logarithm, to `far`.
struct Points {
    distances: Vec<f64>,
    logs: Vec<f64>,
    /// How many are a pixel apart, and the step of the logarithm after.
    linear: usize,
    step: f64,
}

impl Points {
    fn between(near: f64, far: f64, step: f64) -> Self {
        let step = step.max(1e-9);
        // Past `1 / step` pixels, a step of the logarithm is wider.
        let turn = (1.0 / step).max(near);
        let mut distances: Vec<f64> = (0..)
            .map(|j| near + j as f64)
            .take_while(|&u| u < turn.min(far) + 1.0)
            .collect();
        let linear = distances.len();
        let last = distances[linear - 1];
        if last < far {
            let more = ((far / last).ln() / step).ceil() as usize + 1;
            distances.extend((1..=more).map(|j| last * (j as f64 * step).exp()));
        }
        let logs = distances.iter().map(|u| u.ln()).collect();
        Points {
            distances,
            logs,
            linear,
            step,
        }
    }

    /// The point at or just before `u` pixels out, whose logarithm is
    /// `log`, and the last one.
    fn before(&self, u: f64, log: f64) -> usize {
        let last = self.distances.len() - 1;
        let j = match u < self.distances[self.linear - 1] {
            true => (u - self.distances[0]).max(0.0) as usize,
            false => self.linear - 1 + ((log - self.logs[self.linear - 1]) / self.step) as usize,
        };
        // Rounding can put it one off either way.
        let mut j = j.min(last.saturating_sub(1));
        while j > 0 && self.distances[j] > u {
            j -= 1;
        }
        while j + 1 < last && self.distances[j + 1] <= u {
            j += 1;
        }
        j
    }
}

/// A picture read along a line from its center at [`Points`], as straight
/// lines between them, with running sums of it divided by the distance
/// from the center: means over the logarithm of the distance.
struct Line<'l> {
    values: Vec<f32>,
    sums: Vec<f64>,
    points: &'l Points,
}

impl<'l> Line<'l> {
    fn new(values: Vec<f32>, points: &'l Points) -> Self {
        let mut line = Line {
            values,
            sums: Vec::new(),
            points,
        };
        let mut sums = Vec::with_capacity(line.values.len());
        let mut sum = 0f64;
        sums.push(0.0);
        for j in 0..line.values.len() - 1 {
            sum += line.segment(j, points.distances[j + 1], points.logs[j + 1]);
            sums.push(sum);
        }
        line.sums = sums;
        line
    }

    /// The value `u` pixels out, whose logarithm is `log`.
    fn value(&self, u: f64, log: f64) -> f64 {
        let points = &self.points.distances;
        let last = points.len() - 1;
        if u <= points[0] {
            return self.values[0] as f64;
        }
        if u >= points[last] {
            return self.values[last] as f64;
        }
        let j = self.points.before(u, log);
        let f = (u - points[j]) / (points[j + 1] - points[j]);
        self.values[j] as f64 + (self.values[j + 1] as f64 - self.values[j] as f64) * f
    }

    /// ∫ f(u) / u du from the first point to `u`, whose logarithm is
    /// `log`; the line holds its ends beyond them.
    fn integral(&self, u: f64, log: f64) -> f64 {
        let points = self.points;
        let last = self.values.len() - 1;
        if u <= points.distances[0] {
            return self.values[0] as f64 * (log - points.logs[0]);
        }
        if u >= points.distances[last] {
            return self.sums[last] + self.values[last] as f64 * (log - points.logs[last]);
        }
        let j = points.before(u, log);
        self.sums[j] + self.segment(j, u, log)
    }

    /// ∫ f(u) / u du from point `j` to `u` (with logarithm `log`), `f` the
    /// straight line from point `j` to the next.
    fn segment(&self, j: usize, u: f64, log: f64) -> f64 {
        let (from, to) = (self.points.distances[j], self.points.distances[j + 1]);
        let slope = (self.values[j + 1] as f64 - self.values[j] as f64) / (to - from);
        let level = self.values[j] as f64 - slope * from;
        level * (log - self.points.logs[j]) + slope * (u - from)
    }
}

/// How one share of an exposure is read directly: at `2ⁿ` moments a
/// pixel or less apart, from `first`, `step` apart, for each `n` up to
/// [`DIRECT_LEVELS`], as complex numbers that multiply an offset from the
/// center (see [`Polar::reading`]).
struct Moments {
    weight: f64,
    span: f64,
    levels: [([f64; 2], [f64; 2]); DIRECT_LEVELS],
}

/// Adds to `sum` what `plane` shows over `exposure`, turned or zoomed
/// about its center.
fn turn_or_zoom(plane: Plane<'_>, motion: Polar, exposure: &Exposure<'_>, sum: &mut [f32]) {
    let (width, height) = (plane.width, plane.height);
    let center = [width as f64 / 2.0, height as f64 / 2.0];
    let reach = center[0].hypot(center[1]);
    let rate = motion.rate();
    // Where each share starts and the last ends, as angles or logarithms
    // of the scale, and how far it goes in all.
    let path: Vec<f64> = exposure.path.iter().map(|u| u * rate).collect();
    let span = (path[path.len() - 1] - path[0]).abs();
    let weights = exposure.weights;
    // Points at least this far out streak further than read directly.
    let from = DIRECT / span.max(1e-12);
    let polar = from < reach;
    let rings = (polar && matches!(motion, Polar::Spin(_)))
        .then(|| Rings::of(plane, center, (from, reach), &path, weights));
    let rays = (polar && matches!(motion, Polar::Zoom(_)))
        .then(|| Rays::of(plane, center, (from, reach), &path, weights));
    let moments: Vec<Moments> = path
        .windows(2)
        .zip(weights)
        .map(|(pair, &weight)| {
            let along = pair[1] - pair[0];
            let levels = std::array::from_fn(|n| {
                let step = along / (1 << n) as f64;
                (motion.reading(pair[0] + step / 2.0), motion.reading(step))
            });
            Moments {
                weight,
                span: along.abs(),
                levels,
            }
        })
        .collect();
    sum.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let dy = y as f64 + 0.5 - center[1];
        for (x, sum) in row.iter_mut().enumerate() {
            let dx = x as f64 + 0.5 - center[0];
            let r = (dx * dx + dy * dy).sqrt().max(1e-6);
            // From reading the picture directly to reading it along the
            // way it moves.
            let along = ((r * span - DIRECT) / DIRECT).clamp(0.0, 1.0);
            let mut value = 0f64;
            if along < 1.0 {
                let mut direct = 0f64;
                for share in &moments {
                    // A moment for each pixel the point goes, or fewer.
                    // (Truncated plus one: a moment for every pixel, or one more.)
                    let wanted = (r * share.span) as usize + 1;
                    let level = wanted.next_power_of_two().trailing_zeros() as usize;
                    let level = level.min(DIRECT_LEVELS - 1);
                    let (first, step) = share.levels[level];
                    let mut at = times(first, [dx, dy]);
                    let mut total = 0f64;
                    for _ in 0..1usize << level {
                        total += plane.sample(center[0] + at[0], center[1] + at[1]) as f64;
                        at = times(step, at);
                    }
                    direct += share.weight * total / (1 << level) as f64;
                }
                value += (1.0 - along) * direct;
            }
            if along > 0.0 {
                let turn = dy.atan2(dx).rem_euclid(TAU) / TAU;
                let moved = match (&rings, &rays) {
                    (Some(rings), _) => rings.at(r, turn),
                    (_, Some(rays)) => rays.at(r, turn),
                    _ => 0.0,
                };
                value += along * moved;
            }
            *sum += value as f32;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exposure_is_cut_at_the_cut_and_the_speed_is_the_same_either_side() {
        // A frame in the middle of an odd number of frames spans the cut:
        // half its exposure each.
        let middle = shares(0.5, 11, 1.0);
        assert_eq!(middle.len(), SHARES);
        let incoming: f32 = middle.iter().filter(|s| s.incoming).map(|s| s.weight).sum();
        assert!((incoming - 0.5).abs() < 1e-6);
        // Each picture's share ends at the cut where the move is fastest.
        let last_out = middle.iter().rfind(|s| !s.incoming).unwrap();
        let first_in = middle.iter().find(|s| s.incoming).unwrap();
        assert_eq!((last_out.to, first_in.from), (1.0, -1.0));
        let speed = |s: &Share| (s.to - s.from) / s.weight;
        assert!((speed(last_out) - speed(first_in)).abs() < 1e-3 * speed(first_in));
        // Off the middle, the cut is inside one share, which is split.
        let near = shares(0.48, 11, 1.0);
        assert_eq!(near.len(), SHARES + 1);
        let total: f32 = near.iter().map(|s| s.weight).sum();
        assert!((total - 1.0).abs() < 1e-5);
        // Far from it, one picture only, nearly still at the ends.
        let first = shares(0.5 / 12.0, 12, 1.0);
        assert!(first.iter().all(|s| !s.incoming && s.to < 0.01));
        // No shutter: one moment.
        assert_eq!(shares(0.75, 12, 0.0).len(), 1);
    }

    #[test]
    fn lines_from_the_center_give_exact_means_over_the_logarithm_of_the_distance() {
        // A pixel apart out to 20, then a 20th of the logarithm apart.
        let points = Points::between(0.5, 400.0, 0.05);
        assert!(points.linear > 15 && points.distances.len() < points.linear + 80);
        // f(u) = u: ∫ f(u) / u du is the distance gone, on either kind of point.
        let values: Vec<f32> = points.distances.iter().map(|&u| u as f32).collect();
        let line = Line::new(values, &points);
        let integral = |u: f64| line.integral(u, u.ln());
        for (a, b) in [(1.2, 7.9), (3.0, 150.0), (60.5, 333.3)] {
            let found = integral(b) - integral(a);
            assert!((found - (b - a)).abs() < 1e-6 * b, "{a}..{b}: {found}");
            assert!((line.value(b, b.ln()) - b).abs() < 1e-3);
        }
    }

    #[test]
    fn running_sums_give_exact_means_of_a_mirrored_line() {
        let line = Periodic::new(vec![0.0, 10.0, 20.0, 20.0, 10.0, 0.0]);
        let smeared = |offsets: &[f64], weights: &[f64]| {
            let mut out = vec![0f32; 6];
            line.smear(offsets, weights, 1, &mut out);
            out
        };
        // Still: the line itself, or half a sample along it.
        assert_eq!(smeared(&[0.0, 0.0], &[1.0]), line.values);
        assert_eq!(
            smeared(&[-0.5, -0.5], &[1.0]),
            [5.0, 15.0, 20.0, 15.0, 5.0, 0.0]
        );
        // Over a whole period, the mean of all, wherever it starts.
        for start in [-13.2, 0.0, 3.7, 40.1] {
            let out = smeared(&[start, start + 6.0], &[1.0]);
            assert!(out.iter().all(|v| (v - 10.0).abs() < 1e-4), "{out:?}");
        }
        // Two shares, each its weight: half still, half over all.
        let out = smeared(&[0.0, 0.0, 6.0], &[0.5, 0.5]);
        assert!((out[2] - 15.0).abs() < 1e-4, "{out:?}");
        assert_eq!(reflect(-1, 3), 0);
        assert_eq!(reflect(3, 3), 2);
        assert_eq!(reflect(7, 3), 1);
    }
}
