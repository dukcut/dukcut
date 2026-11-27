//! Motion blur of footage: each pixel of a picture averaged along the way
//! what it shows moves while a shutter is open, from the motion between
//! two source frames.
//!
//! The motion of each pixel is, where the four blocks around it are
//! reliable and move alike, their vector; elsewhere (the edge of a moving
//! thing, something too plain to be matched, something covered or
//! uncovered) whichever of their vectors, interpolated or not, and the
//! background's matches the pixel and its neighbours best and comes back
//! when followed there and back; the background's when none does. A pixel that is the same in both
//! frames where it is but not where that motion takes it (a still line or
//! box over moving footage) stands still. What moves otherwise than the background is
//! taken to be in front of it. The exposure is that motion times the share
//! of the time between the two frames the shutter is open, centred on the
//! picture.
//!
//! Each pixel then looks at evenly spaced moments of the exposure, one for
//! about every pixel of the longest motion around it. At each moment it
//! shows the thing in front, if one of those moving around it is over it
//! then; otherwise what it shows itself, taken from where it was at that
//! moment, or its own color where that is something in front, still or
//! moving, that would not pass over it. So a moving thing is streaked
//! beyond its outline over the background and its own edges thin out,
//! while a still overlay stays sharp and does not bleed into what moves
//! behind it. The moments count equally.
//!
//! All arithmetic is integer, and each row depends only on the picture and
//! the motion, so the result is the same on every machine and with any
//! number of threads. A pixel nothing moves near is left exactly as it is.

use rayon::prelude::*;

use super::pyramid::Luma;
use super::tween::Moment;
use super::{BLOCK, Field, Motion, UNIT, between_centres, l1, most_common, round_div};
use crate::Yuv420;
use crate::look::Picture;

/// The most moments one pixel looks at: a pixel apart up to an exposure
/// of 32 pixels, further apart beyond.
pub const MOST_TAPS: usize = 32;
/// Vectors of the four blocks around a pixel closer than this (a pixel)
/// to the pixel's own block's are interpolated.
const SMOOTH: u32 = UNIT as u32;
/// Up to this sum of three differences (a mean of 4 a pixel, in 256ths)
/// a pixel is the same in both frames.
const STILL: u32 = 3 * 4 * 256;
/// How many pixels of a tile must move alike in front for it to streak
/// what is around it.
const FEW: usize = 6;
/// The farthest, in tiles of [`BLOCK`] pixels, a moving thing is looked
/// for around a pixel: 64 pixels, half an exposure of 128.
const MOST_REACH: usize = 8;

/// Which picture of the two frames a motion was found between is smeared.
#[derive(Clone, Copy)]
pub enum Along<'m> {
    /// The first: it moves as the motion's forward field says.
    First,
    /// The second: as its backward field says, the other way.
    Second,
    /// A moment between them drawn with [`between`](super::between),
    /// moving as the motion found for that moment says.
    Moment(&'m Moment),
}

/// Smears `picture`, which is the picture `along` says of the two frames
/// `a` and `b` that `motion` was found between, along its motion into
/// `out`, as a shutter open for `length` 256ths of the time from `a` to
/// `b` would: 128 streaks each thing half as far as it moves from `a` to
/// `b`, centred on where it is. `false`, leaving `out` alone, when there is
/// nothing to follow: the motion is not [usable](Motion::is_usable) (a
/// cut, a poor match, pictures with transparency), the sizes differ or
/// `length` is 0.
pub fn smear(
    picture: &Yuv420<'_>,
    (a, b): (&Yuv420<'_>, &Yuv420<'_>),
    motion: &Motion,
    along: Along<'_>,
    length: u32,
    out: &mut Picture,
) -> bool {
    let size = (picture.width, picture.height);
    let fits = motion.forward.size() == size
        && (a.width, a.height) == size
        && (b.width, b.height) == size
        && motion.forward.grid().0 > 0;
    if !motion.is_usable() || !fits || length == 0 || picture.alpha.is_some() {
        return false;
    }
    let found;
    let (field, background, from, to) = match along {
        Along::First => (&motion.forward, motion.background(), a, b),
        Along::Second => (&motion.backward, most_common(&motion.backward), b, a),
        Along::Moment(moment) => {
            found = moment.field();
            (&found, moment.background(), a, b)
        }
    };
    // How far the picture is from `from` toward `to`.
    let toward = match along {
        Along::Moment(moment) => {
            let (wa, wb) = moment.weights();
            (wb as i64, (wa + wb) as i64)
        }
        _ => (0, 1),
    };
    let pair = Pair {
        from: Luma::of(from, 0),
        to: Luma::of(to, 0),
        toward,
    };
    // A frame's vector is checked by the other direction where it lands; a
    // moment's, by the first frame's own motion where it comes from.
    let back = match along {
        Along::First | Along::Second => Check {
            field: match along {
                Along::First => &motion.backward,
                _ => &motion.forward,
            },
            pair: pair.reversed(),
            along: (1, 1),
            same: false,
        },
        Along::Moment(_) => Check {
            field: &motion.forward,
            pair: Pair {
                toward: (0, 1),
                ..pair
            },
            along: (-toward.0, toward.1),
            same: true,
        },
    };
    let back = Some(&back);
    let streaks = Streaks::new((field, back), background, &pair, length);
    streaks.draw(picture, out);
    true
}

