//! `punch_in`: the picture pushes in on a stretch, holds there and comes
//! back, written as `scale` (and `position`) keyframes on the clips that
//! play it.

use super::EditError;
use super::lookup::{lanes, locate, track_scope};
use crate::marker::{self, Span};
use crate::project::{Animated, Blend, Clip, Curve, Ease, Key, Project, TrackKind};
use crate::{FrameRate, Time};

/// What `punch_in` was asked for.
pub(super) struct Punch<'a> {
    pub track: Option<&'a str>,
    pub clip: Option<&'a str>,
    pub range: &'a Span,
    pub scale: f64,
    pub ramp: f64,
    pub out: f64,
    pub to: Option<[f64; 2]>,
    pub ease: Ease,
    pub ease_out: Ease,
}

/// One side of a clip's share of the punch.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// The punch goes on past the clip's edge: it is pushed in there.
    Open,
    /// It moves over this many frames inside the clip; 0 is a jump.
    Ramp(i64),
}

/// `punch_in`.
pub(super) fn punch_in(
    project: &mut Project,
    punch: &Punch,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    check_numbers(punch)?;
    // The timeline and the track the clips are on, and the clip named.
    let (scope, track, only) = match (punch.track, punch.clip) {
        (Some(id), None) => {
            let scope = track_scope(project, id)?;
            let track = lanes(project, &scope)
                .iter()
                .position(|track| track.id == id)
                .expect("the track is in its scope");
            (scope, track, None)
        }
        (None, Some(id)) => {
            let (scope, track, index) = locate(project, id)?;
            (scope, track, Some(index))
        }
        _ => {
            return Err(EditError::new("punch_in takes either `track` or `clip`")
                .hint("`track` punches in on whichever of its clips play in the range; `clip` on one clip"));
        }
    };
    let lane = &lanes(project, &scope)[track];
    if lane.kind == TrackKind::Audio {
        return Err(EditError::new(format!(
            "track {} is an audio track: its clips show no picture to punch in on",
            lane.id
        )));
    }
    let (from, to) = marker::span_seconds(punch.range, &marker::place(project, scope.as_deref()))?;
    let fps = project.output.fps;
    let frame = |seconds: f64| Time::from_secs_f64(seconds).round_to_frame(fps);
    let (h0, h1) = (frame(from), frame(to));
    if h1 <= h0 {
        return Err(EditError::new(format!(
            "the range {from:.3}-{to:.3} is not at least a frame long"
        ))
        .hint("give the stretch to hold pushed in as [start, end], end after start"));
    }
    let (ramp_in, ramp_out) = (frame(punch.ramp), frame(punch.out));
    // The clips that play during the stretch, in time order.
    let mut playing: Vec<usize> = (0..lane.clips.len())
        .filter(|&index| only.is_none_or(|only| only == index))
        .filter(|&index| {
            let clip = &lane.clips[index];
            frame(clip.start) < h1 && frame(clip.end()) > h0
        })
        .collect();
    playing.sort_by(|&a, &b| lane.clips[a].start.total_cmp(&lane.clips[b].start));
    if playing.is_empty() {
        let message = match only {
            Some(index) => {
                let clip = &lane.clips[index];
                format!(
                    "clip {} ({:.3}-{:.3}) does not play between {from:.3} and {to:.3}",
                    clip.id,
                    clip.start,
                    clip.end()
                )
            }
            None => format!(
                "no clip of track {} plays between {from:.3} and {to:.3}",
                lane.id
            ),
        };
        return Err(EditError::new(message).hint("give a range of the timeline the clips play in"));
    }
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let mut punched = Vec::new();
    let last = playing.len() - 1;
    for (n, &index) in playing.iter().enumerate() {
        let clip = &lane.clips[index];
        let (cs, ce) = (frame(clip.start), frame(clip.end()));
        let (lo, hi) = (h0.max(cs), h1.min(ce));
        let side_in = match h0 <= cs {
            true => Side::Open,
            false => Side::Ramp(ramp_in.min(h0 - cs)),
        };
        let side_out = match h1 >= ce {
            true => Side::Open,
            false => Side::Ramp(ramp_out.min(ce - h1)),
        };
        // Said for the stretch's own edges, not for where it goes on
        // through a cut.
        let fitted = |side: Side| match side {
            Side::Open => 0,
            Side::Ramp(frames) => frames,
        };
        if n == 0 && fitted(side_in) < ramp_in {
            notes.push(shortened(
                "in",
                &clip.id,
                fitted(side_in),
                fps,
                format!("between its start and {:.3}", seconds(lo)),
            ));
        }
        if n == last && fitted(side_out) < ramp_out {
            notes.push(shortened(
                "out",
                &clip.id,
                fitted(side_out),
                fps,
                format!("between {:.3} and its end", seconds(hi)),
            ));
        }
        let plan = plan(lo, hi, side_in, side_out, punch);
        let mut changed = clip.clone();
        let local = |frame: i64| key_time(fps, cs, frame);
        let region = (
            (side_in != Side::Open).then(|| local(plan[0].0)),
            (side_out != Side::Open).then(|| local(plan[plan.len() - 1].0)),
        );
        let keys: Vec<(f64, f64, Ease)> = plan
            .iter()
            .map(|&(frame, k, ease)| (local(frame), k, ease))
            .collect();
        changed.scale = merge(&clip.scale, region, &keys, |v, k| match v.mul_uniform(k) {
            crate::project::Scale::Uniform(s) => crate::project::Scale::Uniform(fine(s)),
            crate::project::Scale::Pair([sx, sy]) => {
                crate::project::Scale::Pair([fine(sx), fine(sy)])
            }
        })
        .map_err(|span| overlap(clip, "scale", span))?;
        let mut moved = false;
        if let Some(target) = punch.to {
            let centre =
                constant(&clip.position, region).map_err(|span| overlap(clip, "position", span))?;
            if (centre[0] - target[0]).abs() > 1e-9 || (centre[1] - target[1]).abs() > 1e-9 {
                // A point at `target` on the canvas stays there as the
                // picture grows k times about its centre.
                changed.position = merge(&clip.position, region, &keys, |c, k| {
                    [
                        fine(c[0] * k + target[0] * (1.0 - k)),
                        fine(c[1] * k + target[1] * (1.0 - k)),
                    ]
                })
                .map_err(|span| overlap(clip, "position", span))?;
                moved = true;
            }
        }
        notes.push(format!(
            "punch_in: clip {} holds ×{} from {:.3} to {:.3}{}",
            clip.id,
            punch.scale,
            seconds(lo),
            seconds(hi),
            match moved {
                true => " (scale and position)",
                false => "",
            }
        ));
        punched.push((index, changed));
    }
    let tracks = super::lookup::tracks_mut(project, scope.as_deref())?;
    for (index, clip) in punched {
        tracks[track].clips[index] = clip;
    }
    Ok(())
}

