//! The shake of a clip's camera, and the pose that takes it out.
//!
//! Between each two source frames the motion of 8×8 blocks is found by
//! the optical flow of slow motion ([`dukcut_render::flow::Motion`]), on
//! pictures at most [`CAMERA_WIDTH`] wide. The blocks the flow trusts give
//! pairs of points, and the move, turn and zoom most of them agree on is
//! the camera's: two pairs at a time make a guess, the guess most pairs
//! come within a pixel of wins, and it is fitted again to those pairs by
//! least squares. Something moving across the shot is outvoted by the
//! background around it, as long as the background is most of the
//! picture. Pairs of frames the flow finds unrelated (a cut) count as
//! still.
//!
//! Chained, the motions give where each frame's picture is relative to the
//! first: the camera's path. Its move, turn and log of zoom are each
//! smoothed by a Gaussian over the clip's frames, wider as `strength`
//! grows (at 1, their mean: locked off). Each frame is then moved from
//! where its picture is to where the smoothed path puts it, which shows
//! on the canvas as the clip's `position`, `rotation` and `scale` times
//! what they already were, and zoomed about the clip's centre just enough
//! that the part of the canvas the clip covered stays covered.

use anyhow::{Result, bail};
use dukcut_core::motion::{MOST_ZOOM, Steady, SteadyFrame, SteadyRequest, Zoom};
use dukcut_core::project::Fit;
use dukcut_core::{Clip, Time, Timeline};
use dukcut_render::Yuv420;
use dukcut_render::flow::{Motion, Plane, UNIT};
use serde::{Deserialize, Serialize};

use super::{C, CAMERA_WIDTH, Placed, load, shown, units};
use crate::analyze::{analysis_folder, file_key, keep};

/// Changes whenever the motion found between the same frames changes.
const CAMERA_VERSION: u32 = 1;

/// Fits a motion to the pairs given.
type Fitting<'f> = dyn Fn(Vec<&(C, C)>) -> Option<Similar> + 'f;

/// `z ↦ m·z + t`: a move, turn and zoom of points of a picture, in source
/// pixels about the picture's centre.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Similar {
    pub m: C,
    pub t: C,
}

impl Similar {
    const SAME: Similar = Similar {
        m: C(1.0, 0.0),
        t: C(0.0, 0.0),
    };

    pub fn apply(self, z: C) -> C {
        self.m.mul(z).add(self.t)
    }

    /// `self` after `first`.
    fn after(self, first: Similar) -> Similar {
        Similar {
            m: self.m.mul(first.m),
            t: self.m.mul(first.t).add(self.t),
        }
    }

    pub fn inverse(self) -> Similar {
        let m = C(1.0, 0.0).div(self.m);
        Similar {
            m,
            t: C(0.0, 0.0).sub(m.mul(self.t)),
        }
    }
}

/// What is kept: when each source frame of the stretch starts, and the
/// motion from each to the next (`None` where none was found).
#[derive(Serialize, Deserialize)]
struct Kept {
    times: Vec<i64>,
    pairs: Vec<Option<Similar>>,
}

/// A plane as a picture: its luma, which is all the flow looks at, in
/// every plane.
fn picture(plane: &Plane, width: u32, height: u32) -> Yuv420<'_> {
    Yuv420 {
        width,
        height,
        planes: [&plane.data, &plane.data, &plane.data],
        strides: [plane.width as u32; 3],
        alpha: None,
    }
}