/// The `L∞` length of a vector.
#[inline]
fn linf(v: [i32; 2]) -> u32 {
    v[0].unsigned_abs().max(v[1].unsigned_abs())
}

#[inline]
fn minus(a: [i32; 2], b: [i32; 2]) -> [i32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// Whether `v` moves otherwise than the background's `background`: by
/// more than a pixel and an eighth of its length.
#[inline]
fn moves_otherwise(v: [i32; 2], background: [i32; 2]) -> bool {
    l1(minus(v, background)) > UNIT as u32 + l1(v) / 8
}

/// Half a distance in [`UNIT`]s, rounded halves up: luma to chroma.
#[inline]
fn halve(distance: i32) -> i32 {
    (distance + 1) >> 1
}

/// How far each pixel moves while the shutter is open, and what moves
/// around it.
struct Streaks {
    width: usize,
    height: usize,
    /// By pixel: how far it moves during the exposure, in [`UNIT`]s.
    exposure: Vec<[i32; 2]>,
    /// By pixel: whether it is in front of the background.
    front: Vec<bool>,
    /// By tile of `BLOCK`×`BLOCK` pixels: the longest exposure of what
    /// moves in front near enough to pass over it; none under a pixel.
    reach: Vec<[i32; 2]>,
    /// By tile: whether no pixel in front is near enough for any pixel of
    /// the tile to pass behind it.
    alone: Vec<bool>,
    tiles: usize,
}

impl Streaks {
    fn new(
        (field, back): (&Field, Option<&Check<'_>>),
        background: [i32; 2],
        pair: &Pair<'_>,
        length: u32,
    ) -> Self {
        let (width, height) = (pair.from.width, pair.from.height);
        let edgy = edges(field);
        let mut motion = vec![[0; 2]; width * height];
        let mut front = vec![false; width * height];
        motion
            .par_chunks_mut(width)
            .zip(front.par_chunks_mut(width))
            .enumerate()
            .for_each(|(y, (motion, front))| {
                for x in 0..width {
                    let v = pixel_motion((field, back, &edgy), background, pair, (x, y));
                    front[x] = moves_otherwise(v, background);
                    motion[x] = v;
                }
            });
        let tiles = width.div_ceil(BLOCK);
        let mut streaks = Streaks {
            width,
            height,
            exposure: motion,
            front,
            reach: Vec::new(),
            alone: Vec::new(),
            tiles,
        };
        let reach = streaks.reaches(length);
        // What moves in front around a pixel that moves with the
        // background may move it too, where it matches: the plain edge
        // of a moving thing, whose blocks matched anywhere.
        let (motion, front) = (&mut streaks.exposure, &mut streaks.front);
        motion
            .par_chunks_mut(width)
            .zip(front.par_chunks_mut(width))
            .enumerate()
            .for_each(|(y, (motion, front))| {
                for x in 0..width {
                    let v = reach[(y / BLOCK) * tiles + x / BLOCK];
                    if front[x] || v == [0; 2] || v == motion[x] {
                        continue;
                    }
                    let (px, py) = (x as i32, y as i32);
                    let cost = pair.mismatch(px, py, v);
                    let fits = cost < MATCH
                        && cost < pair.mismatch(px, py, motion[x])
                        && back.is_none_or(|check| check.comes_back((px, py), v));
                    if fits {
                        (motion[x], front[x]) = (v, true);
                    }
                }
            });
        let exposed = |v: [i32; 2]| v.map(|c| round_div(c as i64 * length as i64, 256) as i32);
        streaks
            .exposure
            .par_iter_mut()
            .for_each(|v| *v = exposed(*v));
        streaks.reach = reach.into_iter().map(exposed).collect();
        streaks.alone = streaks.alone();
        streaks
    }

    /// Which tiles have no pixel in front within half the longest
    /// exposure of any pixel.
    fn alone(&self) -> Vec<bool> {
        let (tiles, rows) = (self.tiles, self.height.div_ceil(BLOCK));
        let longest = self.exposure.iter().map(|&e| linf(e)).max().unwrap_or(0);
        let radius = (longest / 2).div_ceil((BLOCK as i32 * UNIT) as u32) as usize + 1;
        let mut near = vec![false; tiles * rows];
        for (i, _) in self.front.iter().enumerate().filter(|(_, front)| **front) {
            let (x, y) = (i % self.width, i / self.width);
            near[(y / BLOCK) * tiles + x / BLOCK] = true;
        }
        // Spread across, then down.
        let mut across = vec![false; tiles * rows];
        for row in 0..rows {
            for col in 0..tiles {
                across[row * tiles + col] = (col.saturating_sub(radius)
                    ..(col + radius + 1).min(tiles))
                    .any(|c| near[row * tiles + c]);
            }
        }
        (0..tiles * rows)
            .map(|t| {
                let (col, row) = (t % tiles, t / tiles);
                !(row.saturating_sub(radius)..(row + radius + 1).min(rows))
                    .any(|r| across[r * tiles + col])
            })
            .collect()
    }

    /// The motion in front that most pixels of the tiles around each tile
    /// share, to a whole pixel (of equals the longest, then the first), as
    /// far around as the longest exposure of `length` is half long: what
    /// passes over that tile during the exposure, if anything does. Stray
    /// pixels in front, fewer than [`FEW`] in a tile, do not count. Reads
    /// `exposure` as each pixel's motion.
    fn reaches(&self, length: u32) -> Vec<[i32; 2]> {
        let (tiles, rows) = (self.tiles, self.height.div_ceil(BLOCK));
        let mut own = vec![([0; 2], 0); tiles * rows];
        let mut longest = 0;
        let mut found = Vec::with_capacity(BLOCK * BLOCK);
        for (t, own) in own.iter_mut().enumerate() {
            let (col, row) = (t % tiles, t / tiles);
            found.clear();
            for y in row * BLOCK..((row + 1) * BLOCK).min(self.height) {
                for x in col * BLOCK..((col + 1) * BLOCK).min(self.width) {
                    let i = y * self.width + x;
                    if self.front[i] {
                        let e = self.exposure[i];
                        found.push(e.map(|c| round_div(c as i64, UNIT as i64) as i32 * UNIT));
                    }
                }
            }
            found.sort_unstable();
            for run in found.chunk_by(|a, b| a == b) {
                if run.len() > own.1 && linf(run[0]) >= UNIT as u32 {
                    *own = (run[0], run.len());
                }
            }
            if own.1 < FEW {
                *own = ([0; 2], 0);
            }
            longest = longest.max(linf(own.0));
        }
        if longest == 0 {
            return vec![[0; 2]; tiles * rows];
        }
        // Half the longest exposure, in tiles, and one more.
        let half = (longest as u64 * length as u64).div_ceil(2 * 256);
        let radius = (half.div_ceil((BLOCK as i32 * UNIT) as u64) as usize + 1).min(MOST_REACH);
        let mut reach = vec![[0; 2]; tiles * rows];
        let mut counts: Vec<([i32; 2], usize)> = Vec::new();
        for row in 0..rows {
            for col in 0..tiles {
                counts.clear();
                for r in row.saturating_sub(radius)..(row + radius + 1).min(rows) {
                    for c in col.saturating_sub(radius)..(col + radius + 1).min(tiles) {
                        let (v, count) = own[r * tiles + c];
                        if count == 0 {
                            continue;
                        }
                        match counts.iter_mut().find(|(w, _)| *w == v) {
                            Some((_, total)) => *total += count,
                            None => counts.push((v, count)),
                        }
                    }
                }
                let mut best = ([0; 2], 0);
                for &(v, count) in &counts {
                    if count > best.1 || (count == best.1 && linf(v) > linf(best.0)) {
                        best = (v, count);
                    }
                }
                reach[row * tiles + col] = best.0;
            }
        }
        reach
    }

    /// The exposure of the pixel nearest `at` (in [`UNIT`]s from pixel
    /// `(x, y)`), if it is in front.
    #[inline]
    fn front_at(&self, x: usize, y: usize, at: [i32; 2]) -> Option<[i32; 2]> {
        let px = x as i32 + round_div(at[0] as i64, UNIT as i64) as i32;
        let py = y as i32 + round_div(at[1] as i64, UNIT as i64) as i32;
        if px < 0 || py < 0 || px as usize >= self.width || py as usize >= self.height {
            return None;
        }
        let i = py as usize * self.width + px as usize;
        self.front[i].then(|| self.exposure[i])
    }

    /// Where pixel `(x, y)` takes its samples, relative to itself, in luma
    /// [`UNIT`]s, into `out`: how many it takes, or 0 when it stays as it
    /// is.
    fn taps(&self, x: usize, y: usize, out: &mut Taps) -> usize {
        let Taps { taps: out, along } = out;
        let i = y * self.width + x;
        let own = self.exposure[i];
        let reach = self.reach[(y / BLOCK) * self.tiles + x / BLOCK];
        let longest = linf(own).max(linf(reach));
        let count = (longest.div_ceil(UNIT as u32) as usize).min(MOST_TAPS);
        if count <= 1 {
            return 0;
        }
        let n = count as i64;
        let tile = (y / BLOCK) * self.tiles + x / BLOCK;
        if reach == [0; 2] && self.alone[tile] {
            // Nothing in front anywhere near: along its own motion, as the
            // pixel before it often is.
            if *along != Some((own, count)) {
                spread(own, count, &mut out[..count]);
                *along = Some((own, count));
            }
            return count;
        }
        *along = None;
        let (mut ours, mut theirs) = ([[0; 2]; MOST_TAPS], [[0; 2]; MOST_TAPS]);
        spread(own, count, &mut ours[..count]);
        spread(reach, count, &mut theirs[..count]);
        for (j, tap) in out.iter_mut().take(count).enumerate() {
            // From -(n - 1) to n - 1: moments at (2j + 1 - n) / 2n of the exposure.
            let k = 2 * j as i64 + 1 - n;
            // Something in front, around the pixel, that is over it then.
            // It moves about as the longest around does, and so is where
            // this pixel is then, to within a pixel.
            let over = (reach != [0; 2]).then_some(theirs[j]).filter(|&d| {
                self.front_at(x, y, d).is_some_and(|e| {
                    let off = linf(minus(e, reach));
                    2 * off <= linf(reach) && off as i64 * k.abs() <= 2 * n * UNIT as i64
                })
            });
            *tap = match over {
                Some(d) => d,
                None => {
                    let d = ours[j];
                    match self.front[i] || self.front_at(x, y, d).is_none() {
                        true => d,
                        // What it shows passes behind something there.
                        false => [0; 2],
                    }
                }
            };
        }
        count
    }

    /// Draws the smeared `picture` into `out`.
    fn draw(&self, picture: &Yuv420<'_>, out: &mut Picture) {
        let (w, h) = (self.width, self.height);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        (out.width, out.height) = (picture.width, picture.height);
        out.alpha = None;
        let planes = [0, 1, 2].map(|p| Luma::of(picture, p));
        let [luma, u, v] = &mut out.planes;
        luma.resize(w * h, 0);
        u.resize(cw * ch, 0);
        v.resize(cw * ch, 0);
        luma.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let mut taps = Taps::default();
            for (x, value) in row.iter_mut().enumerate() {
                let count = self.taps(x, y, &mut taps);
                let (px, py) = (x as i32 * UNIT, y as i32 * UNIT);
                *value = match count {
                    0 => planes[0].at(x as i32, y as i32),
                    _ => mean(&planes[0], (px, py), &taps.taps[..count]),
                };
            }
        });
        u.par_chunks_mut(cw)
            .zip(v.par_chunks_mut(cw))
            .enumerate()
            .for_each(|(y, (row_u, row_v))| {
                let mut taps = Taps::default();
                let mut halved = [[0; 2]; MOST_TAPS];
                // A chroma pixel goes by the luma pixel at its top left,
                // and moves half as far.
                let ly = (2 * y).min(h - 1);
                for x in 0..row_u.len() {
                    let count = self.taps((2 * x).min(w - 1), ly, &mut taps);
                    for (half, tap) in halved.iter_mut().zip(&taps.taps[..count]) {
                        *half = tap.map(halve);
                    }
                    let (px, py) = (x as i32 * UNIT, y as i32 * UNIT);
                    for (row, plane) in [(&mut *row_u, &planes[1]), (&mut *row_v, &planes[2])] {
                        row[x] = match count {
                            0 => plane.at(x as i32, y as i32),
                            _ => mean(plane, (px, py), &halved[..count]),
                        };
                    }
                }
            });
    }
}