fn check_numbers(punch: &Punch) -> Result<(), EditError> {
    if !(punch.scale.is_finite() && punch.scale > 0.0) {
        return Err(
            EditError::new(format!("scale is {}, must be above 0", punch.scale))
                .hint("1.15 pushes in 15%; below 1 pulls out"),
        );
    }
    for (name, value) in [("ramp", punch.ramp), ("out", punch.out)] {
        if !(value.is_finite() && value >= 0.0) {
            return Err(
                EditError::new(format!("{name} is {value}, must be 0 or more seconds"))
                    .hint("0 is a hard punch: a jump on one frame"),
            );
        }
    }
    if let Some(to) = punch.to
        && !to.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v))
    {
        return Err(EditError::new(format!(
            "to is [{}, {}], must be a point on the canvas, each between -1 and 1",
            to[0], to[1]
        ))
        .hint("[0, 0] is the centre, [1, 1] the bottom-right corner, as for position"));
    }
    for (name, ease) in [("ease", punch.ease), ("ease_out", punch.ease_out)] {
        if let Some(problem) = ease.problem() {
            return Err(EditError::new(format!("{name} {problem}")));
        }
    }
    Ok(())
}

fn shortened(side: &str, clip: &str, frames: i64, fps: FrameRate, room: String) -> String {
    match frames {
        0 => format!(
            "punch_in: the ramp {side} on clip {clip} is a hard punch: there is no room {room}"
        ),
        frames => format!(
            "punch_in: the ramp {side} on clip {clip} is shortened to {:.3}s, all there is {room}",
            fps.frame_time(frames).as_secs_f64()
        ),
    }
}

/// The keys of one clip's share of the punch: timeline frame, how many
/// times the value outside the punch, and the ease to the next key. The
/// last key's ease is left to [`merge`].
fn plan(lo: i64, hi: i64, side_in: Side, side_out: Side, punch: &Punch) -> Vec<(i64, f64, Ease)> {
    let s = punch.scale;
    let hold = Ease::Curve(Curve::Hold);
    let linear = Ease::Curve(Curve::Linear);
    let mut keys = Vec::new();
    match side_in {
        // A jump: the frame before holds, the first one is pushed in.
        Side::Ramp(0) => keys.push((lo - 1, 1.0, hold)),
        Side::Ramp(frames) => keys.push((lo - frames, 1.0, punch.ease)),
        Side::Open => {}
    }
    match side_out {
        Side::Ramp(0) => {
            keys.push((lo, s, hold));
            keys.push((hi, 1.0, linear));
        }
        Side::Ramp(frames) => {
            keys.push((lo, s, linear));
            keys.push((hi, s, punch.ease_out));
            keys.push((hi + frames, 1.0, linear));
        }
        Side::Open => keys.push((lo, s, linear)),
    }
    keys
}

/// Seconds from the clip's start (at frame `start`) to the start of
/// `frame`, as the clip's keys write them: to the microsecond, and never
/// after the frame, so that a jump falls on that frame and not the next.
pub(super) fn key_time(fps: FrameRate, start: i64, frame: i64) -> f64 {
    let exact = (fps.frame_time(frame) - fps.frame_time(start)).as_secs_f64();
    let mut micros = (exact * 1e6).round();
    if micros / 1e6 > exact {
        micros -= 1.0;
    }
    micros / 1e6
}

