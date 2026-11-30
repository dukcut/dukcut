//! A virtual camera over footage of another aspect: where the frame of a
//! variant (or the project's own canvas over a clip larger than it) sits
//! on every frame, so the subject found by [`super::subject`] stays in it.
//!
//! Per shot (a stretch of a clip between cuts of its picture; the frame
//! is never smoothed across one), along each axis:
//!
//! 1. Where the frame would centre the subject, frame by frame, with
//!    frames of little confidence filled from their neighbours and a
//!    median taken over a sixth of a second.
//! 2. **Holds**: the longest stretches over which one framing keeps that
//!    within the dead zone, each framed in the middle of what it needs.
//!    One hold for the whole shot is a **locked** shot. A hold shorter
//!    than the least hold time joins a neighbour, and the frame does not
//!    go away and come back to the same framing within twice that time.
//! 3. Between two holds, the frame **cuts** when the subject got there
//!    quickly and far (a jump, or another subject taking over), and
//!    otherwise **pans**: accelerating and slowing down within the speed
//!    and acceleration limits, centred on where the subject crossed.
//!    Pans that overlap (someone walking) join into one long pan.
//!
//! The limits, the dead zone and the least hold all come from `smooth`
//! ([`Limits::of`]), in widths of the frame per second.

use std::path::Path;

use anyhow::{Result, bail};
use dukcut_core::motion::{
    Behaviour, LOW_CONFIDENCE, Reframe, ReframeKey, ReframePath, ReframeRequest, ReframeShot, thin,
};
use dukcut_core::project::{Animated, FOCUS_MIDDLE as MIDDLE, Fit, VariantFit};
use dukcut_core::{Clip, FrameRate, Project, Timeline};

use super::subject::{Kept, subjects};
use super::{C, Placed, footage, resolved};

/// How the camera may move, from `smooth`, in widths (or heights) of the
/// frame kept, and seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// How far the subject may stray from the middle each way before the
    /// frame moves.
    pub dead_zone: f64,
    /// The shortest time a framing is held.
    pub hold: f64,
    /// The fastest pan, a second.
    pub speed: f64,
    /// The fastest change of speed, a second.
    pub accel: f64,
    /// A move at least this long that the subject made in a moment is a cut.
    pub jump: f64,
}

impl Limits {
    pub fn of(smooth: f64) -> Limits {
        let speed = 1.0 - 0.5 * smooth;
        Limits {
            dead_zone: 0.05 + 0.13 * smooth,
            hold: 0.5 + 1.5 * smooth,
            speed,
            accel: 2.0 * speed,
            jump: 0.3,
        }
    }
}

/// Under this confidence a frame's subject is not used: its neighbours'
/// is.
const UNSURE: f64 = 0.12;
/// Under this mean confidence a shot has no subject: it stays centred.
const NO_SUBJECT: f64 = 0.15;

/// What the camera knows of one output frame, in pixels of the space the
/// frame moves over (the project's canvas).
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// The subject's box.
    area: [f64; 4],
    centre: [f64; 2],
    confidence: f64,
    two: bool,
    /// Where the middle of the frame may go.
    lo: [f64; 2],
    hi: [f64; 2],
}

/// The frame's middle on each frame of a shot, and what it did.
#[derive(Clone, Debug)]
struct Planned {
    centres: Vec<[f64; 2]>,
    behaviour: Behaviour,
    pans: usize,
    cuts: usize,
    confidence: f64,
    inside: f64,
    two: bool,
}

/// A move of the frame from `from` to `to` (values) between two frames.
#[derive(Clone, Copy, Debug)]
struct Move {
    start: f64,
    end: f64,
    from: f64,
    to: f64,
    cut: bool,
}

/// The share of the way a move has gone at `u` (0 to 1) of its time, with
/// speed ramping up over `ramp` of it, steady, and down over the last.
fn profile(u: f64, ramp: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    let r = ramp.clamp(1e-6, 0.5);
    let k = 2.0 * r * (1.0 - r);
    if u < r {
        u * u / k
    } else if u <= 1.0 - r {
        (u - r / 2.0) / (1.0 - r)
    } else {
        1.0 - (1.0 - u) * (1.0 - u) / k
    }
}

/// The shortest time and ramp of a move `distance` long within `speed` and
/// `accel`.
fn timing(distance: f64, speed: f64, accel: f64) -> (f64, f64) {
    if distance <= speed * speed / accel {
        (2.0 * (distance / accel).sqrt(), 0.5)
    } else {
        let time = distance / speed + speed / accel;
        (time, (speed / accel) / time)
    }
}