/// Where something moving by `v` during the exposure is, relative to
/// where it is at its middle, at each of `out.len()` evenly spaced
/// moments, in the middle of each one's share of it: `-v × (2j + 1 - n) /
/// 2n` for the `j`-th of `n`, rounded halves up, found by stepping rather
/// than dividing for each.
fn spread(v: [i32; 2], n: usize, out: &mut [[i32; 2]]) {
    let n = n as i64;
    for c in 0..2 {
        // round_div(-v·k, 2n) = (2·(-v·k) + 2n) div 4n, k stepping by 2.
        let (step, divisor) = (-4 * v[c] as i64, 4 * n);
        let first = 2 * -(v[c] as i64) * (1 - n) + 2 * n;
        let (mut quotient, mut remainder) = (first.div_euclid(divisor), first.rem_euclid(divisor));
        let (dq, dr) = (step.div_euclid(divisor), step.rem_euclid(divisor));
        for tap in out.iter_mut() {
            tap[c] = quotient as i32;
            quotient += dq;
            remainder += dr;
            if remainder >= divisor {
                remainder -= divisor;
                quotient += 1;
            }
        }
    }
}

/// Where a pixel takes its samples, relative to itself, and the motion
/// and count they were made for when that was its own motion alone.
struct Taps {
    taps: [[i32; 2]; MOST_TAPS],
    along: Option<([i32; 2], usize)>,
}

