//! Block matching, coarse to fine: where each block of one picture is in
//! the other.
//!
//! At each level of the pyramids, from the smallest, every 8×8 block
//! tries the vectors its level above found for it and for its
//! neighbours (doubled), no motion, and every whole-pixel vector within a
//! few pixels of no motion; then steps to whichever neighbouring vector
//! matches better until none does. A second pass offers each block its
//! neighbours' vectors, and a third replaces a vector by the vector median
//! of its 3×3 neighbourhood where that matches almost as well, which
//! removes lone wrong vectors without dragging one motion over another.
//! The cost of a vector is the sum of absolute differences over the block
//! plus a small, capped charge for straying from what the level above
//! found, so flat areas follow their surroundings; no motion is never
//! charged. At full size the vector is then
//! refined to a quarter pixel by fitting a V to the costs either side and
//! keeping the result only when a bilinear match confirms it.
//!
//! Every cost is an integer and every choice keeps the first of equal
//! costs in a fixed order; each pass reads only the pass before it, so
//! rows can be worked on in parallel without changing the result.

use rayon::prelude::*;

use super::pyramid::{Plane, Pyramid};
use super::{BLOCK, Field, UNIT, l1, round_div};

/// What one pixel of distance from the predicted vector costs, in the sum
/// of absolute differences of a block, and the most it can cost (a mean
/// difference of 2 a pixel): enough to settle flat areas, too little to
/// keep a wrong prediction against a clearly better match.
const LAMBDA: u32 = 8;
const MOST_CHARGE: u32 = 2 * (BLOCK * BLOCK) as u32;
/// Steps toward a better neighbouring vector before giving up.
const STEPS: usize = 12;
/// Up to this sum of absolute differences (a mean of 2 a pixel) a block
/// that matches where it is stands still, whatever moves around it.
const STILL: u32 = 2 * (BLOCK * BLOCK) as u32;
/// How much worse than its own vector the neighbourhood's median may
/// match a block and still replace it: a quarter worse, and 16. A block
/// that matches perfectly keeps its vector.
fn slack(cost: u32) -> u32 {
    cost / 4 + 16
}

/// The eight neighbouring offsets, in a fixed order.
const AROUND: [[i32; 2]; 8] = [
    [-1, -1],
    [0, -1],
    [1, -1],
    [-1, 0],
    [1, 0],
    [-1, 1],
    [0, 1],
    [1, 1],
];

/// Where block `index` starts along a side of `size` pixels: blocks are
/// `BLOCK` apart, and the last one is moved in to lie inside.
pub(super) fn origin(index: usize, size: usize) -> usize {
    (index * BLOCK).min(size.saturating_sub(BLOCK))
}

/// Whole-pixel vectors of one level, one per block.
struct Grid {
    cols: usize,
    rows: usize,
    vectors: Vec<[i32; 2]>,
}

impl Grid {
    fn at(&self, col: i64, row: i64) -> [i32; 2] {
        let col = col.clamp(0, self.cols as i64 - 1) as usize;
        let row = row.clamp(0, self.rows as i64 - 1) as usize;
        self.vectors[row * self.cols + col]
    }
}

/// Sum of absolute differences between the block of `a` at `(x, y)` and
/// the block of `b` displaced from it by `v` whole pixels, the nearest
/// edge pixel outside `b`. Stops adding once it reaches `limit`.
fn sad(a: &Plane, b: &Plane, (x, y): (usize, usize), v: [i32; 2], limit: u32) -> u32 {
    let (bx, by) = (x as i32 + v[0], y as i32 + v[1]);
    let mut sum = 0;
    let inside =
        bx >= 0 && by >= 0 && bx as usize + BLOCK <= b.width && by as usize + BLOCK <= b.height;
    for r in 0..BLOCK {
        let row_a = &a.data[(y + r) * a.width + x..][..BLOCK];
        match inside {
            true => {
                let row_b = &b.data[(by as usize + r) * b.width + bx as usize..][..BLOCK];
                sum += row_a
                    .iter()
                    .zip(row_b)
                    .map(|(&p, &q)| p.abs_diff(q) as u32)
                    .sum::<u32>();
            }
            false => {
                for (c, &p) in row_a.iter().enumerate() {
                    sum += p.abs_diff(b.at(bx + c as i32, by + r as i32)) as u32;
                }
            }
        }
        if sum >= limit {
            return sum;
        }
    }
    sum
}

