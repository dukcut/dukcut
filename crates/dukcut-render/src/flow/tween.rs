//! A moment between two pictures: the motion at that moment, block by
//! block ([`Moment`]), and the picture drawn from it ([`between`]).

use rayon::prelude::*;

use super::pyramid::{Luma, taps};
use super::search::origin;
use super::{BLOCK, Field, Motion, UNIT, between_centres, l1, round_div};
use crate::Yuv420;
use crate::cpu::mix_pair;
use crate::look::Picture;

/// What a candidate that shows one picture only costs, in the sum of
/// absolute differences of a block: as much as a match differing by 12 a
/// pixel, or by 6 when that picture's own motion there agrees with it.
const ONE_SIDED: u32 = 12 * (BLOCK * BLOCK) as u32;
const ONE_SIDED_AGREED: u32 = 6 * (BLOCK * BLOCK) as u32;
/// Beyond this cost (a mean difference of 28 a pixel) the best match is
/// no match, and the block is cross-faded where it is.
const FADE: u32 = 28 * (BLOCK * BLOCK) as u32;
/// The same two, for one pixel, in 256ths.
const ONE_SIDED_PIXEL: u32 = 12 * 256;
const FADE_PIXEL: u32 = 28 * 256;
/// What following the background's motion adds to a block's cost (a
/// mean of 3 a pixel) and to a pixel's (in 256ths, over five samples):
/// where a thing passes over the background, the background matches in
/// both pictures too, and the thing should win.
const BACKGROUND: u32 = 3 * (BLOCK * BLOCK) as u32;
const BACKGROUND_PIXEL: u32 = 5 * 3 * 256;
/// What a vector's length adds to its cost, so that of two equal matches
/// the shorter wins: 1 a pixel, at most 32 (well under [`BACKGROUND`]).
fn length(v: [i32; 2]) -> u32 {
    (l1(v) / UNIT as u32).min(32)
}
/// Up to this sum of absolute differences (a mean of 2 a pixel) a block
/// the same in both pictures where it is stands still.
const STILL: u32 = 2 * (BLOCK * BLOCK) as u32;
/// How many vectors a block of a moment considers at most.
const MOST_CANDIDATES: usize = 12;
/// Vectors of the four blocks around a pixel closer than this (a pixel)
/// are interpolated; further apart, the pixel picks one.
const SMOOTH: i32 = UNIT;

/// Which pictures a block of a moment is drawn from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    /// Both, along the vector, mixed by how close the moment is to each.
    #[default]
    Both,
    /// The first only: what it shows there is covered in the second.
    First,
    /// The second only: what it shows there is uncovered since the first.
    Second,
    /// Both where they are, cross-faded: nothing matched.
    Fade,
}

/// The motion at a moment between two pictures, one vector per 8×8 block
/// of the picture at that moment, each with the pictures it is drawn
/// from. Vectors are the motion from the first picture to the second, in
/// [`UNIT`]s, of what is at the block at that moment; a pixel's content is
/// taken from `position - t × vector` in the first picture and
/// `position + (1 - t) × vector` in the second, `t` the moment's weight
/// toward the second.
#[derive(Clone, Debug, Default)]
pub struct Moment {
    width: u32,
    height: u32,
    cols: usize,
    rows: usize,
    weights: (u32, u32),
    background: [i32; 2],
    vectors: Vec<[i32; 2]>,
    shows: Vec<Shows>,
    /// Where each block takes its sample in the first picture, relative
    /// to itself ([`Moment::back`] of its vector).
    backs: Vec<[i32; 2]>,
    /// Whether each block has pixels the same in both pictures where they
    /// are while the background moves (perhaps a still line over moving
    /// footage), or is
    /// near enough one that has for what moves to pass under them.
    stills: Vec<bool>,
    /// How the pixels between each two columns and two rows of block
    /// centres are drawn, by [`pair`] of rows then of columns, with no
    /// weight on the lower row yet.
    quads: Vec<Quad>,
    /// Vectors that land in each block, by block from `starts`.
    landed: Vec<[i32; 2]>,
    starts: Vec<u32>,
    /// Each landing as (block, vector), in the order found.
    landings: Vec<(u32, [i32; 2])>,
}

/// Where a pixel of a moment takes its two samples, in [`UNIT`]s of the
/// pictures, and how much of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pick {
    vector: [i32; 2],
    first: [i32; 2],
    second: [i32; 2],
    weights: (u32, u32),
}

impl Moment {
    /// The size of the pictures.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Columns and rows of blocks.
    pub fn grid(&self) -> (usize, usize) {
        (self.cols, self.rows)
    }

    /// The vector of the block at `(col, row)` and what it shows.
    pub fn block(&self, col: usize, row: usize) -> ([i32; 2], Shows) {
        let i = row * self.cols + col;
        (self.vectors[i], self.shows[i])
    }

    /// The motion at the moment as a field over the picture drawn there:
    /// each block's vector, reliable unless nothing matched there and the
    /// block is cross-faded. Costs and detail are not known.
    pub(super) fn field(&self) -> Field {
        let blocks = self.vectors.len();
        Field {
            width: self.width,
            height: self.height,
            cols: self.cols,
            rows: self.rows,
            vectors: self.vectors.clone(),
            costs: vec![0; blocks],
            details: vec![0; blocks],
            reliable: self
                .shows
                .iter()
                .map(|&shows| shows != Shows::Fade)
                .collect(),
        }
    }