/// The ramp that keeps a move `distance` long over `time` within `accel`.
fn ramp_for(distance: f64, time: f64, accel: f64) -> f64 {
    // r (1 - r) >= distance / (time² accel)
    let need = distance / (time * time * accel);
    if need >= 0.25 {
        return 0.5;
    }
    let r = (1.0 - (1.0 - 4.0 * need).sqrt()) / 2.0;
    r.max(0.2)
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// The frame's middle along one axis on each frame: `want` where it
/// would centre the subject, `sure` whether that is known, `(lo, hi)`
/// where it may go, `window` the frame's size along it.
fn axis(
    want: &[f64],
    sure: &[bool],
    (lo, hi): (&[f64], &[f64]),
    window: f64,
    dead_zone: f64,
    fps: f64,
    limits: &Limits,
) -> (Vec<f64>, usize, usize) {
    let n = want.len();
    let middle: Vec<f64> = (0..n).map(|i| (lo[i] + hi[i]) / 2.0).collect();
    // Unsure frames take the nearest sure one's value.
    let Some(first) = sure.iter().position(|&s| s) else {
        return (middle, 0, 0);
    };
    let mut filled = vec![want[first]; n];
    let mut last = want[first];
    for i in 0..n {
        if sure[i] {
            last = want[i];
        }
        filled[i] = last;
    }
    let reach = ((fps / 6.0).round() as usize).max(1);
    let smoothed: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(reach), (i + reach + 1).min(n));
            median(&mut filled[a..b].to_vec()).clamp(lo[i], hi[i])
        })
        .collect();
    // Holds: greedy, each as long as the dead zone allows.
    let zone = 2.0 * dead_zone;
    let mut holds: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let (mut low, mut high) = (smoothed[0], smoothed[0]);
    for (i, &value) in smoothed.iter().enumerate().skip(1) {
        let (l, h) = (low.min(value), high.max(value));
        if h - l > zone {
            holds.push((start, i - 1));
            start = i;
            (low, high) = (value, value);
        } else {
            (low, high) = (l, h);
        }
    }
    holds.push((start, n - 1));
    let place = |(a, b): (usize, usize)| -> f64 {
        let values = &smoothed[a..=b];
        let (l, h) = values
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        let floor = lo[a..=b].iter().copied().fold(f64::MIN, f64::max);
        let ceiling = hi[a..=b].iter().copied().fold(f64::MAX, f64::min);
        ((l + h) / 2.0).clamp(floor.min(ceiling), ceiling.max(floor))
    };
    let range = |(a, b): (usize, usize)| -> f64 {
        let values = &smoothed[a..=b];
        values.iter().copied().fold(f64::MIN, f64::max)
            - values.iter().copied().fold(f64::MAX, f64::min)
    };
    let least = ((limits.hold * fps).round() as usize).max(1);
    // Short holds join a neighbour: wholly when the two fit a loose dead
    // zone, or as a step of a walk when they lie between their neighbours;
    // otherwise the frame keeps the neighbour's framing through them.
    let mut kept_framing: Vec<Option<f64>> = vec![None; holds.len()];
    let mut walk = vec![false; holds.len()];
    loop {
        let shortest = (0..holds.len())
            .filter(|&k| !walk[k] && holds[k].1 - holds[k].0 + 1 < least && holds.len() > 1)
            .min_by_key(|&k| holds[k].1 - holds[k].0);
        let Some(k) = shortest else { break };
        let own = kept_framing[k].unwrap_or_else(|| place(holds[k]));
        let side = |j: usize| kept_framing[j].unwrap_or_else(|| place(holds[j]));
        let neighbours: Vec<usize> = [k.checked_sub(1), (k + 1 < holds.len()).then_some(k + 1)]
            .into_iter()
            .flatten()
            .collect();
        let merged = |j: usize| {
            let (a, b) = (holds[j].0.min(holds[k].0), holds[j].1.max(holds[k].1));
            ((a, b), range((a, b)))
        };
        let fits = neighbours
            .iter()
            .map(|&j| (j, merged(j)))
            .filter(|(_, (_, spread))| *spread <= zone * 1.5)
            .min_by(|x, y| x.1.1.total_cmp(&y.1.1));
        if let Some((j, (span, _))) = fits {
            let keep = kept_framing[j].filter(|_| holds[j].1 - holds[j].0 + 1 >= least);
            holds[j] = span;
            kept_framing[j] = keep;
            holds.remove(k);
            kept_framing.remove(k);
            walk.remove(k);
            continue;
        }
        // A step of a walk: between its neighbours, or at an end and
        // going on the way the two holds before it went.
        let between = |a: f64, b: f64, c: f64| (a < b && b < c) || (c < b && b < a);
        let stepping = match (k.checked_sub(1), (k + 1 < holds.len()).then_some(k + 1)) {
            (Some(before), Some(after)) => between(side(before), own, side(after)),
            (Some(before), None) => before
                .checked_sub(1)
                .is_some_and(|earlier| between(side(earlier), side(before), own)),
            (None, Some(after)) => {
                after + 1 < holds.len() && between(own, side(after), side(after + 1))
            }
            (None, None) => false,
        };
        let small = neighbours
            .iter()
            .all(|&j| (side(j) - own).abs() < limits.jump * window);
        if stepping && small {
            walk[k] = true;
            continue;
        }
        // Absorbed into the neighbour nearest in framing.
        let j = *neighbours
            .iter()
            .min_by(|&&x, &&y| (side(x) - own).abs().total_cmp(&(side(y) - own).abs()))
            .expect("a neighbour");
        let framing = side(j);
        holds[j] = (holds[j].0.min(holds[k].0), holds[j].1.max(holds[k].1));
        kept_framing[j] = Some(framing);
        holds.remove(k);
        kept_framing.remove(k);
        walk.remove(k);
    }
    // An excursion: away and back to the same framing within twice the
    // least hold (a hand brought up to the lens, a glance away). The frame
    // stays where it was.
    let mut k = 1;
    while k + 1 < holds.len() {
        let side = |j: usize| kept_framing[j].unwrap_or_else(|| place(holds[j]));
        let (before, own, after) = (side(k - 1), side(k), side(k + 1));
        let short = holds[k].1 - holds[k].0 + 1 < 2 * least;
        if short && (before - after).abs() <= zone && (own - before).abs() >= limits.jump * window {
            let framing =
                place((holds[k - 1].0, holds[k + 1].1)).clamp(before.min(after), before.max(after));
            holds[k - 1].1 = holds[k + 1].1;
            kept_framing[k - 1] = Some(framing);
            holds.drain(k..k + 2);
            kept_framing.drain(k..k + 2);
            continue;
        }
        k += 1;
    }
    let framings: Vec<f64> = (0..holds.len())
        .map(|k| kept_framing[k].unwrap_or_else(|| place(holds[k])))
        .collect();
    // The moves between holds.
    let seconds = |i: usize| i as f64 / fps;
    let quick = (0.25 * fps).round() as usize;
    let mut moves: Vec<Move> = Vec::new();
    for k in 1..holds.len() {
        let (a, b) = (framings[k - 1], framings[k]);
        let distance = (b - a).abs();
        if distance < 1e-6 {
            continue;
        }
        let at = holds[k].0;
        let before = median(&mut smoothed[at.saturating_sub(quick)..at].to_vec());
        let after = median(&mut smoothed[at..(at + quick).min(n)].to_vec());
        let sudden = (after - before).abs() >= 0.6 * distance;
        if distance >= limits.jump * window && sudden {
            moves.push(Move {
                start: seconds(at),
                end: seconds(at),
                from: a,
                to: b,
                cut: true,
            });
            continue;
        }
        let (time, _) = timing(distance, limits.speed * window, limits.accel * window);
        let centre = seconds(at);
        moves.push(Move {
            start: (centre - time / 2.0).max(seconds(holds[k - 1].0)),
            end: (centre + time / 2.0).min(seconds(holds[k].1 + 1)),
            from: a,
            to: b,
            cut: false,
        });
    }
    // Pans that overlap, or nearly, are one.
    let mut joined: Vec<Move> = Vec::new();
    for next in moves {
        match joined.last_mut() {
            Some(last) if !last.cut && !next.cut && next.start <= last.end + 0.2 => {
                last.end = last.end.max(next.end);
                last.to = next.to;
            }
            _ => joined.push(next),
        }
    }
    let mut path = vec![framings[0]; n];
    let (mut pans, mut cuts) = (0, 0);
    let mut value = framings[0];
    let mut index = 0;
    for (i, slot) in path.iter_mut().enumerate() {
        let t = seconds(i);
        while index < joined.len()
            && t >= joined[index].end - 1e-9
            && !(joined[index].cut && t < joined[index].start)
        {
            value = joined[index].to;
            index += 1;
        }
        *slot = match joined.get(index) {
            Some(m) if !m.cut && t > m.start => {
                let time = m.end - m.start;
                let ramp = ramp_for((m.to - m.from).abs(), time, limits.accel * window);
                m.from + (m.to - m.from) * profile((t - m.start) / time, ramp)
            }
            _ => value,
        };
    }
    for m in &joined {
        match m.cut {
            true => cuts += 1,
            false => pans += 1,
        }
    }
    (path, pans, cuts)
}

