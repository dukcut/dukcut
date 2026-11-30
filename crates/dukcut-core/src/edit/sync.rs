//! `sync`: lining up clips that recorded the same moment, by their sound.

use schemars::JsonSchema;
use serde::Deserialize;

use super::lookup::{clip_mut, fresh_id, locate, track_scope, unknown_asset};
use super::{Context, EditError, tidy};
use crate::project::{Animated, Clip, Pitch, Project};
use crate::sync::Match;
use crate::{FrameRate, Time};

/// What `sync` changes on the clips it lines up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Adjust {
    /// Each clip moves on the timeline and keeps what it plays.
    #[default]
    Start,
    /// Each clip stays where it is and plays another stretch of its source.
    In,
}

/// Whose sound `sync` silences once the clips line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Silence {
    /// Nobody's.
    #[default]
    None,
    /// Every clip but the reference: the camera's sound, when the reference
    /// is the recorder's.
    Others,
    /// The reference's.
    Reference,
}

/// A `sync` edit, as asked.
pub(super) struct Sync<'a> {
    pub clips: &'a [String],
    pub reference: Option<&'a str>,
    pub asset: Option<&'a str>,
    pub with: Option<&'a str>,
    pub track: Option<&'a str>,
    pub adjust: Adjust,
    pub mute: Silence,
    pub min_confidence: f64,
    pub force: bool,
    pub drift: bool,
}

/// `sync`.
pub(super) fn sync(
    project: &mut Project,
    context: &dyn Context,
    ask: &Sync,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    if !(0.0..=1.0).contains(&ask.min_confidence) {
        return Err(EditError::new(format!(
            "min_confidence is {}, must be from 0 to 1",
            ask.min_confidence
        )));
    }
    match (ask.clips.is_empty(), ask.asset, ask.with, ask.track) {
        (false, None, None, None) => sync_clips(project, context, ask, notes),
        (true, Some(asset), Some(with), Some(track)) if ask.reference.is_none() => {
            sync_asset(project, context, ask, asset, with, track, notes)
        }
        _ => Err(EditError::new(
            "sync takes either clips (and a reference among them) or asset, with and track",
        )
        .hint(
            r#"{"op": "sync", "clips": ["cam", "recorder"], "reference": "recorder"} lines up clips; {"op": "sync", "asset": "cam", "with": "recorder", "track": "sound"} gives every clip of cam a clip of recorder"#,
        )),
    }
}

/// The asset a clip plays, with how fast it plays it.
fn played(project: &Project, clip: &Clip) -> Result<(String, String, f64), EditError> {
    let Some(asset) = &clip.asset else {
        return Err(EditError::new(format!(
            "clip {:?} plays no media file, so it has no sound to sync by",
            clip.id
        )));
    };
    let path = project
        .assets
        .get(asset)
        .ok_or_else(|| unknown_asset(project, asset))?
        .path
        .clone();
    let speed = match clip.speed {
        Animated::Fixed(speed) if speed > 0.0 => speed,
        _ => {
            return Err(EditError::new(format!(
                "clip {:?} has a speed ramp, a freeze or plays backwards: sync lines up clips played forwards at a fixed speed",
                clip.id
            )));
        }
    };
    Ok((asset.clone(), path, speed))
}

/// How the sound of `path` lines up with that of `reference`, refused when
/// unsure.
fn matched(
    context: &dyn Context,
    ask: &Sync,
    reference: &str,
    path: &str,
    what: &str,
) -> Result<Match, EditError> {
    let found = context
        .sync(reference, path)
        .map_err(|error| EditError::new(format!("cannot sync {what}: {error}")))?;
    if found.confidence < ask.min_confidence && !ask.force {
        return Err(EditError::new(format!(
            "{what}: the sound of {path} matches {reference} with confidence {:.2} only (at {:+.3} s), below {:.2}: they may not share any sound",
            found.confidence, found.offset, ask.min_confidence
        ))
        .hint(
            "check that both recorded the same moment (`dukcut sync` shows the match); \"force\": true or a lower \"min_confidence\" takes it anyway",
        ));
    }
    Ok(found)
}

/// Where a clip of `other` goes against a clip playing `reference`, by `found`.
struct Placing<'a> {
    found: &'a Match,
    /// The reference clip's start on the timeline, `in` and speed.
    start: f64,
    source_in: f64,
    speed: f64,
    drift: bool,
}

impl Placing<'_> {
    /// Seconds of the other's source shown at `seconds` of the timeline.
    fn other_at(&self, seconds: f64) -> f64 {
        let reference = self.source_in + (seconds - self.start) * self.speed;
        self.found.other_at(reference, self.drift)
    }

    /// The speed the other plays at.
    fn other_speed(&self) -> f64 {
        match self.drift {
            true => self.speed * self.found.rate(),
            false => self.speed,
        }
    }

    /// The timeline second at which the other's source shows `seconds`.
    fn timeline_at(&self, seconds: f64) -> f64 {
        let reference = self.found.reference_at(seconds, self.drift);
        self.start + (reference - self.source_in) / self.speed
    }
}