impl Default for Taps {
    fn default() -> Self {
        Taps {
            taps: [[0; 2]; MOST_TAPS],
            along: None,
        }
    }
}

/// The mean of `plane`'s bilinear samples at `at` moved by each of `taps`
/// (in [`UNIT`]s of the plane), rounded.
#[inline]
fn mean(plane: &Luma<'_>, at: (i32, i32), taps: &[[i32; 2]]) -> u8 {
    let (w, h) = (plane.width as i32, plane.height as i32);
    let sum: u32 = taps
        .iter()
        .map(|&d| {
            let (x, y) = (at.0 + d[0], at.1 + d[1]);
            let (ix, iy) = (x >> 4, y >> 4);
            // Inside, without the edge's clamping.
            if ix >= 0 && iy >= 0 && ix + 1 < w && iy + 1 < h {
                let (fx, fy) = ((x & 15) as u32, (y & 15) as u32);
                let i = iy as usize * plane.stride + ix as usize;
                let (upper, lower) = (&plane.data[i..i + 2], &plane.data[i + plane.stride..][..2]);
                let top = upper[0] as u32 * (16 - fx) + upper[1] as u32 * fx;
                let bottom = lower[0] as u32 * (16 - fx) + lower[1] as u32 * fx;
                top * (16 - fy) + bottom * fy
            } else {
                plane.sample(x, y)
            }
        })
        .sum();
    let total = taps.len() as u32 * 256;
    ((sum + total / 2) / total) as u8
}