/// The frame's middle over one shot.
fn plan(frames: &[Seen], window: [f64; 2], fps: f64, smooth: f64) -> Planned {
    let limits = Limits::of(smooth);
    let n = frames.len();
    let confidence = frames.iter().map(|f| f.confidence).sum::<f64>() / n.max(1) as f64;
    let two = frames.iter().filter(|f| f.two).count() * 3 > n;
    let middle: Vec<[f64; 2]> = frames
        .iter()
        .map(|f| [(f.lo[0] + f.hi[0]) / 2.0, (f.lo[1] + f.hi[1]) / 2.0])
        .collect();
    let mut planned = Planned {
        centres: middle.clone(),
        behaviour: Behaviour::Centred,
        pans: 0,
        cuts: 0,
        confidence: (confidence * 1000.0).round() / 1000.0,
        inside: 0.0,
        two,
    };
    if confidence >= NO_SUBJECT {
        let sure: Vec<bool> = frames.iter().map(|f| f.confidence >= UNSURE).collect();
        let mut axes = [(Vec::new(), 0, 0), (Vec::new(), 0, 0)];
        for (a, slot) in axes.iter_mut().enumerate() {
            let window = window[a];
            // The subject's size along the axis, as most frames have it.
            let mut sizes: Vec<f64> = frames
                .iter()
                .filter(|f| f.confidence >= UNSURE)
                .map(|f| f.area[a + 2] - f.area[a])
                .collect();
            let size = if sizes.is_empty() {
                0.0
            } else {
                median(&mut sizes)
            };
            let room = (window / 2.0 - size / 2.0 - 0.04 * window).max(0.03 * window);
            let zone = (limits.dead_zone * window).min(room);
            let want: Vec<f64> = frames
                .iter()
                .map(|f| match a {
                    0 => f.centre[0],
                    // A tall subject (a person from the chest up) sits a
                    // little above the middle, its top kept in.
                    _ => {
                        let tall = f.area[3] - f.area[1] > 0.35 * window;
                        let lowered = f.centre[1] + if tall { 0.08 * window } else { 0.0 };
                        lowered.min(f.area[1] + window / 2.0 - 0.03 * window)
                    }
                })
                .collect();
            let lo: Vec<f64> = frames.iter().map(|f| f.lo[a]).collect();
            let hi: Vec<f64> = frames.iter().map(|f| f.hi[a]).collect();
            *slot = axis(&want, &sure, (&lo, &hi), window, zone, fps, &limits);
        }
        let [(xs, px, cx), (ys, py, cy)] = axes;
        planned.centres = xs.into_iter().zip(ys).map(|(x, y)| [x, y]).collect();
        planned.pans = px.max(py);
        planned.cuts = cx.max(cy);
        planned.behaviour = match (planned.pans, planned.cuts) {
            (0, 0) => Behaviour::Locked,
            (0, _) => Behaviour::Cut,
            _ => Behaviour::Pan,
        };
    }
    // Frames whose subject is inside what is kept (a box larger than the
    // frame counts when the frame is inside it).
    let inside = frames
        .iter()
        .zip(&planned.centres)
        .filter(|(f, c)| {
            (0..2).all(|a| {
                let (lo, hi) = (c[a] - window[a] / 2.0, c[a] + window[a] / 2.0);
                let overlap = hi.min(f.area[a + 2]) - lo.max(f.area[a]);
                overlap >= 0.9 * (f.area[a + 2] - f.area[a]).min(window[a]) - 1.0
            })
        })
        .count();
    planned.inside = (inside as f64 / n.max(1) as f64 * 1000.0).round() / 1000.0;
    planned
}