/// Seconds of the output frame nearest to `seconds`, and the next one.
fn frame_of(fps: FrameRate, seconds: f64) -> (i64, impl Fn(i64) -> f64) {
    let at = move |frame: i64| fps.frame_time(frame).as_secs_f64();
    (Time::from_secs_f64(seconds).round_to_frame(fps), at)
}

/// A clip of `other` placed to start on the frame nearest timeline `from`
/// (or the first after it whose sound its source has), to run to `until`
/// and for `most` seconds at most, and no further than its source of
/// `length` seconds: its `(start, in, duration)`, or `None` when the source
/// has nothing for that time.
fn place(
    fps: FrameRate,
    placing: &Placing,
    from: f64,
    until: f64,
    most: f64,
    length: f64,
) -> Option<(f64, f64, f64)> {
    let speed = placing.other_speed();
    let (mut frame, at) = frame_of(fps, from);
    // The first frame whose sound is in the source, at or after time 0.
    while placing.other_at(at(frame)) < -1e-9 || at(frame) < -1e-9 {
        frame += 1;
        if at(frame) >= until {
            return None;
        }
    }
    let start = at(frame);
    let source_in = placing.other_at(start).max(0.0);
    let available = (length - source_in) / speed;
    let duration = (until - start).min(most).min(available);
    (duration > 1e-6).then_some((tidy(start), tidy(source_in), tidy(duration)))
}