    /// The background's motion the moment was found with.
    pub(super) fn background(&self) -> [i32; 2] {
        self.background
    }

    /// How much of the first picture and of the second the moment is.
    pub(super) fn weights(&self) -> (u32, u32) {
        self.weights
    }

    /// Finds the motion at the moment `weights` describes (how much of the
    /// first picture and of the second it is, as for
    /// [`mix_pair`](crate::cpu::mix_pair)) between `a` and `b`, from
    /// their `motion`. Expects `motion` to be usable and of these
    /// pictures.
    pub fn find(&mut self, a: &Yuv420<'_>, b: &Yuv420<'_>, motion: &Motion, weights: (u32, u32)) {
        let (forward, backward) = (&motion.forward, &motion.backward);
        (self.width, self.height) = forward.size();
        (self.cols, self.rows) = forward.grid();
        self.weights = weights;
        self.background = motion.background();
        self.land(forward, backward);
        let (la, lb) = (Luma::of(a, 0), Luma::of(b, 0));
        let (cols, rows) = (self.cols, self.rows);
        let mut chosen = vec![([0; 2], Shows::Both); cols * rows];
        let this = &*self;
        chosen
            .par_chunks_mut(cols.max(1))
            .enumerate()
            .for_each(|(row, out)| {
                for (col, slot) in out.iter_mut().enumerate() {
                    *slot = this.choose(&la, &lb, motion, col, row);
                }
            });
        debug_assert_eq!(chosen.len(), rows * cols);
        self.vectors.clear();
        self.shows.clear();
        self.vectors.extend(chosen.iter().map(|(v, _)| *v));
        self.shows.extend(chosen.iter().map(|(_, s)| *s));
        let backs: Vec<[i32; 2]> = self.vectors.iter().map(|&v| self.back(v)).collect();
        self.backs = backs;
        let stills: Vec<bool> = (0..rows * cols)
            .into_par_iter()
            .map(|i| {
                let at = (
                    origin(i % cols, self.width as usize),
                    origin(i / cols, self.height as usize),
                );
                // Only over a moving background: over a still one, what
                // is the same in both pictures is the background a thing
                // passes over.
                self.behind([0, 0], 1) == 0
                    && still_pixels(&la, &lb, at, self.background) >= STILL_PIXELS
            })
            .collect();
        // And the blocks around them, as far as the background moves:
        // where what moves passes under what stands still.
        let reach =
            (self.background[0].abs().max(self.background[1].abs()) / UNIT) as usize / BLOCK + 1;
        let near = |i: usize| {
            let (col, row) = (i % cols, i / cols);
            let rows_near = row.saturating_sub(reach)..(row + reach + 1).min(rows);
            rows_near.into_iter().any(|r| {
                (col.saturating_sub(reach)..(col + reach + 1).min(cols))
                    .any(|c| stills[r * cols + c])
            })
        };
        self.stills = match stills.contains(&true) {
            true => (0..rows * cols).map(near).collect(),
            false => stills,
        };
        let side = |p: usize, count: usize| (p.saturating_sub(1), p.min(count - 1));
        let quads: Vec<Quad> = (0..=rows)
            .flat_map(|pr| (0..=cols).map(move |pc| (pr, pc)))
            .map(|(pr, pc)| self.quad(side(pc, cols), side(pr, rows), 0))
            .collect();
        self.quads = quads;
    }

    /// Where content found at a block of the moment is in the first
    /// picture, relative to the block: `-t × v`. The second picture's is
    /// `v` further.
    fn back(&self, v: [i32; 2]) -> [i32; 2] {
        let (wa, wb) = self.weights;
        let total = (wa + wb) as i64;
        v.map(|c| -round_div(c as i64 * wb as i64, total) as i32)
    }

    /// Lets every reliable block of either picture offer its vector to
    /// the blocks around where it is at this moment.
    fn land(&mut self, forward: &Field, backward: &Field) {
        let (wa, wb) = self.weights;
        let total = (wa + wb) as i64;
        let (cols, rows) = (self.cols as i64, self.rows as i64);
        self.landings.clear();
        let side = (BLOCK as i32 * UNIT) as i64;
        let half = side / 2;
        for (field, toward, sign) in [(forward, wb, 1), (backward, wa, -1)] {
            for row in 0..self.rows {
                for col in 0..self.cols {
                    if !field.is_reliable(col, row) {
                        continue;
                    }
                    let v = field.vector(col, row);
                    let centre = field.centre(col, row);
                    let at: [i64; 2] = std::array::from_fn(|i| {
                        centre[i] as i64 + round_div(v[i] as i64 * toward as i64, total)
                    });
                    let (c0, r0) = (
                        (at[0] - half).div_euclid(side),
                        (at[1] - half).div_euclid(side),
                    );
                    let offered = [sign * v[0], sign * v[1]];
                    for (c, r) in [(c0, r0), (c0 + 1, r0), (c0, r0 + 1), (c0 + 1, r0 + 1)] {
                        if (0..cols).contains(&c) && (0..rows).contains(&r) {
                            self.landings.push(((r * cols + c) as u32, offered));
                        }
                    }
                }
            }
        }
        // By block, in the order found.
        let count = self.cols * self.rows;
        self.starts.clear();
        self.starts.resize(count + 1, 0);
        for &(block, _) in &self.landings {
            self.starts[block as usize + 1] += 1;
        }
        for i in 0..count {
            self.starts[i + 1] += self.starts[i];
        }
        self.landed.clear();
        self.landed.resize(self.landings.len(), [0; 2]);
        let mut next: Vec<u32> = self.starts[..count].to_vec();
        for &(block, v) in &self.landings {
            self.landed[next[block as usize] as usize] = v;
            next[block as usize] += 1;
        }
    }