/// [`sad`] for a vector `v` in sixteenths of a pixel, `b` sampled
/// bilinearly, in 256ths of a level.
fn sad_fine(a: &Plane, b: &Plane, (x, y): (usize, usize), v: [i32; 2]) -> u32 {
    let view = b.view();
    let mut sum = 0;
    for r in 0..BLOCK {
        for c in 0..BLOCK {
            let p = a.data[(y + r) * a.width + x + c] as i32 * 256;
            let q = view.sample((x + c) as i32 * UNIT + v[0], (y + r) as i32 * UNIT + v[1]) as i32;
            sum += p.abs_diff(q);
        }
    }
    sum
}

/// One block being matched, with the vector predicted for it.
struct Block<'a> {
    a: &'a Plane,
    b: &'a Plane,
    at: (usize, usize),
    predicted: [i32; 2],
}

impl Block<'_> {
    fn new<'a>(
        a: &'a Plane,
        b: &'a Plane,
        parent: Option<&Grid>,
        col: usize,
        row: usize,
    ) -> Block<'a> {
        let predicted = parent.map_or([0, 0], |parent| {
            let [x, y] = parent.at(col as i64 / 2, row as i64 / 2);
            [2 * x, 2 * y]
        });
        Block {
            a,
            b,
            at: (origin(col, a.width), origin(row, a.height)),
            predicted,
        }
    }

    /// The cost of `v`, or something at least `limit` once it is clear it
    /// is no less.
    fn cost(&self, v: [i32; 2], limit: u32) -> u32 {
        // Standing still costs nothing, so a still overlay over moving
        // footage stays still even where a repeating pattern in it would
        // match the motion around it as well.
        let charge = match v {
            [0, 0] => 0,
            _ => {
                let distance = l1([v[0] - self.predicted[0], v[1] - self.predicted[1]]);
                (LAMBDA * distance).min(MOST_CHARGE)
            }
        };
        if charge >= limit {
            return charge;
        }
        charge + sad(self.a, self.b, self.at, v, limit - charge)
    }
}

/// The best vector tried so far and its cost.
struct Best<'b, 'a> {
    block: &'b Block<'a>,
    vector: [i32; 2],
    cost: u32,
}

impl<'b, 'a> Best<'b, 'a> {
    fn new(block: &'b Block<'a>) -> Self {
        Best {
            block,
            vector: [0, 0],
            cost: u32::MAX,
        }
    }

    fn starting(block: &'b Block<'a>, vector: [i32; 2]) -> Self {
        let cost = block.cost(vector, u32::MAX);
        Best {
            block,
            vector,
            cost,
        }
    }

    fn try_vector(&mut self, v: [i32; 2]) {
        let cost = self.block.cost(v, self.cost);
        if cost < self.cost {
            (self.vector, self.cost) = (v, cost);
        }
    }

    /// Steps to the best of the eight neighbouring vectors while one is
    /// better.
    fn descend(&mut self) {
        for _ in 0..STEPS {
            let (centre, before) = (self.vector, self.cost);
            for [dx, dy] in AROUND {
                self.try_vector([centre[0] + dx, centre[1] + dy]);
            }
            if self.cost == before {
                break;
            }
        }
    }
}

/// The first guess for a block: the candidates, a search around no
/// motion, and descent from the best of them.
fn first(
    block: &Block<'_>,
    parent: Option<&Grid>,
    (col, row): (usize, usize),
    (range, sparse): (i32, i32),
) -> [i32; 2] {
    let mut best = Best::new(block);
    best.try_vector([0, 0]);
    best.try_vector(block.predicted);
    if let Some(parent) = parent {
        let (pc, pr) = (col as i64 / 2, row as i64 / 2);
        for [dx, dy] in AROUND {
            let [x, y] = parent.at(pc + dx as i64, pr + dy as i64);
            best.try_vector([2 * x, 2 * y]);
        }
    }
    for dy in -range..=range {
        for dx in -range..=range {
            best.try_vector([dx, dy]);
        }
    }
    // Every other vector further out.
    for dy in (-sparse..=sparse).step_by(2) {
        for dx in (-sparse..=sparse).step_by(2) {
            if dx.abs() > range || dy.abs() > range {
                best.try_vector([dx, dy]);
            }
        }
    }
    best.descend();
    best.vector
}

/// The vector of the 3×3 neighbourhood at the least total distance from
/// the others, the first of equals (the block's own comes first).
fn median(grid: &Grid, col: usize, row: usize) -> [i32; 2] {
    let (c, r) = (col as i64, row as i64);
    let mut around = [[0; 2]; 9];
    around[0] = grid.at(c, r);
    for (slot, [dx, dy]) in around[1..].iter_mut().zip(AROUND) {
        *slot = grid.at(c + dx as i64, r + dy as i64);
    }
    let distance =
        |v: [i32; 2]| -> u32 { around.iter().map(|w| l1([v[0] - w[0], v[1] - w[1]])).sum() };
    let mut best = (around[0], distance(around[0]));
    for &v in &around[1..] {
        let d = distance(v);
        if d < best.1 {
            best = (v, d);
        }
    }
    best.0
}

