//! Following a patch of picture from frame to frame by matching it.
//!
//! The patch is the square around the point on the frame it was given on,
//! and stays that one patch: every frame is matched against it, not
//! against the frame before, so the track does not drift, and a patch
//! that changes its look (turns, grows, is covered) stops matching and is
//! reported lost. Each frame is searched around where the point was going
//! (where it was, plus how far it moved on the frame before): every place
//! within [`reach`] with a quarter of the patch's pixels (every other one
//! each way), then the places around the best of those with all of it. Brightness is
//! compared about each square's own mean, so a change of light does not
//! lose it. A parabola through the match and its neighbours places it
//! between pixels.

use anyhow::{Result, bail};
use dukcut_render::flow::Plane;

/// Under this likeness to the patch (1 the same, 0 nothing alike) the
/// point is lost.
const LEAST_LIKE: f64 = 0.5;
/// Under this mean difference from its own mean, a patch has no detail
/// to be matched by.
const LEAST_DETAIL: f64 = 3.0;

/// Where the point was found on each frame (in pixels of the planes,
/// `0` the middle of the first) with its likeness, and why it was lost
/// before the first frame found and after the last.
pub(super) struct Found {
    pub found: Vec<Option<([f64; 2], f64)>>,
    pub lost: [Option<String>; 2],
}

/// How far from where it was going a point is searched for on the next
/// frame, in pixels of a plane `height` high.
fn reach(height: usize) -> i32 {
    (height as i32 / 12).max(6)
}

/// The patch, its pixels and the sum of their distances from their mean.
struct Patch {
    radius: i32,
    pixels: Vec<u8>,
}

impl Patch {
    fn side(&self) -> i32 {
        2 * self.radius + 1
    }

    /// How unlike the square of `plane` centred on `(x, y)` is, every
    /// `step`th pixel: the sum of the differences about each one's mean.
    /// `None` when the square is not all inside the plane.
    fn unlike(&self, plane: &Plane, (x, y): (i32, i32), step: usize) -> Option<(u64, u64)> {
        let r = self.radius;
        if x - r < 0 || y - r < 0 || x + r >= plane.width as i32 || y + r >= plane.height as i32 {
            return None;
        }
        let side = self.side() as usize;
        let (mut sum_a, mut sum_b, mut n) = (0i64, 0i64, 0i64);
        for row in (0..side).step_by(step) {
            let at = (y - r) as usize + row;
            let line = &plane.data[at * plane.width + (x - r) as usize..][..side];
            let mine = &self.pixels[row * side..][..side];
            for col in (0..side).step_by(step) {
                sum_a += line[col] as i64;
                sum_b += mine[col] as i64;
                n += 1;
            }
        }
        // Means in 256ths.
        let (mean_a, mean_b) = (sum_a * 256 / n, sum_b * 256 / n);
        let (mut cost, mut detail) = (0u64, 0u64);
        for row in (0..side).step_by(step) {
            let at = (y - r) as usize + row;
            let line = &plane.data[at * plane.width + (x - r) as usize..][..side];
            let mine = &self.pixels[row * side..][..side];
            for col in (0..side).step_by(step) {
                let a = line[col] as i64 * 256 - mean_a;
                let b = mine[col] as i64 * 256 - mean_b;
                cost += (a - b).unsigned_abs();
                detail += b.unsigned_abs();
            }
        }
        Some((cost, detail))
    }
}

/// The patch `radius` pixels each way around `point` of `plane`, or why it
/// cannot be followed.
pub(super) fn check(plane: &Plane, point: [f64; 2], radius: usize) -> Result<()> {
    take(plane, point, radius).map(|_| ())
}

fn take(plane: &Plane, point: [f64; 2], radius: usize) -> Result<Patch> {
    let radius = radius.min((plane.width.min(plane.height) - 1) / 2) as i32;
    let centre = (point[0].round() as i32, point[1].round() as i32);
    let side = (2 * radius + 1) as usize;
    let r = radius;
    if centre.0 - r < 0
        || centre.1 - r < 0
        || centre.0 + r >= plane.width as i32
        || centre.1 + r >= plane.height as i32
    {
        bail!(
            "the point is too near the edge of the picture to follow: the patch around it would not fit"
        );
    }
    let mut pixels = Vec::with_capacity(side * side);
    for row in 0..side {
        let at = (centre.1 - r) as usize + row;
        pixels.extend_from_slice(&plane.data[at * plane.width + (centre.0 - r) as usize..][..side]);
    }
    let patch = Patch { radius, pixels };
    let (_, detail) = patch.unlike(plane, centre, 1).expect("inside");
    if (detail as f64 / 256.0) / ((side * side) as f64) < LEAST_DETAIL {
        bail!(
            "the point has no detail to follow (an even surface): pick a point on an edge, a corner or texture"
        );
    }
    Ok(patch)
}