    /// The vector of the block at `(col, row)` and what it shows.
    fn choose(
        &self,
        a: &Luma<'_>,
        b: &Luma<'_>,
        motion: &Motion,
        col: usize,
        row: usize,
    ) -> ([i32; 2], Shows) {
        let (forward, backward) = (&motion.forward, &motion.backward);
        let i = row * self.cols + col;
        let mut candidates = [[0; 2]; MOST_CANDIDATES];
        let mut count = 0;
        let back = backward.vector(col, row);
        let own = [forward.vector(col, row), [-back[0], -back[1]]];
        let landed = &self.landed[self.starts[i] as usize..self.starts[i + 1] as usize];
        for v in [[0, 0]].iter().chain(&own).chain(landed) {
            if count == MOST_CANDIDATES {
                break;
            }
            if !candidates[..count].contains(v) {
                candidates[count] = *v;
                count += 1;
            }
        }
        let at = (
            origin(col, self.width as usize),
            origin(row, self.height as usize),
        );
        let centre = forward.centre(col, row);
        let size = [self.width as i32 * UNIT, self.height as i32 * UNIT];
        let mut best = (u32::MAX, [0; 2], Shows::Fade);
        for &v in &candidates[..count] {
            let first = self.back(v);
            let second = [first[0] + v[0], first[1] + v[1]];
            let in_first = [centre[0] + first[0], centre[1] + first[1]];
            let in_second = [centre[0] + second[0], centre[1] + second[1]];
            let (seen_first, seen_second) = (
                self.seen(forward, in_first, size, v, false),
                self.seen(backward, in_second, size, v, true),
            );
            let length = length(v);
            let one_sided = |seen: Seen| match seen {
                Seen::Agrees => ONE_SIDED_AGREED + length,
                _ => ONE_SIDED + length,
            };
            // What is the same in both pictures where it is stands still,
            // whatever the motion found around it says (a thin line of an
            // overlay over moving footage).
            if v == [0, 0] && self.behind(v, 1) == 0 {
                let cost = sad_pair(a, b, at, [0; 2], [0; 2], STILL + 1);
                if cost <= STILL {
                    best = (cost, v, Shows::Both);
                    continue;
                }
            }
            let (cost, shows) = match (seen_first, seen_second) {
                // Standing still is not ruled out by the background moving
                // around it (an overlay's thin line, which the blocks
                // found moving with it): it pays what showing one picture
                // does, and must match in both.
                (Seen::Background, _) | (_, Seen::Background) if v == [0, 0] => {
                    let limit = best.0.saturating_sub(ONE_SIDED);
                    (
                        sad_pair(a, b, at, [0; 2], [0; 2], limit).saturating_add(ONE_SIDED),
                        Shows::Both,
                    )
                }
                // Nothing passes behind the background.
                (Seen::Background, _) | (_, Seen::Background) => continue,
                (Seen::Elsewhere, Seen::Elsewhere) => continue,
                (Seen::Elsewhere, seen) => (one_sided(seen), Shows::Second),
                (seen, Seen::Elsewhere) => (one_sided(seen), Shows::First),
                _ => {
                    let extra = length + self.behind(v, BACKGROUND);
                    let limit = best.0.saturating_sub(extra);
                    (
                        sad_pair(a, b, at, first, second, limit).saturating_add(extra),
                        Shows::Both,
                    )
                }
            };
            if cost < best.0 {
                best = (cost, v, shows);
            }
        }
        match best {
            (cost, _, Shows::Both) if cost > FADE => ([0; 2], Shows::Fade),
            (u32::MAX, ..) => ([0; 2], Shows::Fade),
            (_, v, shows) => (v, shows),
        }
    }

    /// What the picture `field` starts from shows at `at` for vector `v`
    /// of the moment, the picture `size` (all in [`UNIT`]s). `reversed`
    /// for a field from the second picture to the first.
    fn seen(
        &self,
        field: &Field,
        at: [i32; 2],
        size: [i32; 2],
        v: [i32; 2],
        reversed: bool,
    ) -> Seen {
        if at[0] < 0 || at[1] < 0 || at[0] >= size[0] || at[1] >= size[1] {
            return Seen::Elsewhere;
        }
        let i = field.index_at(at);
        if !field.reliable[i] {
            return Seen::Unknown;
        }
        let mut there = field.vectors[i];
        if reversed {
            there = [-there[0], -there[1]];
        }
        if l1([there[0] - v[0], there[1] - v[1]]) <= (UNIT as u32 * 3 / 2) + l1(v) / 16 {
            return Seen::Agrees;
        }
        match self.behind(there, 1) == 1 {
            true => Seen::Background,
            false => Seen::Elsewhere,
        }
    }