/// The motion from `a` to `b`, in source pixels about the centre of a
/// `size` picture the planes are `factor` times smaller than.
pub(super) fn between(
    motion: &mut Motion,
    a: &Plane,
    b: &Plane,
    factor: f64,
    size: (u32, u32),
) -> Option<Similar> {
    let (w, h) = (a.width as u32, a.height as u32);
    motion.estimate(&picture(a, w, h), &picture(b, w, h));
    if !motion.is_usable() {
        return None;
    }
    let half = C(size.0 as f64 / 2.0, size.1 as f64 / 2.0);
    let field = &motion.forward;
    let (cols, rows) = field.grid();
    let unit = UNIT as f64;
    let mut pairs = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            if !field.is_reliable(col, row) {
                continue;
            }
            let c = field.centre(col, row);
            let v = field.vector(col, row);
            let from = C(c[0] as f64 / unit * factor, c[1] as f64 / unit * factor).sub(half);
            let to = from.add(C(v[0] as f64 / unit * factor, v[1] as f64 / unit * factor));
            pairs.push((from, to));
        }
    }
    fit(&pairs, factor)
}

/// The motion most `pairs` agree on, within half a pixel of the pictures
/// looked at (`factor` source pixels each): a plain move, unless a move
/// with a turn and zoom has clearly more of them agree. Per frame, a turn
/// is a fraction of a degree and as hard to see as the noise of the flow,
/// which would otherwise add up, frame after frame, to a turn that is not
/// there.
fn fit(pairs: &[(C, C)], factor: f64) -> Option<Similar> {
    let n = pairs.len();
    if n < 4 {
        return None;
    }
    let near = 0.5 * factor + 0.1;
    let agree = |model: Similar| {
        pairs
            .iter()
            .filter(|(from, to)| model.apply(*from).sub(*to).abs() <= near)
            .count()
    };
    let refit = |mut model: Similar, fitting: &Fitting| {
        for _ in 0..2 {
            let close: Vec<&(C, C)> = pairs
                .iter()
                .filter(|(from, to)| model.apply(*from).sub(*to).abs() <= near)
                .collect();
            model = fitting(close)?;
        }
        Some(model)
    };
    // A move: guesses from one pair at a time, in a fixed order.
    let shift = |t: C| Similar { m: C(1.0, 0.0), t };
    let mut moved = (0, Similar::SAME);
    for k in 0..n.min(100) {
        let (from, to) = pairs[(k * 7919) % n];
        let guess = shift(to.sub(from));
        let count = agree(guess);
        if count > moved.0 {
            moved = (count, guess);
        }
    }
    let mean_shift = |close: Vec<&(C, C)>| -> Option<Similar> {
        let count = close.len();
        (count > 0).then(|| {
            let sum = close
                .iter()
                .fold(C::default(), |sum, (from, to)| sum.add(to.sub(*from)));
            shift(sum.scaled(1.0 / count as f64))
        })
    };
    let moved = refit(moved.1, &mean_shift)?;
    let moved = (agree(moved), moved);
    // A move, turn and zoom: guesses from two pairs at a time.
    let mut turned = moved;
    for k in 0..200usize {
        let i = (k * 7919) % n;
        let j = (k * 104_729 + 1 + k / n) % n;
        let (a, b) = (pairs[i], pairs[j]);
        let span = b.0.sub(a.0);
        if span.abs() < 4.0 * factor {
            continue;
        }
        let m = b.1.sub(a.1).div(span);
        let guess = Similar {
            m,
            t: a.1.sub(m.mul(a.0)),
        };
        let count = agree(guess);
        if count > turned.0 {
            turned = (count, guess);
        }
    }
    let squares = |close: Vec<&(C, C)>| least_squares(close.into_iter());
    let turned = refit(turned.1, &squares)?;
    let turned = (agree(turned), turned);
    let best = match turned.0 > moved.0 + (n / 8).max(3) {
        true => turned,
        false => moved,
    };
    match best.0 * 3 >= n {
        true => Some(best.1),
        // Too few agree on anything: the move half of them make at least.
        false => {
            let median = |mut values: Vec<f64>| {
                values.sort_by(f64::total_cmp);
                values[values.len() / 2]
            };
            let t = C(
                median(pairs.iter().map(|(f, t)| t.0 - f.0).collect()),
                median(pairs.iter().map(|(f, t)| t.1 - f.1).collect()),
            );
            Some(shift(t))
        }
    }
}