/// The motion of pixel `(x, y)` of the picture `field` describes, from
/// `from` (that picture's luma) to `to`, in [`UNIT`]s. Where the four
/// blocks around it are reliable and move exactly alike, theirs.
/// Otherwise, of their vectors interpolated (where they are reliable and
/// move within a pixel of each other), its own block's, the four's and
/// those of the blocks next to its own,
/// those that `back` (the motion found the other way) agrees with,
/// and the background's, the first that takes the pixel and the four
/// around it in `from` to the most alike in `to` (by the three that match
/// best): the edge of a moving
/// thing, or something too plain or too changed for blocks to be matched
/// reliably. Where none matches (what the next frame covers), the
/// background's. None where it stands still while that motion would move
/// it.
fn pixel_motion(
    (field, back, edgy): (&Field, Option<&Check<'_>>, &[bool]),
    background: [i32; 2],
    pair: &Pair<'_>,
    (x, y): (usize, usize),
) -> [i32; 2] {
    let (cols, rows) = field.grid();
    let (px, py) = (x as i32, y as i32);
    let index = field.index_at([px * UNIT, py * UNIT]);
    let ((c0, c1, _), (r0, r1, _)) = (
        between_centres(x as u32, cols),
        between_centres(y as u32, rows),
    );
    let corners = [(c0, r0), (c1, r0), (c0, r1), (c1, r1)].map(|(c, r)| r * cols + c);
    // Away from any edge of what moves, the vectors around it.
    let v = match !edgy[index] && corners.iter().all(|&i| !edgy[i]) {
        true => field.at(x as u32, y as u32),
        false => {
            let own = field.vectors[index];
            let smooth = field.reliable[index]
                && (corners.iter())
                    .all(|&i| field.reliable[i] && l1(minus(field.vectors[i], own)) <= SMOOTH);
            // Blocks too plain to match follow their surroundings, and the
            // pixel's own match settles whether that is right here. A
            // plain block can follow the wrong surroundings: its
            // neighbours' vectors are offered too.
            let (col, row) = (index % cols, index / cols);
            let ring = (row.saturating_sub(1)..(row + 2).min(rows)).flat_map(|r| {
                (col.saturating_sub(1)..(col + 2).min(cols)).map(move |c| r * cols + c)
            });
            let mut candidates: Vec<[i32; 2]> = Vec::with_capacity(16);
            let offered = (smooth.then(|| field.at(x as u32, y as u32)).into_iter()).chain(
                (std::iter::once(index).chain(corners).chain(ring)).map(|i| field.vectors[i]),
            );
            for v in offered {
                if !candidates.contains(&v) {
                    candidates.push(v);
                }
            }
            if !candidates.contains(&background) {
                candidates.push(background);
            }
            // Of those that match, the best (of equals the first) that
            // comes back; the background's when none does.
            let mut costs: Vec<(u32, usize)> = (candidates.iter().enumerate())
                .map(|(i, &v)| (pair.mismatch(px, py, v), i))
                .filter(|&(cost, _)| cost < MATCH)
                .collect();
            costs.sort_unstable();
            costs
                .iter()
                .map(|&(_, i)| candidates[i])
                .find(|&v| {
                    v == background || back.is_none_or(|check| check.comes_back((px, py), v))
                })
                .unwrap_or(background)
        }
    };
    match v != [0; 2] && pair.stands_still(px, py, v) {
        true => [0; 2],
        false => v,
    }
}

/// Which blocks of `field` are at an edge of what moves: next to one that
/// moves by more than [`EDGE`] otherwise. Elsewhere, even blocks too plain
/// to match reliably move as those around them do.
fn edges(field: &Field) -> Vec<bool> {
    let (cols, rows) = field.grid();
    (0..cols * rows)
        .map(|i| {
            let (col, row) = (i % cols, i / cols);
            (row.saturating_sub(1)..(row + 2).min(rows)).any(|r| {
                (col.saturating_sub(1)..(col + 2).min(cols))
                    .any(|c| l1(minus(field.vectors[r * cols + c], field.vectors[i])) > EDGE)
            })
        })
        .collect()
}

/// Blocks whose vectors are further apart than this (two pixels) move
/// differently: one of them is at the edge of something moving.
const EDGE: u32 = 2 * UNIT as u32;

/// How a vector found for a pixel of the picture smeared is checked: by
/// the vectors of `field` where the pixel lands, moved by `along` of it,
/// chosen by how well they match there between the two frames of `pair`;
/// they move the `same` way, or back.
struct Check<'f> {
    field: &'f Field,
    pair: Pair<'f>,
    along: (i64, i64),
    same: bool,
}