    /// `charge` when `v` follows the background, to within a pixel.
    fn behind(&self, v: [i32; 2], charge: u32) -> u32 {
        let near = |i: usize| (v[i] - self.background[i]).abs() <= UNIT;
        match near(0) && near(1) {
            true => charge,
            false => 0,
        }
    }

    /// The weights of the two samples for what a block shows.
    fn weights_for(&self, shows: Shows) -> (u32, u32) {
        let (wa, wb) = self.weights;
        match shows {
            Shows::Both | Shows::Fade => (wa, wb),
            Shows::First => (wa + wb, 0),
            Shows::Second => (0, wa + wb),
        }
    }

    /// How the four blocks whose centres surround the pixels from block
    /// column `c0` to `c1` and row `r0` to `r1` (`fy` sixteenths of the
    /// way down) are drawn between.
    fn quad(&self, (c0, c1): (usize, usize), (r0, r1): (usize, usize), fy: u32) -> Quad {
        let index = [
            r0 * self.cols + c0,
            r0 * self.cols + c1,
            r1 * self.cols + c0,
            r1 * self.cols + c1,
        ];
        let still = index.iter().any(|&i| self.stills[i]);
        let corners = index.map(|i| {
            let v = self.vectors[i];
            let first = self.backs[i];
            Corner {
                vector: v,
                first,
                second: [first[0] + v[0], first[1] + v[1]],
                shows: self.shows[i],
            }
        });
        let one = corners[0];
        let same = corners
            .iter()
            .all(|c| c.vector == one.vector && c.shows == one.shows);
        let alike = corners.iter().all(|c| {
            c.shows == one.shows
                && (c.vector[0] - one.vector[0]).abs() < SMOOTH
                && (c.vector[1] - one.vector[1]).abs() < SMOOTH
        });
        let kind = match (same, alike) {
            (true, _) => Kind::Same,
            (_, true) => Kind::Smooth,
            _ => Kind::Edge,
        };
        Quad {
            kind,
            still,
            corners,
            weights: self.weights_for(one.shows),
            down: [16 - fy, fy],
        }
    }

    /// Where pixel `(x, y)` takes its samples within `quad`, `fx`
    /// sixteenths of the way across it: the vector interpolated between
    /// the four blocks when they move alike and show the same, or else the
    /// one of the four whose samples agree best around the pixel.
    fn pick(&self, quad: &Quad, a: &Luma<'_>, b: &Luma<'_>, (x, y): (i32, i32), fx: u32) -> Pick {
        let here = [x * UNIT, y * UNIT];
        let at = |c: &Corner, weights: (u32, u32)| Pick {
            vector: c.vector,
            first: [here[0] + c.first[0], here[1] + c.first[1]],
            second: [here[0] + c.second[0], here[1] + c.second[1]],
            weights,
        };
        let shares = [
            (16 - fx) * quad.down[0],
            fx * quad.down[0],
            (16 - fx) * quad.down[1],
            fx * quad.down[1],
        ];
        let pick = match quad.kind {
            Kind::Same => at(&quad.corners[0], quad.weights),
            Kind::Smooth => {
                // Weights that add up to 256: a shift rounds.
                let mix = |part: fn(&Corner) -> [i32; 2], i: usize| -> i32 {
                    let sum: i32 = quad
                        .corners
                        .iter()
                        .zip(shares)
                        .map(|(c, share)| part(c)[i] * share as i32)
                        .sum();
                    (sum + 128) >> 8
                };
                let vector = [mix(|c| c.vector, 0), mix(|c| c.vector, 1)];
                let first = [mix(|c| c.first, 0), mix(|c| c.first, 1)];
                Pick {
                    vector,
                    first: [here[0] + first[0], here[1] + first[1]],
                    second: [
                        here[0] + first[0] + vector[0],
                        here[1] + first[1] + vector[1],
                    ],
                    weights: quad.weights,
                }
            }
            Kind::Edge => {
                let mut best: Option<(u32, u32, Pick)> = None;
                for (n, corner) in quad.corners.iter().enumerate() {
                    let repeated = quad.corners[..n]
                        .iter()
                        .any(|c| c.vector == corner.vector && c.shows == corner.shows);
                    if repeated {
                        continue;
                    }
                    let pick = at(corner, self.weights_for(corner.shows));
                    let error = match corner.shows {
                        Shows::Both => {
                            AROUND_PIXEL
                                .iter()
                                .map(|[dx, dy]| {
                                    let (ox, oy) = (dx * UNIT, dy * UNIT);
                                    a.sample(pick.first[0] + ox, pick.first[1] + oy).abs_diff(
                                        b.sample(pick.second[0] + ox, pick.second[1] + oy),
                                    )
                                })
                                .sum::<u32>()
                                + self.behind(pick.vector, BACKGROUND_PIXEL)
                                + 8 * length(pick.vector)
                        }
                        Shows::First | Shows::Second => 5 * ONE_SIDED_PIXEL,
                        Shows::Fade => 5 * FADE_PIXEL,
                    };
                    // The lower error, then the nearer block.
                    let share = shares[n];
                    let better =
                        best.is_none_or(|(e, w, _)| error < e || (error == e && share > w));
                    if better {
                        best = Some((error, share, pick));
                    }
                }
                best.expect("four corners").2
            }
        };
        if !quad.still {
            return pick;
        }
        if self.stands_still(a, b, here, &pick) {
            return Pick {
                vector: [0; 2],
                first: here,
                second: here,
                weights: self.weights,
            };
        }
        // Moving, one of the two samples may fall on something still in
        // front: the other picture shows what moves.
        let ((wa, wb), total) = (pick.weights, pick.weights.0 + pick.weights.1);
        if wa == 0 || wb == 0 {
            return pick;
        }
        let (first, second) = (
            a.sample(pick.first[0], pick.first[1]),
            b.sample(pick.second[0], pick.second[1]),
        );
        if first.abs_diff(second) <= MOVED_PIXEL {
            return pick;
        }
        let still_at =
            |at: [i32; 2]| a.sample(at[0], at[1]).abs_diff(b.sample(at[0], at[1])) <= STILL_PIXEL;
        match (still_at(pick.first), still_at(pick.second)) {
            (true, false) => Pick {
                weights: (0, total),
                ..pick
            },
            (false, true) => Pick {
                weights: (total, 0),
                ..pick
            },
            _ => pick,
        }
    }