/// The move, turn and zoom that takes the points `from` nearest `to`.
fn least_squares<'p>(pairs: impl Iterator<Item = &'p (C, C)> + Clone) -> Option<Similar> {
    let count = pairs.clone().count() as f64;
    if count < 2.0 {
        return None;
    }
    let (mut mf, mut mt) = (C::default(), C::default());
    for (from, to) in pairs.clone() {
        mf = mf.add(*from);
        mt = mt.add(*to);
    }
    let (mf, mt) = (mf.scaled(1.0 / count), mt.scaled(1.0 / count));
    let (mut num, mut den) = (C::default(), 0.0);
    for (from, to) in pairs {
        let (a, b) = (from.sub(mf), to.sub(mt));
        // b × conj(a)
        num = num.add(b.mul(C(a.0, -a.1)));
        den += a.0 * a.0 + a.1 * a.1;
    }
    if den <= 0.0 {
        return None;
    }
    let m = num.scaled(1.0 / den);
    Some(Similar {
        m,
        t: mt.sub(m.mul(mf)),
    })
}

/// `values` smoothed by a Gaussian `sigma` frames wide, weights cut at
/// three sigmas and made to add up to 1 at the ends; their mean at an
/// infinite one.
fn smooth(values: &[f64], sigma: f64) -> Vec<f64> {
    if sigma.is_infinite() {
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        return vec![mean; values.len()];
    }
    if sigma < 0.3 {
        return values.to_vec();
    }
    let reach = (3.0 * sigma).ceil() as isize;
    (0..values.len() as isize)
        .map(|i| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for j in (i - reach).max(0)..=(i + reach).min(values.len() as isize - 1) {
                let w = (-((j - i) as f64).powi(2) / (2.0 * sigma * sigma)).exp();
                sum += w * values[j as usize];
                weight += w;
            }
            sum / weight
        })
        .collect()
}

/// The width of the Gaussian for `strength` at `fps` frames a second: half
/// a second at 0.5, two at 0.8, none at 0, the mean at 1.
fn sigma(strength: f64, fps: f64) -> f64 {
    match strength >= 0.999 {
        true => f64::INFINITY,
        false => fps * 0.5 * strength / (1.0 - strength),
    }
}

