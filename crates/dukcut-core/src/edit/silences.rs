//! `cut_silences`: cutting the stretches where what is heard is silent.

use std::collections::BTreeSet;

use super::cuts::cut_seconds;
use super::lookup::{locate, track_scope, unknown_asset, unknown_track};
use super::{Context, EPSILON, EditError, tidy};
use crate::marker::{self, Span};
use crate::project::{Animated, Clip, Project};

/// What `cut_silences` listens to, and how.
pub(super) struct Listen<'a> {
    pub track: Option<&'a str>,
    pub clips: &'a [String],
    pub min: f64,
    pub keep: f64,
    pub threshold_db: f64,
    pub range: Option<&'a Span>,
}

/// How one clip's sound decides where the timeline is silent.
enum Heard {
    /// It plays no sound, so it decides nothing: its time counts as if
    /// it were not there.
    Not(&'static str),
    /// Its sound cannot be followed exactly to the timeline: nothing in
    /// its time is cut.
    Unknown(&'static str),
    /// Silent in these stretches of the timeline, in order.
    Silent(Vec<(f64, f64)>),
}

/// `cut_silences`.
pub(super) fn cut_silences(
    project: &mut Project,
    context: &dyn Context,
    listen: &Listen,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let Listen {
        track,
        clips,
        min,
        keep,
        threshold_db,
        range,
    } = *listen;
    for (name, value) in [("min", min), ("keep", keep)] {
        if !(value.is_finite() && value >= 0.0) {
            return Err(EditError::new(format!(
                "{name} is {value}, must be 0 or more seconds"
            )));
        }
    }
    if !threshold_db.is_finite() {
        return Err(EditError::new(format!(
            "threshold_db is {threshold_db}, must be a level in dB such as -35"
        )));
    }
    let chosen = chosen(project, track, clips)?;
    let named = track.is_some() || !clips.is_empty();
    // Each clip listened to, by what it plays.
    let mut silent: Vec<(&Clip, Vec<(f64, f64)>)> = Vec::new();
    let mut unknown: Vec<(&Clip, &str)> = Vec::new();
    let mut deaf: Vec<(&Clip, &str)> = Vec::new();
    for &(t, c) in &chosen {
        let clip = &project.tracks[t].clips[c];
        match heard(project, context, clip, threshold_db)? {
            Heard::Silent(stretches) => silent.push((clip, stretches)),
            Heard::Unknown(why) => unknown.push((clip, why)),
            Heard::Not(why) => deaf.push((clip, why)),
        }
    }
    let quiet = quiet_stretches(&silent, &unknown);
    let within = range
        .map(|range| marker::span_seconds(range, &marker::place(project, None)))
        .transpose()?;
    let end = project
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .map(Clip::end)
        .fold(0.0, f64::max);
    let fps = project.output.fps;
    let at_frame = |frame: i64| tidy(fps.frame_time(frame).as_secs_f64());
    let nearest = |seconds: f64| crate::Time::from_secs_f64(seconds).round_to_frame(fps);
    let frame_after = |seconds: f64| {
        let frame = nearest(seconds);
        match at_frame(frame) < seconds - 1e-6 {
            true => frame + 1,
            false => frame,
        }
    };
    let frame_before = |seconds: f64| {
        let frame = nearest(seconds);
        match at_frame(frame) > seconds + 1e-6 {
            true => frame - 1,
            false => frame,
        }
    };
    let one_frame = at_frame(1);
    let mut ranges: Vec<[f64; 2]> = Vec::new();
    for (from, to) in quiet {
        let (from, to) = match within {
            Some((start, stop)) => (from.max(start), to.min(stop)),
            None => (from, to),
        };
        if to - from < min.max(EPSILON) - EPSILON {
            continue;
        }
        // Dead air before everything or after everything goes whole.
        let (first, last) = (from <= EPSILON, to >= end - EPSILON);
        if first && last {
            return Err(EditError::new(format!(
                "everything listened to is silent below {threshold_db} dB: cutting it would leave nothing"
            ))
            .hint("lower threshold_db (e.g. -50) so that quiet sound counts as sound"));
        }
        let cut_from = match first {
            true => from,
            false => at_frame(frame_after(from + keep)),
        };
        let cut_to = match last {
            true => to,
            false => at_frame(frame_before(to - keep)),
        };
        if cut_to - cut_from >= one_frame - 1e-6 {
            ranges.push([cut_from, cut_to]);
        }
    }
    if !unknown.is_empty() {
        let names: Vec<String> = unknown
            .iter()
            .map(|(clip, why)| format!("{} ({why})", clip.id))
            .collect();
        notes.push(format!(
            "not listened to, so not cut into: {}",
            names.join(", ")
        ));
    }
    if named && !deaf.is_empty() {
        let names: Vec<String> = deaf
            .iter()
            .map(|(clip, why)| format!("{} ({why})", clip.id))
            .collect();
        notes.push(format!(
            "play no sound, so decide nothing: {}",
            names.join(", ")
        ));
    }
    if ranges.is_empty() {
        return Err(EditError::new(format!(
            "no silence to cut: none of {min}s or more below {threshold_db} dB inside the clips listened to{}",
            match within {
                Some(_) => " in that range",
                None => "",
            }
        ))
        .hint("lower min, or raise threshold_db (e.g. -30) so that quieter sound counts as silence"));
    }
    let total: f64 = ranges.iter().map(|[from, to]| to - from).sum();
    let count = ranges.len();
    cut_seconds(project, &ranges, notes)?;
    notes.push(format!(
        "cut {count} silence{}, {total:.3}s",
        if count == 1 { "" } else { "s" }
    ));
    Ok(())
}

/// The clips listened to, as their track and place on the project's
/// timeline.
fn chosen(
    project: &Project,
    track: Option<&str>,
    clips: &[String],
) -> Result<Vec<(usize, usize)>, EditError> {
    let elsewhere = |what: String, scope: &str| {
        EditError::new(format!(
            "{what} is in composition {scope}; cut_silences cuts the project's timeline"
        ))
        .hint("name a track or clips of the project's own tracks")
    };
    let all = |t: usize| (0..project.tracks[t].clips.len()).map(move |c| (t, c));
    match (track, clips.is_empty()) {
        (Some(_), false) => Err(EditError::new(
            "cut_silences takes a track or clips, not both",
        )),
        (Some(id), true) => match project.tracks.iter().position(|t| t.id == id) {
            Some(t) => Ok(all(t).collect()),
            None => match track_scope(project, id)? {
                Some(scope) => Err(elsewhere(format!("track {id}"), &scope)),
                None => Err(unknown_track(project, id)),
            },
        },
        (None, false) => clips
            .iter()
            .map(|id| match locate(project, id)? {
                (None, t, c) => Ok((t, c)),
                (Some(scope), _, _) => Err(elsewhere(format!("clip {id}"), &scope)),
            })
            .collect(),
        (None, true) => {
            // A ducked track is music or ambience under the voice.
            let listened: Vec<(usize, usize)> = (0..project.tracks.len())
                .filter(|&t| project.tracks[t].duck.is_none())
                .flat_map(all)
                .collect();
            match project.tracks.iter().all(|t| t.duck.is_some()) && !project.tracks.is_empty() {
                true => Err(EditError::new(
                    "every track ducks, so there is no voice to listen to",
                )
                .hint(r#"name the track to listen to, e.g. {"op": "cut_silences", "track": "voice"}"#)),
                false => Ok(listened),
            }
        }
    }
}

/// How `clip` decides where the timeline is silent.
fn heard(
    project: &Project,
    context: &dyn Context,
    clip: &Clip,
    threshold_db: f64,
) -> Result<Heard, EditError> {
    if clip.mute {
        return Ok(Heard::Not("muted"));
    }
    // A constant speed, forwards or backwards, maps the source's seconds
    // to the timeline's in a straight line; a ramp is left alone.
    match clip.speed {
        Animated::Fixed(0.0) => return Ok(Heard::Not("a freeze frame")),
        Animated::Fixed(_) => {}
        Animated::Keys(_) => return Ok(Heard::Unknown("a speed ramp")),
    }
    if let Some(composition) = &clip.composition {
        return Ok(match sounds(project, composition, &mut BTreeSet::new()) {
            true => Heard::Unknown("a composition with sound"),
            false => Heard::Not("a composition without sound"),
        });
    }
    let Some(asset) = &clip.asset else {
        return Ok(Heard::Not("no media file"));
    };
    let asset = project
        .assets
        .get(asset)
        .ok_or_else(|| unknown_asset(project, asset))?;
    let failed = |error: String| EditError::new(format!("clip {}: {error}", clip.id));
    let Some(found) = context
        .silences(&asset.path, threshold_db)
        .map_err(failed)?
    else {
        return Ok(Heard::Not("its file has no sound"));
    };
    let placed = |(a, b): (f64, f64)| -> Option<(f64, f64)> {
        let (x, y) = (clip.seconds_showing(a), clip.seconds_showing(b));
        let (from, to) = (x.min(y).max(0.0), x.max(y).min(clip.duration));
        (to - from > EPSILON).then_some((clip.start + from, clip.start + to))
    };
    let mut stretches: Vec<(f64, f64)> = found.into_iter().filter_map(placed).collect();
    stretches.sort_by(|a, b| a.0.total_cmp(&b.0));
    // A word of its transcript is sound, however quiet.
    if let Some(path) = &asset.transcript {
        let transcript = context.transcript(path).map_err(failed)?;
        let words: Vec<(f64, f64)> = transcript
            .words()
            .filter(|word| !word.estimated)
            .filter_map(|word| placed((word.start, word.end)))
            .collect();
        stretches = without(&stretches, &words);
    }
    Ok(Heard::Silent(stretches))
}

/// Whether composition `id` plays any sound: a clip of a media file that
/// is not muted or frozen, in it or in a composition it plays.
fn sounds(project: &Project, id: &str, seen: &mut BTreeSet<String>) -> bool {
    if !seen.insert(id.to_string()) {
        return false;
    }
    let Some(composition) = project.compositions.get(id) else {
        return false;
    };
    let clips: Vec<&Clip> = composition
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| !clip.mute && clip.speed != Animated::Fixed(0.0))
        .collect();
    clips.iter().any(|clip| clip.asset.is_some())
        || clips.iter().any(|clip| {
            clip.composition
                .as_ref()
                .is_some_and(|inner| sounds(project, inner, seen))
        })
}

/// `stretches` with every part that one of `holes` covers taken out.
fn without(stretches: &[(f64, f64)], holes: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for &(from, to) in stretches {
        let mut pieces = vec![(from, to)];
        for &(a, b) in holes {
            pieces = pieces
                .into_iter()
                .flat_map(|(x, y)| {
                    if b <= x || a >= y {
                        return vec![(x, y)];
                    }
                    [(x, a.max(x)), (b.min(y), y)]
                        .into_iter()
                        .filter(|(x, y)| y - x > EPSILON)
                        .collect()
                })
                .collect();
        }
        out.extend(pieces);
    }
    out
}

/// The stretches of the timeline where at least one clip of `silent` is
/// playing, every one of them that is playing there is silent, and none
/// of `unknown` plays, joined and in order.
fn quiet_stretches(
    silent: &[(&Clip, Vec<(f64, f64)>)],
    unknown: &[(&Clip, &str)],
) -> Vec<(f64, f64)> {
    let mut edges: Vec<f64> = Vec::new();
    for (clip, stretches) in silent {
        edges.extend([clip.start, clip.end()]);
        edges.extend(stretches.iter().flat_map(|&(a, b)| [a, b]));
    }
    for (clip, _) in unknown {
        edges.extend([clip.start, clip.end()]);
    }
    edges.sort_by(f64::total_cmp);
    edges.dedup_by(|a, b| (*a - *b).abs() <= EPSILON);
    let within = |clip: &Clip, t: f64| clip.start <= t && t < clip.end();
    let in_stretch = |stretches: &[(f64, f64)], t: f64| {
        let after = stretches.partition_point(|&(a, _)| a <= t);
        after > 0 && t < stretches[after - 1].1
    };
    let mut quiet: Vec<(f64, f64)> = Vec::new();
    for pair in edges.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let t = (a + b) / 2.0;
        if unknown.iter().any(|(clip, _)| within(clip, t)) {
            continue;
        }
        let mut playing = silent.iter().filter(|(clip, _)| within(clip, t)).peekable();
        if playing.peek().is_none() {
            continue;
        }
        if !playing.all(|(_, stretches)| in_stretch(stretches, t)) {
            continue;
        }
        match quiet.last_mut() {
            Some(last) if (last.1 - a).abs() <= EPSILON => last.1 = b,
            _ => quiet.push((a, b)),
        }
    }
    quiet
}