    /// Whether the pixel at `here` (in [`UNIT`]s) stands still rather than
    /// moving as `pick` has it: it is the same in both pictures where it
    /// is, with two of the four pixels around it, and not what `pick`
    /// would show, to within as much (where moving content looks the same
    /// in both, either shows the same). A still line over moving footage.
    fn stands_still(&self, a: &Luma<'_>, b: &Luma<'_>, here: [i32; 2], pick: &Pick) -> bool {
        let same = |[dx, dy]: [i32; 2]| {
            let (x, y) = (here[0] + dx * UNIT, here[1] + dy * UNIT);
            a.sample(x, y).abs_diff(b.sample(x, y)) <= STILL_PIXEL
        };
        if !same([0, 0]) || AROUND_PIXEL[1..].iter().filter(|&&d| same(d)).count() < 2 {
            return false;
        }
        let there = a.sample(here[0], here[1]);
        let moved = match pick.weights {
            (0, _) => b.sample(pick.second[0], pick.second[1]),
            _ => a.sample(pick.first[0], pick.first[1]),
        };
        there.abs_diff(moved) > STILL_PIXEL
    }

    /// The stretches of row `y` (`size` pixels long, a chroma row when
    /// `chroma`) between the same four blocks, each with how they are
    /// drawn between. A chroma pixel goes by the luma pixel at its top
    /// left.
    fn spans(&self, y: u32, chroma: bool, size: usize) -> Vec<(std::ops::Range<usize>, Quad)> {
        let scale = if chroma { 2 } else { 1 };
        let (pr, fy) = pair(scale * y, self.rows);
        let quads = &self.quads[pr * (self.cols + 1)..][..self.cols + 1];
        // The centres are at 4, 12, 20, ...: the four blocks change at
        // pixels 4, 12, 20, ... of luma, 2, 6, 10, ... of chroma.
        let step = BLOCK / scale as usize;
        let mut spans: Vec<(std::ops::Range<usize>, Quad)> = Vec::new();
        for (pc, quad) in quads.iter().enumerate() {
            let from = (pc * step).saturating_sub(step / 2);
            let to = (pc * step + step / 2).min(size);
            if from >= to {
                break;
            }
            let quad = Quad {
                down: [16 - fy, fy],
                ..*quad
            };
            // Runs of the same motion are drawn in one go.
            if let Some((last, before)) = spans.last_mut()
                && quad.kind == Kind::Same
                && before.kind == Kind::Same
                && !quad.still
                && !before.still
                && before.corners[0].first == quad.corners[0].first
                && before.corners[0].second == quad.corners[0].second
                && before.weights == quad.weights
            {
                last.end = to;
                continue;
            }
            spans.push((from..to, quad));
        }
        if let Some((last, _)) = spans.last_mut() {
            last.end = size;
        }
        spans
    }

    /// Where pixel `(x, y)` takes its samples.
    fn decide(&self, a: &Luma<'_>, b: &Luma<'_>, x: u32, y: u32) -> Pick {
        let ((c0, c1, fx), (r0, r1, fy)) =
            (between_centres(x, self.cols), between_centres(y, self.rows));
        let quad = self.quad((c0, c1), (r0, r1), fy);
        self.pick(&quad, a, b, (x as i32, y as i32), fx)
    }

    /// The motion at pixel `(x, y)` of the moment, in [`UNIT`]s, as
    /// [`between`] follows it: from the first picture to the second.
    /// Needs the pictures the moment was found for, to choose at the
    /// edges of moving things.
    pub fn vector_at(&self, a: &Yuv420<'_>, b: &Yuv420<'_>, x: u32, y: u32) -> [i32; 2] {
        self.decide(&Luma::of(a, 0), &Luma::of(b, 0), x, y).vector
    }
}

