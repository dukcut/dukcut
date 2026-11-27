//! Motion between two pictures, and the pictures in between: what a clip
//! with `frames: flow` shows between two source frames.
//!
//! [`Motion::estimate`] finds where each 8×8 block of the first picture
//! went in the second ([`Motion::forward`]) and where each block of the
//! second came from in the first ([`Motion::backward`]), by block matching
//! on luma pyramids, coarse to fine (see `search`); each direction is then
//! offered what the other found. Vectors both directions agree on, that
//! match well, of blocks with detail enough to be matched, are reliable.
//! When too few are, the two pictures are taken to be unrelated (a cut in
//! the source) and nothing is moved. The motion most reliable blocks share
//! is the background's.
//!
//! [`between`] draws a moment between the two. [`Moment::find`] first
//! gives each block of the moment a vector: each reliable block of either
//! picture lands where it is at that moment and offers its vector there;
//! with no motion and the block's own vectors in both directions, each is
//! judged by how alike the two pictures are where it points. A vector that
//! lands, in one picture, on something reliably moving another way is
//! taken to point at what covers it there, and only the other picture is
//! shown; nothing passes behind the background. Where both pictures
//! disagree, or where nothing matches, the two are cross-faded where they
//! are, as `blend` does. Where something matches in both pictures as well
//! as the background does, the thing is taken to be in front. Each pixel
//! then takes its vector bilinearly from the four blocks around it, or,
//! where they move differently (the edge of a moving thing), the one of
//! the four whose two samples agree best. Near pixels that are the same in
//! both pictures while the background moves (a still overlay), each pixel
//! may stand still, and a sample that falls on such a pixel is left out.
//! Both pictures are sampled bilinearly along the vector and mixed by how
//! close the moment is to each.
//!
//! [`smear`] blurs a picture along that motion, as a shutter open while
//! it moves would (see `smear`).
//!
//! All arithmetic is integer and every choice keeps the first of equals in
//! a fixed order. Rows are worked on in parallel, each from what the step
//! before made, so the result is the same on every machine and with any
//! number of threads, and depends only on the two pictures and the moment.

mod pyramid;
mod search;
mod smear;
mod tween;

pub use pyramid::{Plane, Pyramid};
pub use search::estimate;
pub use smear::{Along, MOST_TAPS, smear};
pub use tween::{Moment, Shows, between};

use crate::Yuv420;

/// Changes whenever what [`between`] draws for the same pictures changes,
/// so pictures cached under an older version are not reused.
pub const VERSION: u32 = 1;
/// Changes whenever what [`smear`] draws from the same pictures and motion
/// changes.
pub const SMEAR_VERSION: u32 = 1;
/// Units of a vector per pixel: vectors are in sixteenths of a pixel, and
/// those of a [`Field`] are a quarter pixel apart.
pub const UNIT: i32 = 16;
/// The side of the square blocks vectors are found for, in pixels.
pub const BLOCK: usize = 8;

/// How much worse than a perfect match, in the sum of absolute
/// differences of a block (a mean of 20 a pixel), a vector may match and
/// still count as reliable.
const RELIABLE_COST: u32 = 20 * (BLOCK * BLOCK) as u32;
/// Under this much detail (a mean difference of 3 between neighbouring
/// pixels) a block matches anywhere alike, and its vector tells nothing.
const DETAIL: u32 = 3 * 2 * (BLOCK * BLOCK) as u32;
/// Under this share of reliable blocks among those with detail, in
/// either direction, the two pictures are taken to be unrelated.
const RELATED: (usize, usize) = (1, 4);

/// The sum of the absolute values of a vector's components.
#[inline]
pub(crate) fn l1(v: [i32; 2]) -> u32 {
    v[0].unsigned_abs() + v[1].unsigned_abs()
}

/// `n / d` rounded to the nearest integer, halves up; `d` positive.
#[inline]
pub(crate) fn round_div(n: i64, d: i64) -> i64 {
    (2 * n + d).div_euclid(2 * d)
}

