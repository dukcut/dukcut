//! Where a clip's sound starts or stops without a fade, and whether it
//! clicks there.

use std::ops::Range;

use dukcut_core::project::CheckRule;
use dukcut_core::{Clip, Timeline};

use super::limits::EDGE_RMS;
use super::scope::{scopes, source_span};
use super::{Finding, number};

/// A clip edge where sound starts or stops without a fade.
pub(super) struct Edge {
    pub(super) frame: i64,
    clip: String,
    id: String,
    track: String,
    starts: bool,
    /// The clip on the other side plays the same recording.
    same_recording: bool,
    /// A clip with a picture touches it on the other side.
    picture_neighbour: Option<String>,
    /// For a clip that starts: the clip whose sound stops there on the
    /// same track, also without a fade. The cut is one edge of both.
    after: Option<String>,
}

/// Every hard edge of a clip's sound inside `frames`, compositions included.
pub(super) fn hard_edges(timeline: &Timeline, frames: &Range<i64>) -> Vec<Edge> {
    let fps = timeline.fps;
    let tolerance = 1.5 / fps.as_f64();
    let mut edges = Vec::new();
    for scope in scopes(timeline, frames.clone()) {
        for track in &scope.timeline.tracks {
            // A cut whose sound crosses over or splits does not click there.
            let cuts = track.audio_cuts(fps);
            for (index, clip) in track.clips.iter().enumerate() {
                if !clip.plays_audio() {
                    continue;
                }
                let span = source_span(clip, fps);
                let previous = index
                    .checked_sub(1)
                    .map(|i| &track.clips[i])
                    .filter(|other| other.end_frame == clip.start_frame);
                let next = track
                    .clips
                    .get(index + 1)
                    .filter(|other| other.start_frame == clip.end_frame);
                // Whether `other` plays the same recording, and on from
                // where this clip leaves it.
                let relation = |other: Option<&Clip>, before: bool| -> (bool, bool) {
                    let (Some(other), Some((asset, from, to, _))) = (other, &span) else {
                        return (false, false);
                    };
                    match source_span(other, fps) {
                        Some((other_asset, a, b, _)) if other_asset == *asset => {
                            let gap = match before {
                                true => b - from,
                                false => a - to,
                            };
                            (true, gap.abs() <= tolerance)
                        }
                        _ => (false, false),
                    }
                };
                let neighbour = |other: Option<&Clip>| {
                    other
                        .filter(|other| other.shows_picture() && clip.shows_picture())
                        .map(|other| other.id.clone())
                };
                let (same_before, continues_before) = relation(previous, true);
                let (same_after, continues_after) = relation(next, false);
                let start = clip.start_frame + scope.offset;
                let end = clip.end_frame + scope.offset;
                let path = format!("{}{}", scope.prefix, clip.id);
                if clip.fade_in == 0
                    && clip.transition.is_none()
                    && cuts[index].is_none()
                    && !continues_before
                    && start > 0
                {
                    edges.push(Edge {
                        frame: start,
                        clip: path.clone(),
                        id: clip.id.clone(),
                        track: track.id.clone(),
                        starts: true,
                        same_recording: same_before,
                        picture_neighbour: neighbour(previous),
                        after: None,
                    });
                }
                let next_fades = next.is_some_and(|next| next.transition.is_some())
                    || cuts.get(index + 1).is_some_and(Option::is_some);
                if clip.fade_out == 0 && !next_fades && !continues_after {
                    edges.push(Edge {
                        frame: end,
                        clip: path,
                        id: clip.id.clone(),
                        track: track.id.clone(),
                        starts: false,
                        same_recording: same_after,
                        picture_neighbour: neighbour(next),
                        after: None,
                    });
                }
            }
        }
    }
    one_per_cut(edges, timeline, frames)
}

/// The edges a player does not start or stop at anyway, in time order,
/// with each cut where one clip stops and the next starts on a track told
/// of once.
fn one_per_cut(mut edges: Vec<Edge>, timeline: &Timeline, frames: &Range<i64>) -> Vec<Edge> {
    // Where the video starts or ends, a player starts or stops anyway.
    edges.retain(|edge| {
        frames.start < edge.frame && edge.frame <= frames.end && edge.frame < timeline.frames
    });
    edges.sort_by_key(|edge| edge.frame);
    edges.dedup_by_key(|edge| (edge.frame, edge.starts, edge.track.clone()));
    // Where one clip stops and the next starts on a track, the cut is one
    // edge: the one that starts tells of both.
    let stopping: Vec<(i64, String, String)> = edges
        .iter()
        .filter(|edge| !edge.starts)
        .map(|edge| (edge.frame, edge.track.clone(), edge.id.clone()))
        .collect();
    let mut joined = Vec::new();
    for edge in &mut edges {
        if edge.starts
            && let Some((_, _, id)) = stopping
                .iter()
                .find(|(frame, track, _)| *frame == edge.frame && *track == edge.track)
        {
            edge.after = Some(id.clone());
            joined.push((edge.frame, edge.track.clone()));
        }
    }
    edges.retain(|edge| edge.starts || !joined.contains(&(edge.frame, edge.track.clone())));
    edges
}