/// Which two block centres, of `count` 8 apart from 4, pixel `at` lies
/// between, as the index of the gap (0 before the first centre, `count`
/// after the last), and how far toward the second it is, in sixteenths.
fn pair(at: u32, count: usize) -> (usize, u32) {
    let twice = 2 * at as i64 + 1 - BLOCK as i64;
    let side = 2 * BLOCK as i64;
    let gap = (twice.div_euclid(side) + 1).clamp(0, count as i64) as usize;
    (gap, twice.rem_euclid(side) as u32)
}

/// How many pixels of a moving block, the same in both pictures where
/// they are, make it worth looking for still ones pixel by pixel.
const STILL_PIXELS: u32 = 4;
/// Up to this difference between the two pictures where a pixel is (4,
/// in 256ths, for compression noise), at the pixel and at two of the four
/// around it, it may stand still...
const STILL_PIXEL: u32 = 4 * 256;
/// A block has such pixels where they differ by more than this from where
/// the background's motion takes them.
const MOVED_PIXEL: u32 = 12 * 256;

/// How many pixels of the block at `at` are the same in `a` and `b`
/// where they are, and so are their right and lower neighbours, but are
/// not where the background's motion `v` takes them in `b`: pixels that
/// stand still while the background moves.
fn still_pixels(a: &Luma<'_>, b: &Luma<'_>, at: (usize, usize), v: [i32; 2]) -> u32 {
    let level = (STILL_PIXEL / 256) as u8;
    let [vx, vy] = v.map(|c| round_div(c as i64, UNIT as i64) as i32);
    let pixel = |plane: &Luma<'_>, x: usize, y: usize| {
        plane.data[y.min(plane.height - 1) * plane.stride + x.min(plane.width - 1)]
    };
    let same = |x: usize, y: usize| pixel(a, x, y).abs_diff(pixel(b, x, y)) <= level;
    let mut count = 0;
    for y in at.1..at.1 + BLOCK {
        for x in at.0..at.0 + BLOCK {
            if same(x, y) && same(x + 1, y) && same(x, y + 1) {
                let moved = b.at(x as i32 + vx, y as i32 + vy);
                count += (pixel(a, x, y).abs_diff(moved) as u32 > MOVED_PIXEL / 256) as u32;
            }
        }
    }
    count
}

/// The offsets of the samples a pixel's error is measured at.
const AROUND_PIXEL: [[i32; 2]; 5] = [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]];

/// One of the four blocks around a pixel: its vector, where it takes its
/// samples relative to the pixel, and what it shows.
#[derive(Clone, Copy, Debug)]
struct Corner {
    vector: [i32; 2],
    first: [i32; 2],
    second: [i32; 2],
    shows: Shows,
}

/// How the pixels between four blocks are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// All four move and show the same: every pixel as they do.
    Same,
    /// They show the same and move within a pixel of each other: the
    /// vector interpolated.
    Smooth,
    /// Each pixel picks one of the four.
    Edge,
}

/// The four blocks whose centres surround some pixels.
#[derive(Clone, Copy, Debug)]
struct Quad {
    kind: Kind,
    /// Whether some pixels may stand still while the blocks move (see
    /// [`Moment::stands_still`]).
    still: bool,
    corners: [Corner; 4],
    /// The weights of the samples, for `Same` and `Smooth`.
    weights: (u32, u32),
    /// How much the upper and the lower pair count, in sixteenths.
    down: [u32; 2],
}

/// What one picture shows where a vector of a moment points in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// Something whose own motion there is the vector's.
    Agrees,
    /// Something whose motion there is not known well.
    Unknown,
    /// Something reliably moving otherwise (by more than a pixel and a
    /// half and a sixteenth of the vector's length), in front of what the
    /// vector follows; or nothing, outside the picture.
    Elsewhere,
    /// The background, moving otherwise: what the vector follows cannot
    /// be hidden behind it.
    Background,
}

/// Sum of absolute differences between the block of `a` at `at` moved by
/// `first` and the block of `b` at `at` moved by `second` (in
/// [`UNIT`]s, rounded to whole pixels), the nearest edge pixel outside.
/// Stops adding once it reaches `limit`.
fn sad_pair(
    a: &Luma<'_>,
    b: &Luma<'_>,
    at: (usize, usize),
    first: [i32; 2],
    second: [i32; 2],
    limit: u32,
) -> u32 {
    let whole = |v: [i32; 2]| v.map(|c| round_div(c as i64, UNIT as i64) as i32);
    let (da, db) = (whole(first), whole(second));
    let (x, y) = (at.0 as i32, at.1 as i32);
    let fits = |d: [i32; 2], plane: &Luma<'_>| {
        x + d[0] >= 0
            && y + d[1] >= 0
            && (x + d[0]) as usize + BLOCK <= plane.width
            && (y + d[1]) as usize + BLOCK <= plane.height
    };
    let mut sum = 0;
    if fits(da, a) && fits(db, b) {
        for r in 0..BLOCK as i32 {
            let row_a =
                &a.data[(y + da[1] + r) as usize * a.stride + (x + da[0]) as usize..][..BLOCK];
            let row_b =
                &b.data[(y + db[1] + r) as usize * b.stride + (x + db[0]) as usize..][..BLOCK];
            sum += row_a
                .iter()
                .zip(row_b)
                .map(|(&p, &q)| p.abs_diff(q) as u32)
                .sum::<u32>();
            if sum >= limit {
                return sum;
            }
        }
        return sum;
    }
    for r in 0..BLOCK as i32 {
        for c in 0..BLOCK as i32 {
            let p = a.at(x + da[0] + c, y + da[1] + r);
            let q = b.at(x + db[0] + c, y + db[1] + r);
            sum += p.abs_diff(q) as u32;
        }
        if sum >= limit {
            return sum;
        }
    }
    sum
}