/// `value` to the nanounit, so that 1.3 × 1.2 is written 1.56.
pub(super) fn fine(value: f64) -> f64 {
    (value * 1e9).round() / 1e9
}

/// Keys within this of a time are at it.
const NEAR: f64 = 1e-6;

/// The value `animated` keeps over the stretch `region` (from, to; `None`
/// is open on that side), or the stretch where it moves instead.
fn constant<T: Blend + Copy>(
    animated: &Animated<T>,
    (from, to): (Option<f64>, Option<f64>),
) -> Result<T, (f64, f64)> {
    let keys = match animated {
        Animated::Fixed(value) => return Ok(*value),
        Animated::Keys(keys) => keys,
    };
    let after = |t: f64| from.is_none_or(|from| t >= from - NEAR);
    let before = |t: f64| to.is_none_or(|to| t <= to + NEAR);
    let on = |edge: Option<f64>| {
        edge.is_some_and(|edge| keys.iter().any(|key| (key.t - edge).abs() <= NEAR))
    };
    // The keys within, and the ones on either side of it whose segments
    // run into it: none where a key is on its edge.
    let mut relevant: Vec<&Key<T>> = Vec::new();
    if !on(from)
        && let Some(key) = keys.iter().rev().find(|key| !after(key.t))
    {
        relevant.push(key);
    }
    relevant.extend(keys.iter().filter(|key| after(key.t) && before(key.t)));
    if !on(to)
        && let Some(key) = keys.iter().find(|key| !before(key.t))
    {
        relevant.push(key);
    }
    let Some(first) = relevant.first() else {
        return Err((from.unwrap_or(0.0), to.unwrap_or(0.0)));
    };
    let same = |a: &T, b: &T| {
        a.components()
            .iter()
            .zip(b.components())
            .all(|(x, y)| (x - y).abs() <= 1e-9 * x.abs().max(1.0))
    };
    match relevant.iter().all(|key| same(&key.v, &first.v)) {
        true => Ok(first.v),
        false => {
            let moving: Vec<f64> = relevant
                .windows(2)
                .filter(|pair| !same(&pair[0].v, &pair[1].v))
                .flat_map(|pair| [pair[0].t, pair[1].t])
                .collect();
            Err((
                moving.iter().copied().fold(f64::INFINITY, f64::min),
                moving.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ))
        }
    }
}

/// `animated` with the punch's `keys` (clip seconds, factor, ease) in
/// `region`, each value `value(what it is there, factor)`. Outside the
/// region nothing changes; inside it the animation must hold one value,
/// or the stretch where it moves is the error.
fn merge<T: Blend + Copy>(
    animated: &Animated<T>,
    region: (Option<f64>, Option<f64>),
    keys: &[(f64, f64, Ease)],
    value: impl Fn(T, f64) -> T,
) -> Result<Animated<T>, (f64, f64)> {
    let base = constant(animated, region)?;
    let (from, to) = region;
    let existing: &[Key<T>] = match animated {
        Animated::Fixed(_) => &[],
        Animated::Keys(keys) => keys,
    };
    // Pushed in over the whole clip, before and after it too: one value.
    if from.is_none() && to.is_none() {
        return Ok(Animated::Fixed(value(base, keys[0].1)));
    }
    // The segment that leaves the region goes on as it did.
    let leaving = to
        .and_then(|to| existing.iter().find(|key| (key.t - to).abs() <= NEAR))
        .map(|key| key.ease);
    let mut out: Vec<Key<T>> = existing
        .iter()
        .filter(|key| from.is_some_and(|from| key.t < from - NEAR))
        .cloned()
        .collect();
    let last = keys.len() - 1;
    out.extend(keys.iter().enumerate().map(|(n, &(t, k, ease))| Key {
        t,
        // Outside the punch, exactly the value it had.
        v: match k == 1.0 {
            true => base,
            false => value(base, k),
        },
        ease: match (n == last, leaving) {
            (true, Some(leaving)) => leaving,
            _ => ease,
        },
    }));
    out.extend(
        existing
            .iter()
            .filter(|key| to.is_some_and(|to| key.t > to + NEAR))
            .cloned(),
    );
    Ok(Animated::Keys(out))
}

/// The error for a punch that would land on a stretch where `name`
/// already moves, `span` in seconds of the clip.
fn overlap(clip: &Clip, name: &str, (from, to): (f64, f64)) -> EditError {
    EditError::new(format!(
        "clip {}: {name} already moves between {:.3} and {:.3}, where this punch_in would be",
        clip.id,
        clip.start + from,
        clip.start + to
    ))
    .hint(format!(
        "a punch_in multiplies a {name} that holds still; leave a gap from the other punch (its ramps too), or `set` the clip's {name} back to a number first"
    ))
}