impl Check<'_> {
    /// Whether following `v` from the pixel at `(px, py)` and back comes
    /// back to it: by the vector of the one of the four blocks around where
    /// it lands that matches best there, unless that block is too plain for
    /// its vector to tell. What the next frame covers matches nothing, and
    /// must not be taken for what moves over it.
    fn comes_back(&self, (px, py): (i32, i32), v: [i32; 2]) -> bool {
        let field = self.field;
        let (part, whole) = self.along;
        let lands = [0, 1].map(|c| {
            let at = [px, py][c] * UNIT + round_div(v[c] as i64 * part, whole) as i32;
            round_div(at as i64, UNIT as i64) as i32
        });
        let (cols, rows) = field.grid();
        let around = |c: i32, n: usize| between_centres(c.max(0) as u32, n);
        let ((c0, c1, _), (r0, r1, _)) = (around(lands[0], cols), around(lands[1], rows));
        let mut best = (0, u32::MAX);
        for (c, r) in [(c0, r0), (c1, r0), (c0, r1), (c1, r1)] {
            let i = r * cols + c;
            let cost = self.pair.mismatch(lands[0], lands[1], field.vectors[i]);
            if cost < best.1 {
                best = (i, cost);
            }
        }
        let w = field.vectors[best.0];
        let off = match self.same {
            true => minus(v, w),
            false => [v[0] + w[0], v[1] + w[1]],
        };
        !field.reliable[best.0] || l1(off) <= UNIT as u32 + l1(v) / 8
    }
}