/// Draws the moment `weights` describes between `a` and `b` into `out`,
/// following their `motion` (see the [module](super) for how): a
/// picture `a`'s size, opaque. With weight on one picture only it is that
/// picture; where nothing moves, or when `motion` is not
/// [usable](Motion::is_usable), it is exactly [`mix_pair`]'s cross-fade,
/// which is also what pictures with transparency get. `moment` holds the
/// motion found at that moment, for reuse of its buffers and for
/// [`Moment::vector_at`].
pub fn between(
    a: &Yuv420<'_>,
    b: &Yuv420<'_>,
    motion: &Motion,
    weights: (u32, u32),
    moment: &mut Moment,
    out: &mut Picture,
) {
    let (wa, wb) = weights;
    assert!(
        0 < wa + wb && wa + wb <= crate::cpu::Mix::MOST,
        "weights add up to 1 to 2¹⁶"
    );
    let fits =
        motion.forward.size() == (a.width, a.height) && (a.width, a.height) == (b.width, b.height);
    if !motion.is_usable() || !fits || a.alpha.is_some() || b.alpha.is_some() || wa == 0 || wb == 0
    {
        mix_pair(a, b, weights, out);
        return;
    }
    moment.find(a, b, motion, weights);
    let (w, h) = (a.width as usize, a.height as usize);
    let cw = w.div_ceil(2);
    (out.width, out.height) = (a.width, a.height);
    out.alpha = None;
    let (la, lb) = (Luma::of(a, 0), Luma::of(b, 0));
    let [(ua, ub), (va, vb)] = [1, 2].map(|p| (Luma::of(a, p), Luma::of(b, p)));
    let moment = &*moment;
    let mix = Mixer::new(weights);
    let [luma, u, v] = &mut out.planes;
    luma.resize(w * h, 0);
    u.resize(cw * h.div_ceil(2), 0);
    v.resize(cw * h.div_ceil(2), 0);
    let mix = &mix;
    luma.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        draw_row(
            moment,
            (&la, &lb),
            &[(&la, &lb)],
            mix,
            y as u32,
            false,
            [row],
        );
    });
    u.par_chunks_mut(cw)
        .zip(v.par_chunks_mut(cw))
        .enumerate()
        .for_each(|(y, (row_u, row_v))| {
            draw_row(
                moment,
                (&la, &lb),
                &[(&ua, &ub), (&va, &vb)],
                mix,
                y as u32,
                true,
                [row_u, row_v],
            );
        });
}

/// Draws row `y` of planes of the moment into `rows`, each from that
/// plane of the two pictures (`planes`), `lumas` being theirs to choose
/// by at edges.
fn draw_row<const N: usize>(
    moment: &Moment,
    (la, lb): (&Luma<'_>, &Luma<'_>),
    planes: &[(&Luma<'_>, &Luma<'_>); N],
    mix: &Mixer,
    y: u32,
    chroma: bool,
    mut rows: [&mut [u8]; N],
) {
    let scale = if chroma { 2 } else { 1 };
    let ly = (scale * y).min(moment.height - 1);
    let size = rows[0].len();
    for (span, quad) in moment.spans(y, chroma, size) {
        if quad.kind == Kind::Same && !quad.still {
            let corner = &quad.corners[0];
            let (first, second) = match chroma {
                true => (corner.first.map(halve), corner.second.map(halve)),
                false => (corner.first, corner.second),
            };
            for (row, &(a, b)) in rows.iter_mut().zip(planes) {
                let out = &mut row[span.clone()];
                mix.span(
                    a,
                    b,
                    (span.start, y as i32),
                    (first, second),
                    quad.weights,
                    out,
                );
            }
            continue;
        }
        for x in span {
            let lx = (scale * x as u32).min(moment.width - 1);
            let (_, _, fx) = between_centres(lx, moment.cols);
            let mut pick = moment.pick(&quad, la, lb, (lx as i32, ly as i32), fx);
            if chroma {
                // The luma pixel moves half as far in chroma pixels.
                let half = |p: [i32; 2], at: [i32; 2]| {
                    let moved = [p[0] - at[0] * UNIT, p[1] - at[1] * UNIT];
                    [
                        x as i32 * UNIT + halve(moved[0]),
                        y as i32 * UNIT + halve(moved[1]),
                    ]
                };
                let at = [lx as i32, ly as i32];
                pick.first = half(pick.first, at);
                pick.second = half(pick.second, at);
            }
            for (row, &(a, b)) in rows.iter_mut().zip(planes) {
                row[x] = mix.shade(a, b, &pick);
            }
        }
    }
}