/// The pose that holds the footage of `clip` still.
pub(super) fn steady(timeline: &Timeline, clip: &Clip, request: &SteadyRequest) -> Result<Steady> {
    let media = clip.media().expect("footage");
    let fps = timeline.fps;
    let size = media.picture.expect("footage");
    if clip.fit == Fit::Stretch {
        let placed = Placed::of(clip, clip.start_frame, timeline, false);
        if (placed.fit.0 / placed.fit.1 - 1.0).abs() > 0.005 {
            bail!(
                "clip {} is stretched out of its proportions (`fit: stretch`): a turn cannot be taken out of it",
                clip.id
            );
        }
    }
    let frames: Vec<i64> = (clip.start_frame..clip.end_frame).collect();
    let times: Vec<Time> = frames.iter().map(|&f| clip.source_time(f, fps)).collect();
    let from = *times.iter().min().expect("a frame");
    let to = *times.iter().max().expect("a frame");
    let key = file_key(
        &media.path,
        &format!("camera {CAMERA_VERSION} {} {} {CAMERA_WIDTH}", from.0, to.0),
    )?;
    let folder = analysis_folder(&media.path);
    let entry = folder.join(format!("{key}.json"));
    let (kept, cached) = match std::fs::read_to_string(&entry)
        .ok()
        .and_then(|text| serde_json::from_str::<Kept>(&text).ok())
    {
        Some(kept) => (kept, true),
        None => {
            let shots = load(&media.path, from, to, CAMERA_WIDTH)?;
            let mut motion = Motion::default();
            let factor = shots.factor as f64;
            let pairs = shots
                .planes
                .windows(2)
                .map(|pair| between(&mut motion, &pair[0], &pair[1], factor, size))
                .collect();
            let kept = Kept {
                times: shots.times.iter().map(|time| time.0).collect(),
                pairs,
            };
            keep(&folder, &entry, &serde_json::to_string(&kept)?);
            (kept, false)
        }
    };
    // Where each source frame's picture is, relative to the first.
    let mut path = vec![Similar::SAME];
    for pair in &kept.pairs {
        let last = *path.last().expect("one");
        path.push(pair.unwrap_or(Similar::SAME).after(last));
    }
    let source_times: Vec<Time> = kept.times.iter().map(|&t| Time(t)).collect();
    let indices: Vec<usize> = times.iter().map(|&t| shown(&source_times, t)).collect();
    let (lowest, highest) = (
        *indices.iter().min().expect("a frame"),
        *indices.iter().max().expect("a frame"),
    );
    let unmatched = kept.pairs[lowest..highest]
        .iter()
        .filter(|pair| pair.is_none())
        .count();
    let base = path[indices[0]].inverse();
    let seen: Vec<Similar> = indices.iter().map(|&i| path[i].after(base)).collect();
    // The path's move, turn and log of zoom, smoothed.
    let mut turns: Vec<f64> = seen.iter().map(|s| s.m.arg()).collect();
    for i in 1..turns.len() {
        let step = turns[i] - turns[i - 1];
        turns[i] -= (step / std::f64::consts::TAU).round() * std::f64::consts::TAU;
    }
    let width = sigma(request.strength, fps.as_f64());
    let tx = smooth(&seen.iter().map(|s| s.t.0).collect::<Vec<_>>(), width);
    let ty = smooth(&seen.iter().map(|s| s.t.1).collect::<Vec<_>>(), width);
    let turn = smooth(&turns, width);
    let zoom = smooth(
        &seen.iter().map(|s| s.m.abs().ln()).collect::<Vec<_>>(),
        width,
    );
    let wanted: Vec<Similar> = (0..seen.len())
        .map(|i| Similar {
            m: C::polar(zoom[i].exp(), turn[i]),
            t: C(tx[i], ty[i]),
        })
        .collect();
    // Per frame: the correction, about the centre of the picture shown,
    // and where the clip already puts it.
    let mut poses = Vec::with_capacity(frames.len());
    let mut needed: Vec<Option<f64>> = Vec::with_capacity(frames.len());
    let most = match request.zoom {
        Zoom::Auto(_) => MOST_ZOOM,
        Zoom::Scale(scale) => scale,
    };
    for (i, &frame) in frames.iter().enumerate() {
        let placed = Placed::of(clip, frame, timeline, false);
        let fix = wanted[i].after(seen[i].inverse());
        // The same correction about the middle of the cropped picture.
        let o = placed
            .origin
            .sub(C(size.0 as f64 / 2.0, size.1 as f64 / 2.0));
        let fix = Similar {
            m: fix.m,
            t: fix.m.mul(o).add(fix.t).sub(o),
        };
        needed.push(cover(&placed, fix, timeline, most));
        poses.push((placed, fix));
    }
    let zoom = match request.zoom {
        Zoom::Scale(scale) => scale,
        Zoom::Auto(_) => needed
            .iter()
            .map(|z| z.unwrap_or(MOST_ZOOM))
            .fold(1.0, f64::max),
    };
    let uncovered: Vec<i64> = frames
        .iter()
        .zip(&needed)
        .filter(|(_, z)| z.is_none_or(|z| z > zoom + 1e-9))
        .map(|(&f, _)| f)
        .collect();
    let mut out = Steady {
        zoom: (zoom * 1e4).round() / 1e4,
        uncovered,
        unmatched,
        cached,
        ..Steady::default()
    };
    let (mut before, mut after) = (0.0, 0.0);
    for (i, (placed, fix)) in poses.iter().enumerate() {
        let scale = placed.k.0;
        let along = C(scale, 0.0).mul(placed.turn).scaled(zoom);
        let centre = placed.centre.add(along.mul(fix.t));
        out.frames.push(SteadyFrame {
            frame: frames[i],
            position: units(centre, timeline),
            scale: placed.scale * zoom * fix.m.abs(),
            rotation: (placed.angle + fix.m.arg()).to_degrees(),
        });
        if i > 0 {
            before += seen[i].t.sub(seen[i - 1].t).abs() * scale;
            after += wanted[i].t.sub(wanted[i - 1].t).abs() * scale * zoom;
        }
    }
    let steps = (frames.len().max(2) - 1) as f64;
    out.moved_before = (before / steps * 100.0).round() / 100.0;
    out.moved_after = (after / steps * 100.0).round() / 100.0;
    Ok(out)
}