/// From this sum of the three smallest differences over [`AROUND`] (a
/// mean of 4 a pixel, in 256ths) a vector does not match a pixel; with
/// none that does, it moves with the background.
const MATCH: u32 = 3 * 4 * 256;

/// The pixel and the four around it, where a pixel's match is measured.
const AROUND: [[i32; 2]; 5] = [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]];

/// The luma of the two frames a motion was found between, and how far
/// from the first toward the second the picture smeared is, as a
/// fraction: 0 for the first itself.
struct Pair<'a> {
    from: Luma<'a>,
    to: Luma<'a>,
    toward: (i64, i64),
}

impl Pair<'_> {
    /// The same two the other way, at `to`.
    fn reversed(&self) -> Self {
        Pair {
            from: self.to,
            to: self.from,
            toward: (0, 1),
        }
    }

    /// How unlike the pixel at `(px, py)` and the four around it, moving
    /// by `v` from `from` to `to`, are in the two: the sum of the three
    /// smallest differences of the five, in 256ths, so that a pixel at
    /// the edge of a moving thing is judged by its side of the edge.
    fn mismatch(&self, px: i32, py: i32, v: [i32; 2]) -> u32 {
        let (part, whole) = self.toward;
        let back = v.map(|c| round_div(-(c as i64) * part, whole) as i32);
        let forth = [v[0] + back[0], v[1] + back[1]];
        let errors = match back == [0; 2] && forth == [0; 2] {
            // Where they are: whole pixels.
            true => AROUND.map(|[dx, dy]| {
                let (x, y) = (px + dx, py + dy);
                (self.from.at(x, y).abs_diff(self.to.at(x, y)) as u32) * 256
            }),
            false => AROUND.map(|[dx, dy]| {
                let (x, y) = ((px + dx) * UNIT, (py + dy) * UNIT);
                let here = self.from.sample(x + back[0], y + back[1]);
                here.abs_diff(self.to.sample(x + forth[0], y + forth[1]))
            }),
        };
        // All but the two largest.
        let (mut first, mut second) = (0, 0);
        for &e in &errors {
            if e > first {
                (first, second) = (e, first);
            } else if e > second {
                second = e;
            }
        }
        errors.iter().sum::<u32>() - first - second
    }

    /// Whether the pixel at `(x, y)` stands still rather than moving by
    /// `v`: it and those around it are the same in the two where they are
    /// (to within [`STILL`]), and more so than along `v`. A still line or
    /// box over moving footage; something plain that moves looks the same
    /// either way, and moves.
    fn stands_still(&self, x: i32, y: i32, v: [i32; 2]) -> bool {
        let here = self.mismatch(x, y, [0; 2]);
        here <= STILL && here < self.mismatch(x, y, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_gives_the_rounded_quotients() {
        for n in 2..=MOST_TAPS {
            for c in [-517, -64, -17, -1, 0, 1, 5, 16, 33, 400, 1023] {
                let mut out = vec![[0; 2]; n];
                spread([c, -c], n, &mut out);
                for (j, tap) in out.iter().enumerate() {
                    let k = 2 * j as i64 + 1 - n as i64;
                    let want = |v: i32| round_div(-(v as i64) * k, 2 * n as i64) as i32;
                    assert_eq!(*tap, [want(c), want(-c)], "{c} over {n}, tap {j}");
                }
            }
        }
    }
}