/// The two rows of `plane` the samples of `len` pixels of row `y` from
/// column `x` take at `offset` from themselves, from the first pixel's
/// left sample, and the bilinear weights of the four pixels around each.
fn span_rows<'a>(
    plane: &Luma<'a>,
    offset: [i32; 2],
    (x, y): (usize, i32),
    len: usize,
) -> (&'a [u8], &'a [u8], [u32; 4]) {
    let (y0, y1, fy) = taps(y * UNIT + offset[1], plane.height);
    let fx = (offset[0] & 15) as u32;
    let from = (x as i32 + (offset[0] >> 4)) as usize;
    let data: &'a [u8] = plane.data;
    let upper = &data[y0 * plane.stride + from..][..len + 1];
    let lower = &data[y1 * plane.stride + from..][..len + 1];
    (
        upper,
        lower,
        [
            (16 - fx) * (16 - fy),
            fx * (16 - fy),
            (16 - fx) * fy,
            fx * fy,
        ],
    )
}

/// Half a distance in [`UNIT`]s, rounded halves up.
#[inline]
fn halve(distance: i32) -> i32 {
    (distance + 1) >> 1
}

/// Mixes two samples (each 256 times a value) by weights that add up to
/// `total`, rounded; with a shift when `total` is a power of two.
struct Mixer {
    total: u64,
    shift: Option<u32>,
}

impl Mixer {
    fn new((wa, wb): (u32, u32)) -> Self {
        let total = (wa + wb) as u64;
        Mixer {
            total,
            shift: total
                .is_power_of_two()
                .then(|| (256 * total).trailing_zeros()),
        }
    }

    #[inline]
    fn mixed(&self, first: u32, second: u32, (wa, wb): (u32, u32)) -> u8 {
        let sum = wa as u64 * first as u64 + wb as u64 * second as u64 + 128 * self.total;
        match self.shift {
            Some(shift) => (sum >> shift) as u8,
            None => (sum / (256 * self.total)) as u8,
        }
    }

    /// The value of a pick in a plane of `a` and `b`.
    #[inline]
    fn shade(&self, a: &Luma<'_>, b: &Luma<'_>, pick: &Pick) -> u8 {
        let (wa, wb) = pick.weights;
        let first = match wa {
            0 => 0,
            _ => a.sample(pick.first[0], pick.first[1]),
        };
        let second = match wb {
            0 => 0,
            _ => b.sample(pick.second[0], pick.second[1]),
        };
        self.mixed(first, second, pick.weights)
    }

    /// Draws `out`, the pixels of row `y` from column `x` on, each taking
    /// its samples at the same `offsets` from itself: the same bilinear
    /// weights for all, so a straight pass over each picture's rows where
    /// the samples are inside them.
    fn span<'a>(
        &self,
        a: &Luma<'a>,
        b: &Luma<'a>,
        (x, y): (usize, i32),
        offsets: ([i32; 2], [i32; 2]),
        weights: (u32, u32),
        out: &mut [u8],
    ) {
        let (wa, wb) = weights;
        let fits = |plane: &Luma<'_>, offset: [i32; 2], weight: u32| {
            let from = x as i32 + (offset[0] >> 4);
            weight == 0 || (from >= 0 && from as usize + out.len() < plane.width)
        };
        let (shift, u32_sums) = (self.shift, self.total <= 1 << 15);
        if !(fits(a, offsets.0, wa) && fits(b, offsets.1, wb) && shift.is_some() && u32_sums) {
            for (i, value) in out.iter_mut().enumerate() {
                let at = (x + i) as i32 * UNIT;
                let pick = Pick {
                    vector: [0; 2],
                    first: [at + offsets.0[0], y * UNIT + offsets.0[1]],
                    second: [at + offsets.1[0], y * UNIT + offsets.1[1]],
                    weights,
                };
                *value = self.shade(a, b, &pick);
            }
            return;
        }
        let shift = shift.expect("checked");
        let half = 128 * self.total as u32;
        let len = out.len();
        let rows = |plane: &Luma<'a>, offset: [i32; 2]| span_rows(plane, offset, (x, y), len);
        match (wa, wb) {
            (_, 0) | (0, _) => {
                let (plane, offset) = if wb == 0 {
                    (a, offsets.0)
                } else {
                    (b, offsets.1)
                };
                let (upper, lower, k) = rows(plane, offset);
                for (i, value) in out.iter_mut().enumerate() {
                    let sample = upper[i] as u32 * k[0]
                        + upper[i + 1] as u32 * k[1]
                        + lower[i] as u32 * k[2]
                        + lower[i + 1] as u32 * k[3];
                    *value = ((sample + 128) >> 8) as u8;
                }
            }
            _ => {
                let (ua, la, ka) = rows(a, offsets.0);
                let (ub, lb, kb) = rows(b, offsets.1);
                for (i, value) in out.iter_mut().enumerate() {
                    let first = ua[i] as u32 * ka[0]
                        + ua[i + 1] as u32 * ka[1]
                        + la[i] as u32 * ka[2]
                        + la[i + 1] as u32 * ka[3];
                    let second = ub[i] as u32 * kb[0]
                        + ub[i + 1] as u32 * kb[1]
                        + lb[i] as u32 * kb[2]
                        + lb[i + 1] as u32 * kb[3];
                    *value = ((wa * first + wb * second + half) >> shift) as u8;
                }
            }
        }
    }
}