/// One clip's analysis, and where it plays.
struct Analysed<'t> {
    clip: &'t Clip,
    kept: Kept,
}

impl Analysed<'_> {
    /// The subject on screen at output `frame`, in source pixels, and the
    /// shot of the file it is in.
    fn at(&self, frame: i64, fps: FrameRate) -> (Option<super::subject::Seen>, usize) {
        let time = self.clip.source_time(frame, fps).0;
        let shot = self.kept.cuts.partition_point(|&cut| cut <= time + 1000);
        let seen = &self.kept.seen;
        let shot_of = |i: usize| {
            self.kept
                .cuts
                .partition_point(|&cut| cut <= seen[i].time + 1000)
        };
        let after = seen.partition_point(|s| s.time <= time + 1000);
        let candidates = [after.checked_sub(1), (after < seen.len()).then_some(after)];
        let best = candidates
            .into_iter()
            .flatten()
            .filter(|&i| shot_of(i) == shot)
            .min_by_key(|&i| (seen[i].time - time).abs());
        (best.map(|i| seen[i]), shot)
    }
}

/// What a reframe shows on one frame, for a picture of it: the frame
/// kept and the subject's box, in pixels of the project's canvas.
#[derive(Clone, Debug)]
pub struct Look {
    pub frame: i64,
    pub shot: usize,
    pub window: [f64; 4],
    pub subject: [f64; 4],
}