/// Fills a grid's vectors row by row, each row in parallel.
fn by_rows(cols: usize, rows: usize, find: impl Fn(usize, usize) -> [i32; 2] + Sync) -> Grid {
    let mut vectors = vec![[0; 2]; cols * rows];
    vectors
        .par_chunks_mut(cols)
        .enumerate()
        .for_each(|(row, out)| {
            for (col, v) in out.iter_mut().enumerate() {
                *v = find(col, row);
            }
        });
    Grid {
        cols,
        rows,
        vectors,
    }
}

/// The vectors of one level, from the level above.
fn level(a: &Plane, b: &Plane, parent: Option<&Grid>, range: (i32, i32)) -> Grid {
    let (cols, rows) = (a.width.div_ceil(BLOCK), a.height.div_ceil(BLOCK));
    let guessed = by_rows(cols, rows, |col, row| {
        let block = Block::new(a, b, parent, col, row);
        first(&block, parent, (col, row), range)
    });
    let spread = by_rows(cols, rows, |col, row| {
        let block = Block::new(a, b, parent, col, row);
        let mut best = Best::starting(&block, guessed.vectors[row * cols + col]);
        for [dx, dy] in AROUND {
            best.try_vector(guessed.at(col as i64 + dx as i64, row as i64 + dy as i64));
        }
        best.vector
    });
    by_rows(cols, rows, |col, row| {
        let own = spread.vectors[row * cols + col];
        let middle = median(&spread, col, row);
        if middle == own {
            return own;
        }
        let block = Block::new(a, b, parent, col, row);
        let cost = block.cost(own, u32::MAX);
        // Something that stands still keeps standing still.
        if own == [0, 0] && cost <= STILL {
            return own;
        }
        let most = cost.saturating_add(slack(cost));
        match block.cost(middle, most.saturating_add(1)) <= most {
            true => middle,
            false => own,
        }
    })
}

/// How far, in quarters of a pixel, the bottom of a V through the costs
/// one pixel before, at and one pixel after a minimum lies from it.
fn fit(before: u32, at: u32, after: u32) -> i32 {
    if before < at || after < at {
        return 0;
    }
    let slope = before.max(after) - at;
    if slope == 0 {
        return 0;
    }
    round_div(2 * (before as i64 - after as i64), slope as i64).clamp(-2, 2) as i32
}

/// Estimates where each 8×8 block of `from` is in `to`, into `field`.
/// Both pyramids must be of pictures of one size; the vectors are in
/// [`UNIT`]s, a quarter of a pixel apart. Nothing is marked reliable
/// until [`check`](super::check) compares the two directions.
pub fn estimate(from: &Pyramid, to: &Pyramid, field: &mut Field) {
    let base = &from.levels[0];
    field.width = base.width as u32;
    field.height = base.height as u32;
    field.vectors.clear();
    field.costs.clear();
    field.details.clear();
    field.reliable.clear();
    if base.width < BLOCK || base.height < BLOCK || to.levels.len() != from.levels.len() {
        (field.cols, field.rows) = (0, 0);
        return;
    }
    let top = from.levels.len() - 1;
    let mut grid: Option<Grid> = None;
    for n in (0..=top).rev() {
        // Every vector up to the first, every other one up to the second.
        let range = match n {
            0 => (0, 0),
            1 => (4, 0),
            2 => (8, 16),
            _ => (16, 0),
        };
        grid = Some(level(&from.levels[n], &to.levels[n], grid.as_ref(), range));
    }
    let grid = grid.expect("one level at least");
    let b = &to.levels[0];
    (field.cols, field.rows) = (grid.cols, grid.rows);
    let mut refined = vec![([0; 2], 0); grid.cols * grid.rows];
    refined
        .par_chunks_mut(grid.cols)
        .enumerate()
        .for_each(|(row, out)| {
            for (col, slot) in out.iter_mut().enumerate() {
                let v = grid.vectors[row * grid.cols + col];
                let at = (origin(col, base.width), origin(row, base.height));
                *slot = subpixel(base, b, at, v);
            }
        });
    field.vectors.extend(refined.iter().map(|(v, _)| *v));
    field.costs.extend(refined.iter().map(|(_, cost)| *cost));
    field.details.clear();
    field.details.extend((0..grid.rows).flat_map(|row| {
        (0..grid.cols)
            .map(move |col| detail(base, (origin(col, base.width), origin(row, base.height))))
    }));
    field.reliable.resize(refined.len(), false);
}