/// `sync` of the clips named.
fn sync_clips(
    project: &mut Project,
    context: &dyn Context,
    ask: &Sync,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let reference_id = ask.reference.unwrap_or(&ask.clips[0]).to_string();
    let others: Vec<&String> = ask.clips.iter().filter(|id| **id != reference_id).collect();
    if others.is_empty() {
        return Err(
            EditError::new("sync needs at least one clip besides the reference")
                .hint(r#""clips": ["cam", "recorder"], "reference": "recorder""#),
        );
    }
    for (n, id) in ask.clips.iter().enumerate() {
        if ask.clips[..n].contains(id) {
            return Err(EditError::new(format!("clip {id:?} is listed twice")));
        }
    }
    let (scope, _, _) = locate(project, &reference_id)?;
    let reference = clip_mut(project, &reference_id)?.clone();
    let (_, reference_path, speed) = played(project, &reference)?;
    let fps = project.output.fps;
    for id in others {
        if locate(project, id)?.0 != scope {
            return Err(EditError::new(format!(
                "clip {id:?} is not on the same timeline as the reference {reference_id:?}"
            )));
        }
        let clip = clip_mut(project, id)?.clone();
        let (_, path, _) = played(project, &clip)?;
        let found = matched(
            context,
            ask,
            &reference_path,
            &path,
            &format!("clip {id:?}"),
        )?;
        let mut placing = Placing {
            found: &found,
            start: reference.start,
            source_in: reference.source_in,
            speed,
            drift: ask.drift && found.drift_ppm.is_some(),
        };
        // Without its drift taken out, the clip is exact at its middle.
        let still = |placing: &Placing, start: f64| match placing.drift {
            true => found,
            false => found
                .at(placing.source_in
                    + (start + clip.duration / 2.0 - placing.start) * placing.speed),
        };
        let first = match ask.adjust {
            Adjust::Start => placing.timeline_at(clip.source_in),
            Adjust::In => clip.start,
        };
        let centred = still(&placing, first);
        placing.found = &centred;
        // Moved, it keeps its length, less what would come before the
        // timeline's start; kept in place, it ends where it did at most.
        let (from, until) = match ask.adjust {
            Adjust::Start => {
                let from = placing.timeline_at(clip.source_in);
                (from, from + clip.duration + 1.0 / fps.as_f64())
            }
            Adjust::In => (clip.start, clip.end()),
        };
        let placed = place(
            fps,
            &placing,
            from.max(0.0),
            until,
            clip.duration,
            found.duration,
        );
        let Some((start, source_in, duration)) = placed else {
            return Err(EditError::new(format!(
                "clip {id:?} and {reference_id:?} share no time once lined up: {path} {}",
                describe_offset(&found)
            ))
            .hint(
                "sync them with \"adjust\": \"start\", which moves the clip to where its sound is",
            ));
        };
        let speed_of = placing.other_speed();
        let target = clip_mut(project, id)?;
        target.start = start;
        target.source_in = source_in;
        target.duration = duration;
        if placing.drift {
            target.speed = Animated::Fixed(speed_of);
            target.pitch = Pitch::Shift;
        }
        if ask.mute == Silence::Others {
            target.mute = true;
        }
        notes.push(note(
            id,
            &reference_id,
            &found,
            placing.drift,
            &clip,
            start,
            source_in,
            duration,
            fps,
        ));
    }
    if ask.mute == Silence::Reference {
        clip_mut(project, &reference_id)?.mute = true;
    }
    Ok(())
}

/// `sync` of an asset with another: a clip of `with` for every clip of `asset`.
fn sync_asset(
    project: &mut Project,
    context: &dyn Context,
    ask: &Sync,
    asset: &str,
    with: &str,
    track: &str,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    for id in [asset, with] {
        if !project.assets.contains_key(id) {
            return Err(unknown_asset(project, id));
        }
    }
    let scope = track_scope(project, track)?;
    let lanes = super::lookup::lanes(project, &scope);
    let clips: Vec<Clip> = lanes
        .iter()
        .flat_map(|lane| &lane.clips)
        .filter(|clip| clip.asset.as_deref() == Some(asset))
        .cloned()
        .collect();
    if clips.is_empty() {
        return Err(EditError::new(format!(
            "no clip plays {asset:?} on the timeline of track {track:?}"
        )));
    }
    let reference_path = project.assets[asset].path.clone();
    let path = project.assets[with].path.clone();
    let found = matched(
        context,
        ask,
        &reference_path,
        &path,
        &format!("asset {with:?}"),
    )?;
    let fps = project.output.fps;
    let mut added = Vec::new();
    let mut missing = Vec::new();
    let mut ordered = clips;
    ordered.sort_by(|a, b| a.start.total_cmp(&b.start));
    for clip in &ordered {
        let (_, _, speed) = played(project, clip)?;
        let drift = ask.drift && found.drift_ppm.is_some();
        let middle = clip.source_in + clip.duration * speed / 2.0;
        let centred = match drift {
            true => found,
            false => found.at(middle),
        };
        let placing = Placing {
            found: &centred,
            start: clip.start,
            source_in: clip.source_in,
            speed,
            drift,
        };
        let Some((start, source_in, duration)) = place(
            fps,
            &placing,
            clip.start,
            clip.end(),
            clip.duration,
            found.duration,
        ) else {
            missing.push(clip.id.clone());
            continue;
        };
        let id = {
            let wanted = format!("{}_{with}", clip.id);
            match project.clips().any(|(_, other)| other.id == wanted) {
                true => fresh_id(project, &format!("{wanted}_")),
                false => wanted,
            }
        };
        let mut companion: Clip = serde_json::from_value(serde_json::json!({
            "id": id,
            "asset": with,
            "start": start,
            "in": source_in,
            "duration": duration,
        }))
        .expect("a plain clip reads");
        if drift {
            companion.speed = Animated::Fixed(placing.other_speed());
            companion.pitch = Pitch::Shift;
        }
        companion.mute = ask.mute == Silence::Others;
        let lane = super::lookup::tracks_mut(project, scope.as_deref())?
            .iter_mut()
            .find(|lane| lane.id == track)
            .expect("found above");
        let at = lane.clips.partition_point(|other| other.start <= start);
        lane.clips.insert(at, companion);
        added.push(id);
    }
    if ask.mute == Silence::Reference {
        for clip in &ordered {
            clip_mut(project, &clip.id)?.mute = true;
        }
    }
    notes.push(format!(
        "{with} {} of {asset} (confidence {:.2}{}): added {} on track {track}{}",
        describe_offset(&found),
        found.confidence,
        drift_note(&found, ask.drift),
        match added.is_empty() {
            true => "nothing".to_string(),
            false => added.join(", "),
        },
        match missing.is_empty() {
            true => String::new(),
            false => format!(
                "; {with} has no sound for {} ({} only covers part of the time)",
                missing.join(", "),
                with
            ),
        }
    ));
    if added.is_empty() {
        return Err(EditError::new(format!(
            "{with} has no sound during any clip of {asset}: {path} {}",
            describe_offset(&found)
        )));
    }
    Ok(())
}

/// "starts 3.214 s into" / "starts 1.5 s before".
fn describe_offset(found: &Match) -> String {
    match found.offset >= 0.0 {
        true => format!("starts {:.4} s into the reference", found.offset),
        false => format!("starts {:.4} s before the reference", -found.offset),
    }
}

/// ", drift +12 ppm (corrected)".
fn drift_note(found: &Match, corrected: bool) -> String {
    match found.drift_ppm {
        None => String::new(),
        Some(ppm) => format!(
            ", drift {ppm:+.1} ppm{}",
            match corrected {
                true => " (corrected with speed)",
                false => "",
            }
        ),
    }
}

/// What `sync` did to one clip.
#[allow(clippy::too_many_arguments)]
fn note(
    id: &str,
    reference: &str,
    found: &Match,
    corrected: bool,
    before: &Clip,
    start: f64,
    source_in: f64,
    duration: f64,
    fps: FrameRate,
) -> String {
    let mut text = format!(
        "{id}: {} of {reference} (confidence {:.2}{}); start {} → {start}, in {} → {source_in}",
        describe_offset(found),
        found.confidence,
        drift_note(found, corrected),
        before.start,
        before.source_in,
    );
    if (duration - before.duration).abs() > 1e-6 {
        text += &format!(
            ", duration {} → {duration} (to what both cover)",
            before.duration
        );
    }
    if let (Some(ppm), false) = (found.drift_ppm, corrected) {
        let frames = (ppm * 1e-6 * duration).abs() * fps.as_f64();
        if frames >= 0.5 {
            text += &format!(
                "; its drift adds up to {frames:.1} frames over the clip: \"drift\": true corrects it with a speed"
            );
        }
    }
    text
}