/// A reframe and what it shows, frame by frame.
pub struct Planning {
    pub reframe: Reframe,
    pub looks: Vec<Look>,
    /// The timeline the frame moves over: the project (as the variant's
    /// operations change it) at its own size.
    pub timeline: Timeline,
}

/// Plans `request` for the project at `path` (as `project` has it).
pub fn reframe(project: &Project, path: &Path, request: &ReframeRequest) -> Result<Reframe> {
    Ok(planning(project, path, request)?.reframe)
}

/// [`reframe`], with what it shows.
pub fn planning(project: &Project, path: &Path, request: &ReframeRequest) -> Result<Planning> {
    let mut changed = match &request.variant {
        Some(name) => {
            dukcut_core::timeline::variant::project(project, name, &crate::edits::Media::new(path))
                .map_err(|issues| {
                    anyhow::anyhow!(
                        "variant {name} is not valid: {}",
                        issues
                            .first()
                            .map_or(String::new(), |issue| issue.message.clone())
                    )
                })?
        }
        None => project.clone(),
    };
    let variant = request
        .variant
        .as_ref()
        .map(|name| project.variants[name].clone());
    let (width, height) = (changed.output.width as f64, changed.output.height as f64);
    // The clips: those asked, or every video clip of the timeline.
    let timeline = resolved(&changed, path)?;
    let ids: Vec<String> = match request.clips.is_empty() {
        false => request.clips.clone(),
        true => timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .filter(|clip| {
                clip.media()
                    .is_some_and(|m| m.picture.is_some() && !m.still)
            })
            .map(|clip| clip.id.clone())
            .collect(),
    };
    if ids.is_empty() {
        bail!("the project plays no video footage to reframe");
    }
    for id in &ids {
        footage(&timeline, id)?;
    }
    // Without a variant the clip's own picture moves on the canvas: one
    // shown whole (`contain`) is made to cover it first.
    let mut covered = Vec::new();
    if variant.is_none() {
        for id in &ids {
            let clip = footage(&timeline, id)?;
            let (sw, sh) = clip.media().and_then(|m| m.picture).expect("footage");
            let aspect = (sw as f64 / sh as f64) / (width / height);
            if clip.fit == Fit::Contain && (aspect - 1.0).abs() > 0.01 {
                covered.push(id.clone());
            }
        }
        for clip in changed.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if covered.contains(&clip.id) {
                clip.fit = Fit::Cover;
            }
        }
    }
    let timeline = match covered.is_empty() {
        true => timeline,
        false => resolved(&changed, path)?,
    };
    let fps = timeline.fps;
    let mut analysed = Vec::new();
    let mut cached = true;
    for id in &ids {
        let clip = footage(&timeline, id)?;
        let media = clip.media().expect("footage");
        let times: Vec<_> = (clip.start_frame..clip.end_frame)
            .map(|f| clip.source_time(f, fps))
            .collect();
        let from = *times.iter().min().expect("a frame");
        let to = *times.iter().max().expect("a frame");
        let (kept, was) = subjects(&media.path, from, to)?;
        cached &= was;
        analysed.push(Analysed { clip, kept });
    }
    // The frame kept, in the project's canvas pixels.
    let window = match &variant {
        Some(v) => {
            if v.fit == VariantFit::Contain {
                bail!(
                    "the variant shows the whole picture (`fit: contain`): there is no crop to place"
                );
            }
            let k = (v.width as f64 / width).max(v.height as f64 / height);
            [v.width as f64 / k, v.height as f64 / k]
        }
        None => [width, height],
    };
    // Where the subject is on the canvas on one frame of a clip, and where
    // the frame may go.
    let seen_at = |which: &Analysed, frame: i64| -> (Seen, usize) {
        let placed = Placed::of(which.clip, frame, &timeline, true);
        let (found, shot) = which.at(frame, fps);
        let (lo, hi) = match variant {
            Some(_) => (
                [window[0] / 2.0, window[1] / 2.0],
                [width - window[0] / 2.0, height - window[1] / 2.0],
            ),
            None => {
                let (w, h) = (placed.size.0 / 2.0, placed.size.1 / 2.0);
                let corners = [C(-w, -h), C(w, -h), C(w, h), C(-w, h)]
                    .map(|c| placed.to_canvas(c.add(placed.origin)));
                let bound = |a: usize, f: fn(f64, f64) -> f64, from: f64| {
                    corners
                        .iter()
                        .map(|c| if a == 0 { c.0 } else { c.1 })
                        .fold(from, f)
                };
                let mut lo = [0.0; 2];
                let mut hi = [0.0; 2];
                for (a, size) in [width, height].into_iter().enumerate() {
                    let (l, r) = (bound(a, f64::min, f64::MAX), bound(a, f64::max, f64::MIN));
                    (lo[a], hi[a]) = match r - l >= size - 1e-6 {
                        true => (l + size / 2.0, r - size / 2.0),
                        false => (size / 2.0, size / 2.0),
                    };
                }
                (lo, hi)
            }
        };
        let seen = match found {
            Some(found) => {
                let to = |p: [f64; 2]| {
                    let q = placed.to_canvas(C(p[0], p[1]));
                    [q.0, q.1]
                };
                let corners = [
                    to([found.area[0], found.area[1]]),
                    to([found.area[2], found.area[1]]),
                    to([found.area[2], found.area[3]]),
                    to([found.area[0], found.area[3]]),
                ];
                let area = [
                    corners.iter().map(|c| c[0]).fold(f64::MAX, f64::min),
                    corners.iter().map(|c| c[1]).fold(f64::MAX, f64::min),
                    corners.iter().map(|c| c[0]).fold(f64::MIN, f64::max),
                    corners.iter().map(|c| c[1]).fold(f64::MIN, f64::max),
                ];
                Seen {
                    area,
                    centre: to(found.centre),
                    confidence: found.confidence,
                    two: found.other.is_some(),
                    lo,
                    hi,
                }
            }
            None => {
                let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
                Seen {
                    area: [c[0], c[1], c[0], c[1]],
                    centre: c,
                    confidence: 0.0,
                    two: false,
                    lo,
                    hi,
                }
            }
        };
        (seen, shot)
    };
    // The runs of frames that make each path, by clip and shot.
    struct Run {
        clip: usize,
        frames: Vec<i64>,
        seen: Vec<Seen>,
    }
    let mut runs: Vec<Run> = Vec::new();
    let mut push = |clip: usize,
                    shot: usize,
                    frame: i64,
                    seen: Seen,
                    last: &mut Option<(usize, usize, i64)>| {
        let same = *last == Some((clip, shot, frame - 1));
        if !same {
            runs.push(Run {
                clip,
                frames: Vec::new(),
                seen: Vec::new(),
            });
        }
        let run = runs.last_mut().expect("a run");
        run.frames.push(frame);
        run.seen.push(seen);
        *last = Some((clip, shot, frame));
    };
    let mut last = None;
    match variant {
        // One frame over the whole timeline: the top clip asked for on
        // each frame.
        Some(_) => {
            for frame in 0..timeline.frames {
                let top = analysed
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.clip.start_frame <= frame && frame < a.clip.end_frame)
                    .max_by_key(|(_, a)| {
                        timeline
                            .tracks
                            .iter()
                            .position(|t| t.clips.iter().any(|c| c.id == a.clip.id))
                    });
                if let Some((index, which)) = top {
                    let (seen, shot) = seen_at(which, frame);
                    push(index, shot, frame, seen, &mut last);
                }
            }
        }
        None => {
            for (index, which) in analysed.iter().enumerate() {
                for frame in which.clip.start_frame..which.clip.end_frame {
                    let (seen, shot) = seen_at(which, frame);
                    push(index, shot, frame, seen, &mut last);
                }
            }
        }
    }
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let round = |v: f64| (v * 1e4).round() / 1e4;
    let mut reframe = Reframe {
        covered,
        cached,
        ..Reframe::default()
    };
    let mut looks = Vec::new();
    // Per run: the plan, its shot, and the frame's middle on each frame.
    let mut centres: Vec<(usize, i64, [f64; 2])> = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        let planned = plan(&run.seen, window, fps.as_f64(), request.smooth);
        let clip = analysed[run.clip].clip;
        let fraction = |frame: i64, c: [f64; 2]| -> [f64; 2] {
            match variant {
                Some(_) => [round(c[0] / width), round(c[1] / height)],
                None => {
                    let placed = Placed::of(clip, frame, &timeline, true);
                    let (sw, sh) = clip.media().and_then(|m| m.picture).expect("footage");
                    let p = placed.to_source(C(c[0], c[1]));
                    [round(p.0 / sw as f64), round(p.1 / sh as f64)]
                }
            }
        };
        let times: Vec<f64> = run.frames.iter().map(|&f| seconds(f)).collect();
        let values: Vec<Vec<f64>> = planned.centres.iter().map(|c| c.to_vec()).collect();
        let path = thin(&times, &values, &[1.0, 1.0])
            .into_iter()
            .map(|i| ReframeKey {
                time: round(times[i]),
                at: fraction(run.frames[i], planned.centres[i]),
            })
            .collect::<Vec<_>>();
        let path = match planned.behaviour {
            Behaviour::Locked | Behaviour::Centred => path[..1].to_vec(),
            _ => path,
        };
        reframe.shots.push(ReframeShot {
            clip: clip.id.clone(),
            start: round(seconds(run.frames[0])),
            end: round(seconds(run.frames[run.frames.len() - 1] + 1)),
            behaviour: planned.behaviour,
            confidence: planned.confidence,
            low: planned.confidence < LOW_CONFIDENCE || planned.inside < 0.9,
            inside: planned.inside,
            path,
            pans: planned.pans,
            cuts: planned.cuts,
            two: planned.two,
        });
        for ((&frame, seen), c) in run.frames.iter().zip(&run.seen).zip(&planned.centres) {
            looks.push(Look {
                frame,
                shot: index,
                window: [
                    c[0] - window[0] / 2.0,
                    c[1] - window[1] / 2.0,
                    c[0] + window[0] / 2.0,
                    c[1] + window[1] / 2.0,
                ],
                subject: seen.area,
            });
            centres.push((run.clip, frame, *c));
        }
    }
    // What is written.
    match &variant {
        Some(v) => {
            let k = (v.width as f64 / width).max(v.height as f64 / height);
            let over = [width * k - v.width as f64, height * k - v.height as f64];
            let before = match &v.focus {
                Animated::Fixed(focus) => *focus,
                Animated::Keys(_) => MIDDLE,
            };
            let mut values = vec![before; timeline.frames as usize];
            for &(_, frame, c) in &centres {
                values[frame as usize] = [0, 1].map(|a| {
                    let room = [width, height][a] - window[a];
                    match room > 1e-6 {
                        true => ((c[a] - window[a] / 2.0) / room).clamp(0.0, 1.0),
                        false => before[a],
                    }
                });
            }
            reframe.paths.push(ReframePath {
                clip: None,
                origin: 0,
                frames: (0..timeline.frames).collect(),
                times: (0..timeline.frames).map(seconds).collect(),
                values,
                tolerance: over.map(|o| if o > 1e-6 { 0.5 / o } else { 1.0 }),
            });
        }
        None => {
            for (index, which) in analysed.iter().enumerate() {
                let clip = which.clip;
                let mut path = ReframePath {
                    clip: Some(clip.id.clone()),
                    origin: clip.start_frame,
                    tolerance: [1.0 / width, 1.0 / height],
                    ..ReframePath::default()
                };
                for &(_, frame, c) in centres.iter().filter(|(i, _, _)| *i == index) {
                    let own = clip
                        .position
                        .at(clip.local_seconds(frame, fps))
                        .unwrap_or([0.0, 0.0]);
                    path.frames.push(frame);
                    path.times.push(seconds(frame));
                    path.values.push([
                        own[0] + (width - 2.0 * c[0]) / width,
                        own[1] + (height - 2.0 * c[1]) / height,
                    ]);
                }
                reframe.paths.push(path);
            }
        }
    }
    Ok(Planning {
        reframe,
        looks,
        timeline,
    })
}