/// Follows the point at `point` (pixels of the planes) of `planes[start]`
/// with a patch `radius` pixels each way from it, forward to the last
/// plane and back to the first, until it is lost either way.
pub(super) fn follow(
    planes: &[Plane],
    start: usize,
    point: [f64; 2],
    radius: usize,
) -> Result<Found> {
    let patch = take(&planes[start], point, radius)?;
    let centre = (point[0].round() as i32, point[1].round() as i32);
    // Where the point is relative to the patch's middle pixel.
    let offset = [point[0] - centre.0 as f64, point[1] - centre.1 as f64];
    let mut found = vec![None; planes.len()];
    found[start] = Some((point, 1.0));
    let mut lost = [None, None];
    for (side, step) in [(1usize, 1isize), (0, -1)] {
        let mut at = [centre.0 as f64, centre.1 as f64];
        let mut moved = [0.0, 0.0];
        let mut index = start as isize + step;
        while index >= 0 && (index as usize) < planes.len() {
            let plane = &planes[index as usize];
            match find(&patch, plane, [at[0] + moved[0], at[1] + moved[1]]) {
                Ok((next, like)) => {
                    moved = [next[0] - at[0], next[1] - at[1]];
                    at = next;
                    found[index as usize] = Some(([at[0] + offset[0], at[1] + offset[1]], like));
                }
                Err(why) => {
                    lost[side] = Some(why);
                    break;
                }
            }
            index += step;
        }
    }
    Ok(Found { found, lost })
}

/// The patch on `plane`, searched around `going`: its middle and how alike
/// it is, or why it is lost.
fn find(patch: &Patch, plane: &Plane, going: [f64; 2]) -> Result<([f64; 2], f64), String> {
    let reach = reach(plane.height);
    let guess = (going[0].round() as i32, going[1].round() as i32);
    let edge = || "it reached the edge of the picture".to_string();
    patch.unlike(plane, guess, 1).ok_or_else(edge)?;
    // Every place, with every other pixel of the patch each way.
    let mut best: Option<(u64, (i32, i32))> = None;
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let at = (guess.0 + dx, guess.1 + dy);
            if let Some((cost, _)) = patch.unlike(plane, at, 2)
                && best.is_none_or(|(least, _)| cost < least)
            {
                best = Some((cost, at));
            }
        }
    }
    let (_, coarse) = best.ok_or_else(edge)?;
    // With all of the patch around it.
    let mut best: Option<(u64, u64, (i32, i32))> = None;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let at = (coarse.0 + dx, coarse.1 + dy);
            if let Some((cost, detail)) = patch.unlike(plane, at, 1)
                && best.is_none_or(|(least, _, _)| cost < least)
            {
                best = Some((cost, detail, at));
            }
        }
    }
    let (cost, detail, at) = best.ok_or_else(edge)?;
    let like = (1.0 - cost as f64 / detail.max(1) as f64).clamp(0.0, 1.0);
    if like < LEAST_LIKE {
        return Err(
            "it no longer looks like the patch it started as: covered, turned or blurred".into(),
        );
    }
    let cost_at = |x: i32, y: i32| patch.unlike(plane, (x, y), 1).map(|(c, _)| c as f64);
    let between = |before: Option<f64>, after: Option<f64>| match (before, after) {
        (Some(b), Some(a)) => {
            let curve = b - 2.0 * cost as f64 + a;
            match curve > 0.0 {
                true => ((b - a) / (2.0 * curve)).clamp(-0.5, 0.5),
                false => 0.0,
            }
        }
        _ => 0.0,
    };
    let x = at.0 as f64 + between(cost_at(at.0 - 1, at.1), cost_at(at.0 + 1, at.1));
    let y = at.1 as f64 + between(cost_at(at.0, at.1 - 1), cost_at(at.0, at.1 + 1));
    Ok(([x, y], like))
}