/// Where each block of one picture is in another: one vector per 8×8
/// block, in [`UNIT`]s, from the block in the first picture to where its
/// content is in the second.
///
/// Blocks are [`BLOCK`] pixels apart from the top left; the last column
/// and row are moved in to lie inside the picture when its size is not a
/// multiple of 8. A block's vector applies at its centre
/// ([`Field::centre`]); [`Field::at`] interpolates between centres.
#[derive(Clone, Debug, Default)]
pub struct Field {
    width: u32,
    height: u32,
    cols: usize,
    rows: usize,
    vectors: Vec<[i32; 2]>,
    costs: Vec<u32>,
    /// How much detail each block has: the sum of the differences between
    /// neighbouring pixels in it.
    details: Vec<u32>,
    reliable: Vec<bool>,
}

impl Field {
    /// The size of the picture it describes.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Columns and rows of blocks; none when the picture is smaller than a
    /// block.
    pub fn grid(&self) -> (usize, usize) {
        (self.cols, self.rows)
    }

    /// The vector of the block at `(col, row)`, in [`UNIT`]s.
    pub fn vector(&self, col: usize, row: usize) -> [i32; 2] {
        self.vectors[row * self.cols + col]
    }

    /// The sum of absolute differences of luma between the block at
    /// `(col, row)` and where its vector points: 0 for a perfect match, at
    /// most 255 × 64.
    pub fn cost(&self, col: usize, row: usize) -> u32 {
        self.costs[row * self.cols + col]
    }

    /// Whether the block at `(col, row)` has detail enough to be matched,
    /// its vector matches well and the other direction agrees with it
    /// (set by [`check`]).
    pub fn is_reliable(&self, col: usize, row: usize) -> bool {
        self.reliable[row * self.cols + col]
    }

    /// The centre of the block at `(col, row)`, in [`UNIT`]s.
    pub fn centre(&self, col: usize, row: usize) -> [i32; 2] {
        let half = (BLOCK / 2) as i32;
        [
            (search::origin(col, self.width as usize) as i32 + half) * UNIT,
            (search::origin(row, self.height as usize) as i32 + half) * UNIT,
        ]
    }

    /// The index of the block whose square holds `at` (in [`UNIT`]s), the
    /// nearest one outside the grid.
    pub(crate) fn index_at(&self, at: [i32; 2]) -> usize {
        let side = BLOCK as i32 * UNIT;
        let col = at[0].div_euclid(side).clamp(0, self.cols as i32 - 1) as usize;
        let row = at[1].div_euclid(side).clamp(0, self.rows as i32 - 1) as usize;
        row * self.cols + col
    }

    /// The motion at pixel `(x, y)`, in [`UNIT`]s: bilinear between the
    /// vectors of the four blocks whose centres surround it.
    pub fn at(&self, x: u32, y: u32) -> [i32; 2] {
        let ((c0, c1, fx), (r0, r1, fy)) =
            (between_centres(x, self.cols), between_centres(y, self.rows));
        let corner = |c: usize, r: usize, w: u32| {
            let v = self.vectors[r * self.cols + c];
            [v[0] as i64 * w as i64, v[1] as i64 * w as i64]
        };
        let parts = [
            corner(c0, r0, (16 - fx) * (16 - fy)),
            corner(c1, r0, fx * (16 - fy)),
            corner(c0, r1, (16 - fx) * fy),
            corner(c1, r1, fx * fy),
        ];
        std::array::from_fn(|i| round_div(parts.iter().map(|p| p[i]).sum(), 256) as i32)
    }
}

/// The two blocks along a side of `count` blocks whose centres (8 apart,
/// the first at 4) are either side of pixel `at`'s centre, and how far
/// toward the second it is, in sixteenths.
#[inline]
pub(crate) fn between_centres(at: u32, count: usize) -> (usize, usize, u32) {
    let side = 2 * BLOCK as i64;
    let twice = 2 * at as i64 + 1 - BLOCK as i64;
    let first = twice.div_euclid(side);
    let toward = twice.rem_euclid(side) as u32;
    let last = count as i64 - 1;
    (
        first.clamp(0, last) as usize,
        (first + 1).clamp(0, last) as usize,
        toward,
    )
}