/// RMS and mean step between samples of one stretch of interleaved stereo.
fn measure(samples: &[f32]) -> (f64, f64) {
    let pairs = samples.as_chunks::<2>().0;
    if pairs.is_empty() {
        return (0.0, 0.0);
    }
    let rms = (pairs
        .iter()
        .map(|p| (p[0] as f64).powi(2).max((p[1] as f64).powi(2)))
        .sum::<f64>()
        / pairs.len() as f64)
        .sqrt();
    let slope = pairs
        .windows(2)
        .map(|w| ((w[1][0] - w[0][0]).abs() as f64).max((w[1][1] - w[0][1]).abs() as f64))
        .sum::<f64>()
        / (pairs.len().max(2) - 1) as f64;
    (rms, slope)
}

fn db(amplitude: f64) -> f64 {
    (20.0 * amplitude.max(1e-6).log10()).max(-120.0)
}

/// Whether the sound clicks at `edge`, from the 10 ms `before` and `after`
/// it: a finding when it does.
pub(super) fn abrupt(
    edge: &Edge,
    before: &[f32],
    after: &[f32],
    fps: dukcut_core::FrameRate,
) -> Option<Finding> {
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let ((rms_before, slope_before), (rms_after, slope_after)) = (measure(before), measure(after));
    let (own, other) = match (edge.starts, &edge.after) {
        (true, Some(_)) => (rms_after.max(rms_before), rms_after.min(rms_before)),
        (true, None) => (rms_after, rms_before),
        (false, _) => (rms_before, rms_after),
    };
    if own < EDGE_RMS {
        return None;
    }
    let step = match (before.len() >= 2, after.len() >= 2) {
        (true, true) => {
            let (l, r) = (before[before.len() - 2], before[before.len() - 1]);
            ((after[0] - l).abs() as f64).max((after[1] - r).abs() as f64)
        }
        _ => 0.0,
    };
    let slope = slope_before.max(slope_after);
    let change = db(own) - db(other);
    let abrupt = match edge.same_recording {
        true => step > 0.1 && step > 8.0 * slope,
        false => change >= 20.0 || (step > 0.05 && step > 4.0 * slope),
    };
    if !abrupt {
        return None;
    }
    let at = seconds(edge.frame);
    let (verb, field) = match edge.starts {
        true => ("starts", "fade_in"),
        false => ("stops", "fade_out"),
    };
    let hint = fix(edge, field, fps);
    let what = match edge.same_recording {
        true => format!("the cut jumps by {step:.2} in one sample within one recording"),
        false => format!(
            "{:.1} dBFS against {:.1} dBFS across the cut, a jump of {step:.2} in one sample",
            db(own),
            db(other)
        ),
    };
    let start = match edge.starts {
        true => at,
        false => ((at - 0.01) * 1000.0).round() / 1000.0,
    };
    Some(
    Finding::new(
        CheckRule::AbruptAudio,
        start,
        start + 0.01,
        match &edge.after {
            Some(before) => format!(
                "the sound changes at the cut {before}|{} without a fade ({what}): it may click",
                edge.id
            ),
            None => format!(
                "clip {}'s sound {verb} without a fade ({what}): it may click",
                edge.id
            ),
        },
        hint,
    )
    .about(edge.clip.clone(), &edge.track)
    )
}

/// How to soften `edge`: a fade of `field`, or a dissolve.
fn fix(edge: &Edge, field: &str, fps: dukcut_core::FrameRate) -> String {
    match &edge.picture_neighbour {
        // A fade would also dim the picture at a cut between two
        // pictures; a dissolve of two frames crosses both over.
        Some(neighbour) => {
            let incoming = match edge.starts {
                true => &edge.id,
                false => neighbour,
            };
            format!(
                "cross the sound over, leaving the picture cut: {{\"op\":\"set\",\"clip\":\"{incoming}\",\"fields\":{{\"audio.crossfade\":0.02}}}} (or every cut of the track: {{\"op\":\"set_track\",\"track\":\"{}\",\"fields\":{{\"audio.crossfade\":0.01}}}}), or a {}s dissolve",
                edge.track,
                number(2.0 / fps.as_f64())
            )
        }
        None => match &edge.after {
            Some(before) => format!(
                "cross the sound over: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"audio.crossfade\":0.02}}}} (or every cut of the track: {{\"op\":\"set_track\",\"track\":\"{}\",\"fields\":{{\"audio.crossfade\":0.01}}}}), or fade both: fade_out 0.03 on {before} and fade_in 0.03 on {}",
                edge.id, edge.track, edge.id
            ),
            None => format!(
                "fade it: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"{field}\":0.03}}}}",
                edge.id
            ),
        },
    }
}