/// The detail of the block of `a` at `at`: the sum of the differences
/// between each pixel and the next one right and down.
fn detail(a: &Plane, (x, y): (usize, usize)) -> u32 {
    let mut sum = 0;
    for r in 0..BLOCK {
        let row = &a.data[(y + r) * a.width..][..a.width];
        let below = &a.data[(y + r + 1).min(a.height - 1) * a.width..][..a.width];
        for c in x..x + BLOCK {
            let right = row[(c + 1).min(a.width - 1)];
            sum += row[c].abs_diff(right) as u32 + row[c].abs_diff(below[c]) as u32;
        }
    }
    sum
}

/// The whole-pixel vector `v` of the block at `at`, refined to a quarter
/// pixel, in [`UNIT`]s, with the sum of absolute differences there.
fn subpixel(a: &Plane, b: &Plane, at: (usize, usize), v: [i32; 2]) -> ([i32; 2], u32) {
    let cost = |v: [i32; 2]| sad(a, b, at, v, u32::MAX);
    let here = cost(v);
    let whole = [v[0] * UNIT, v[1] * UNIT];
    if here == 0 {
        return (whole, 0);
    }
    let x = fit(cost([v[0] - 1, v[1]]), here, cost([v[0] + 1, v[1]]));
    let y = fit(cost([v[0], v[1] - 1]), here, cost([v[0], v[1] + 1]));
    if x == 0 && y == 0 {
        return (whole, here);
    }
    let quarter = UNIT / 4;
    let fine = [whole[0] + x * quarter, whole[1] + y * quarter];
    let fine_cost = sad_fine(a, b, at, fine);
    match fine_cost < here * 256 {
        true => (fine, (fine_cost + 128) / 256),
        false => (whole, here),
    }
}

/// Offers each block of `field` (from `from` to `to`) the reversed
/// vector of every block of `other` (from `to` to `from`) that lands on
/// it, and keeps the one that matches best: what one direction found, the
/// other may have missed.
pub fn exchange(from: &Pyramid, to: &Pyramid, field: &Field, other: &Field) -> Field {
    let (cols, rows) = field.grid();
    if cols == 0 || other.grid() != (cols, rows) {
        return field.clone();
    }
    let count = cols * rows;
    let mut landings: Vec<(usize, [i32; 2])> = Vec::with_capacity(count);
    for row in 0..rows {
        for col in 0..cols {
            let v = other.vector(col, row);
            let centre = other.centre(col, row);
            let block = field.index_at([centre[0] + v[0], centre[1] + v[1]]);
            landings.push((block, [-v[0], -v[1]]));
        }
    }
    // By block, in the order found.
    let mut starts = vec![0usize; count + 1];
    for &(block, _) in &landings {
        starts[block + 1] += 1;
    }
    for i in 0..count {
        starts[i + 1] += starts[i];
    }
    let mut next = starts[..count].to_vec();
    let mut offered = vec![[0; 2]; landings.len()];
    for &(block, v) in &landings {
        offered[next[block]] = v;
        next[block] += 1;
    }
    let (a, b) = (&from.levels[0], &to.levels[0]);
    let mut chosen = vec![([0; 2], 0); count];
    chosen
        .par_chunks_mut(cols)
        .enumerate()
        .for_each(|(row, out)| {
            for (col, slot) in out.iter_mut().enumerate() {
                let i = row * cols + col;
                let at = (origin(col, a.width), origin(row, a.height));
                let mut best = (field.vectors[i], field.costs[i]);
                let mut tried: Vec<[i32; 2]> = Vec::new();
                for &v in &offered[starts[i]..starts[i + 1]] {
                    let whole = v.map(|c| round_div(c as i64, UNIT as i64) as i32);
                    if tried.contains(&whole) {
                        continue;
                    }
                    tried.push(whole);
                    if sad(a, b, at, whole, best.1) < best.1 {
                        let refined = subpixel(a, b, at, whole);
                        if refined.1 < best.1 {
                            best = refined;
                        }
                    }
                }
                *slot = best;
            }
        });
    let mut out = field.clone();
    out.details.clone_from(&field.details);
    out.vectors = chosen.iter().map(|(v, _)| *v).collect();
    out.costs = chosen.iter().map(|(_, cost)| *cost).collect();
    out
}