/// Marks the vectors of each field that the other direction agrees with
/// (following one there and back comes within a pixel and an eighth of
/// its length of where it started), that match well and whose blocks have
/// detail.
pub fn check(forward: &mut Field, backward: &mut Field) {
    let ahead = agreement(forward, backward);
    let behind = agreement(backward, forward);
    forward.reliable = ahead;
    backward.reliable = behind;
}

fn agreement(field: &Field, other: &Field) -> Vec<bool> {
    if other.cols == 0 || other.size() != field.size() {
        return vec![false; field.vectors.len()];
    }
    (0..field.rows)
        .flat_map(|row| (0..field.cols).map(move |col| (col, row)))
        .map(|(col, row)| {
            let i = row * field.cols + col;
            let v = field.vectors[i];
            let centre = field.centre(col, row);
            let back = other.vectors[other.index_at([centre[0] + v[0], centre[1] + v[1]])];
            let error = l1([v[0] + back[0], v[1] + back[1]]);
            error <= UNIT as u32 + l1(v) / 8
                && field.costs[i] <= RELIABLE_COST
                && field.details[i] >= DETAIL
        })
        .collect()
}

/// The vector, rounded to a whole pixel, that most reliable blocks of
/// `field` have; of equals, the one first in order. No motion when no
/// block is reliable.
fn most_common(field: &Field) -> [i32; 2] {
    let mut rounded: Vec<[i32; 2]> = field
        .vectors
        .iter()
        .zip(&field.reliable)
        .filter(|(_, reliable)| **reliable)
        .map(|(v, _)| v.map(|c| round_div(c as i64, UNIT as i64) as i32 * UNIT))
        .collect();
    rounded.sort_unstable();
    let mut best = ([0, 0], 0);
    for run in rounded.chunk_by(|a, b| a == b) {
        if run.len() > best.1 {
            best = (run[0], run.len());
        }
    }
    best.0
}

/// The motion between two pictures in both directions, and the buffers to
/// find it with, kept from one pair to the next.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// Where each block of the first picture is in the second.
    pub forward: Field,
    /// Where each block of the second picture is in the first.
    pub backward: Field,
    usable: bool,
    background: [i32; 2],
    pyramids: [Pyramid; 2],
}

impl Motion {
    /// Finds the motion from `a` to `b` and back. It is not
    /// [usable](Self::is_usable) when the pictures differ in size, are
    /// smaller than two blocks either way, either has transparency, or
    /// they look unrelated.
    pub fn estimate(&mut self, a: &Yuv420<'_>, b: &Yuv420<'_>) {
        let small = (BLOCK * 2) as u32;
        self.usable = a.width == b.width
            && a.height == b.height
            && a.width >= small
            && a.height >= small
            && a.alpha.is_none()
            && b.alpha.is_none();
        if !self.usable {
            for field in [&mut self.forward, &mut self.backward] {
                *field = Field {
                    width: a.width,
                    height: a.height,
                    ..Field::default()
                };
            }
            return;
        }
        let [first, second] = &mut self.pyramids;
        first.build(a);
        second.build(b);
        estimate(first, second, &mut self.forward);
        estimate(second, first, &mut self.backward);
        let forward = search::exchange(first, second, &self.forward, &self.backward);
        self.backward = search::exchange(second, first, &self.backward, &self.forward);
        self.forward = forward;
        check(&mut self.forward, &mut self.backward);
        let related = |field: &Field| {
            let reliable = field.reliable.iter().filter(|&&r| r).count();
            let detailed = field.details.iter().filter(|&&d| d >= DETAIL).count();
            reliable > 0 && reliable * RELATED.1 >= detailed * RELATED.0
        };
        self.usable = related(&self.forward) && related(&self.backward);
        self.background = most_common(&self.forward);
    }

    /// The motion most reliable blocks share, to a whole pixel, in
    /// [`UNIT`]s: taken to be the background's, in front of which
    /// anything moving otherwise passes.
    pub fn background(&self) -> [i32; 2] {
        self.background
    }

    /// Whether moments between the two pictures can follow their motion;
    /// when not, [`between`] cross-fades them.
    pub fn is_usable(&self) -> bool {
        self.usable
    }
}

#[cfg(test)]
mod tests;