/// A contact sheet of a plan: frames of the whole picture with the frame
/// kept drawn in white and the subject found in yellow, labelled with the
/// time, the shot's behaviour and its confidence. A few frames a shot (its
/// middle; its start and end too when it moves), at most `most`.
pub fn sheet(planning: &Planning, most: usize, cell_width: u32) -> Result<crate::image::Image> {
    let timeline = &planning.timeline;
    let shots = &planning.reframe.shots;
    let mut picked: Vec<&Look> = Vec::new();
    for (index, shot) in shots.iter().enumerate() {
        let looks: Vec<&Look> = planning.looks.iter().filter(|l| l.shot == index).collect();
        if looks.is_empty() {
            continue;
        }
        let at = match shot.behaviour {
            Behaviour::Locked | Behaviour::Centred => vec![looks.len() / 2],
            _ => vec![0, looks.len() / 2, looks.len() - 1],
        };
        picked.extend(at.into_iter().map(|i| looks[i]));
    }
    if picked.len() > most {
        let count = picked.len();
        picked = (0..most).map(|i| picked[i * count / most]).collect();
    }
    if picked.is_empty() {
        bail!("nothing to show");
    }
    let columns = picked.len().clamp(1, 4) as u32;
    let first = crate::stills::frame(timeline, picked[0].frame, Some(cell_width))?;
    let (w, h) = (first.width, first.height);
    let gutter = 4;
    let rows = (picked.len() as u32).div_ceil(columns);
    let mut image = crate::image::Image::new(
        columns * (w + gutter) + gutter,
        rows * (h + gutter) + gutter,
        [40, 40, 40],
    );
    let k = w as f64 / timeline.width as f64;
    for (n, look) in picked.iter().enumerate() {
        let mut cell = crate::stills::frame(timeline, look.frame, Some(cell_width))?;
        cell.outline(look.subject.map(|v| v * k), 1, [255, 220, 0]);
        cell.outline(look.window.map(|v| v * k), 2, [255, 255, 255]);
        let shot = &shots[look.shot];
        let word = match shot.behaviour {
            Behaviour::Locked => "locked",
            Behaviour::Pan => "pan",
            Behaviour::Cut => "cut",
            Behaviour::Centred => "centred",
        };
        let (x, y) = (
            gutter + (n as u32 % columns) * (w + gutter),
            gutter + (n as u32 / columns) * (h + gutter),
        );
        image.paste(&cell, x, y);
        let time = timeline.fps.frame_time(look.frame).as_secs_f64();
        let label = format!(
            "{time:.2}s {word} {:.2}{}",
            shot.confidence,
            if shot.low { " low" } else { "" }
        );
        image.label(x, y, &label, (w / 240).max(1));
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(x: f64, confidence: f64) -> Seen {
        Seen {
            area: [x - 20.0, 100.0, x + 20.0, 200.0],
            centre: [x, 150.0],
            confidence,
            two: false,
            lo: [150.0, 300.0],
            hi: [1050.0, 300.0],
        }
    }

    #[test]
    fn a_still_subject_is_locked_and_a_jump_cuts() {
        let still: Vec<Seen> = (0..120)
            .map(|i| seen(500.0 + (i % 3) as f64 * 4.0, 0.8))
            .collect();
        let planned = plan(&still, [300.0, 600.0], 30.0, 0.5);
        assert_eq!(planned.behaviour, Behaviour::Locked);
        assert!(planned.centres.iter().all(|c| *c == planned.centres[0]));
        let jump: Vec<Seen> = (0..120)
            .map(|i| seen(if i < 60 { 300.0 } else { 900.0 }, 0.8))
            .collect();
        let planned = plan(&jump, [300.0, 600.0], 30.0, 0.5);
        assert_eq!((planned.behaviour, planned.cuts), (Behaviour::Cut, 1));
        assert_eq!(planned.centres[59][0], 300.0);
        assert_eq!(planned.centres[60][0], 900.0);
        assert_eq!(planned.inside, 1.0);
    }

    #[test]
    fn nothing_clear_stays_in_the_middle() {
        let unsure: Vec<Seen> = (0..60)
            .map(|i| seen(200.0 + i as f64 * 10.0, 0.05))
            .collect();
        let planned = plan(&unsure, [300.0, 600.0], 30.0, 0.5);
        assert_eq!(planned.behaviour, Behaviour::Centred);
        assert_eq!(planned.centres[30], [600.0, 300.0]);
    }

    #[test]
    fn the_profile_ramps_within_its_limits() {
        assert_eq!(profile(0.0, 0.3), 0.0);
        assert!((profile(1.0, 0.3) - 1.0).abs() < 1e-12);
        assert!((profile(0.5, 0.5) - 0.5).abs() < 1e-12);
        let (time, ramp) = timing(600.0, 300.0, 600.0);
        assert!((time - 2.5).abs() < 1e-9 && (ramp - 0.2).abs() < 1e-9);
    }
}