/// The least zoom, up to `most`, that keeps the part of the canvas the
/// clip covers covered once its picture is moved by `fix`; `None` when
/// even `most` does not.
fn cover(placed: &Placed, fix: Similar, timeline: &Timeline, most: f64) -> Option<f64> {
    let (cw, ch) = (timeline.width as f64, timeline.height as f64);
    let (w, h) = (placed.size.0 / 2.0, placed.size.1 / 2.0);
    // The part of the canvas the clip's picture covers as it is: the box
    // around it, inside the canvas.
    let corners = [C(-w, -h), C(w, -h), C(w, h), C(-w, h)]
        .map(|corner| placed.to_canvas(corner.add(placed.origin)));
    let left = corners
        .iter()
        .map(|c| c.0)
        .fold(f64::INFINITY, f64::min)
        .max(0.0);
    let right = corners
        .iter()
        .map(|c| c.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .min(cw);
    let top = corners
        .iter()
        .map(|c| c.1)
        .fold(f64::INFINITY, f64::min)
        .max(0.0);
    let bottom = corners
        .iter()
        .map(|c| c.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .min(ch);
    if right <= left || bottom <= top {
        return Some(1.0);
    }
    let slack = 1e-6;
    let inside = |q: C, shrink: f64| {
        // Back from the canvas to the moved picture: `shrink` is 1/zoom.
        let u = q.sub(placed.centre).div(placed.turn);
        let u = C(u.0 / placed.k.0, u.1 / placed.k.1);
        let p = u.scaled(shrink).sub(fix.t).div(fix.m);
        p.0.abs() <= w + slack && p.1.abs() <= h + slack
    };
    let mut zoom: f64 = 1.0;
    for q in [
        C(left, top),
        C(right, top),
        C(right, bottom),
        C(left, bottom),
    ] {
        if inside(q, 1.0 / zoom) {
            continue;
        }
        if !inside(q, 1.0 / most) {
            return None;
        }
        // The shrink that is inside lies between 1/most and 1/zoom.
        let (mut lo, mut hi) = (1.0 / most, 1.0 / zoom);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            match inside(q, mid) {
                true => lo = mid,
                false => hi = mid,
            }
        }
        zoom = zoom.max(1.0 / lo);
    }
    Some(zoom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_is_what_most_points_agree_on() {
        let truth = Similar {
            m: C::polar(1.02, 0.03),
            t: C(3.0, -2.0),
        };
        let mut pairs: Vec<(C, C)> = (0..60)
            .map(|i| {
                let from = C((i % 10) as f64 * 20.0 - 90.0, (i / 10) as f64 * 20.0 - 50.0);
                (from, truth.apply(from))
            })
            .collect();
        // A third of them on something moving its own way.
        for pair in pairs.iter_mut().skip(40) {
            pair.1 = pair.0.add(C(15.0, 4.0));
        }
        let found = fit(&pairs, 1.0).expect("a fit");
        assert!(found.m.sub(truth.m).abs() < 1e-9 && found.t.sub(truth.t).abs() < 1e-9);
    }
}
