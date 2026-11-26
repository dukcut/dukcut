//! Semantic edits: small operations that change a project without the caller
//! rewriting its JSON.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::project::{Asset, Clip, Project, Track, TrackKind};

/// One edit. Times are timeline seconds.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    /// Registers a media file under an id.
    AddAsset { id: String, path: String },
    /// Removes an asset no clip uses.
    RemoveAsset { id: String },
    /// Adds an empty track on top, or at `index` (0 is the bottom).
    AddTrack {
        id: String,
        kind: TrackKind,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Removes a track and its clips.
    RemoveTrack { id: String },
    /// Sets track fields, e.g. `{"duck": {"under": ["voice"]}}`. `null` resets a field to its default.
    SetTrack {
        track: String,
        fields: Map<String, Value>,
    },
    /// Adds a clip to a track. Without an id, one is assigned.
    AddClip { track: String, clip: Box<Clip> },
    /// Removes a clip. With `ripple`, everything after it moves earlier to close the gap.
    RemoveClip {
        clip: String,
        #[serde(default)]
        ripple: bool,
    },
    /// Moves a clip to a new start time and/or another track.
    MoveClip {
        clip: String,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        track: Option<String>,
    },
    /// Removes `head` seconds from the clip's beginning and `tail` from its
    /// end (negative values extend it). Both are timeline seconds: on a clip
    /// with a `speed`, `in` moves by `head × speed`, or by what those seconds
    /// of a speed ramp play. With `ripple`, the clip
    /// keeps its start and everything after it moves to stay adjacent.
    Trim {
        clip: String,
        #[serde(default)]
        head: f64,
        #[serde(default)]
        tail: f64,
        #[serde(default)]
        ripple: bool,
    },
    /// Splits a clip in two at a timeline time. The second half gets `new_id`.
    Split {
        clip: String,
        at: f64,
        #[serde(default)]
        new_id: Option<String>,
    },
    /// Sets clip fields, e.g. `{"opacity": 0.5, "mute": true}`. `null` resets a field to its default.
    Set {
        clip: String,
        fields: Map<String, Value>,
    },
    /// Sets output fields, e.g. `{"width": 1080, "height": 1920}`.
    SetOutput { fields: Map<String, Value> },
    /// Deletes the time range `start..end` from every track and closes the gap.
    Cut { start: f64, end: f64 },
}

/// Why an edit could not be applied.
#[derive(Clone, Debug, PartialEq)]
pub struct EditError {
    pub message: String,
    pub hint: Option<String>,
}

impl EditError {
    fn new(message: impl Into<String>) -> Self {
        EditError {
            message: message.into(),
            hint: None,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// Keeps computed times free of floating-point noise such as 4.199999999.
fn tidy(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

const EPSILON: f64 = 1e-9;

/// Applies one edit. On error the project may be partly changed; apply to a
/// copy when that matters.
pub fn apply(project: &mut Project, op: &Op) -> Result<(), EditError> {
    apply_op(project, op)?;
    // Moving clips around can leave a transition with nothing before it to
    // come in from; it is dropped (the change shows in the edit's reply).
    // Fields set directly are left for validation to judge.
    if matches!(
        op,
        Op::RemoveClip { .. }
            | Op::MoveClip { .. }
            | Op::Trim { .. }
            | Op::Split { .. }
            | Op::Cut { .. }
    ) {
        drop_orphan_transitions(project);
    }
    Ok(())
}

/// Removes the transitions of clips that no clip on their track ends
/// right before, to the output frame.
fn drop_orphan_transitions(project: &mut Project) {
    let fps = project.output.fps;
    let frame = |seconds: f64| crate::Time::from_secs_f64(seconds).round_to_frame(fps);
    for track in &mut project.tracks {
        let ends: Vec<(i64, i64)> = track
            .clips
            .iter()
            .map(|clip| (frame(clip.start), frame(clip.end())))
            .collect();
        for clip in &mut track.clips {
            let start = frame(clip.start);
            let follows = ends.iter().any(|&(from, to)| to == start && from < start);
            if !follows {
                clip.transition = None;
            }
        }
    }
}

fn apply_op(project: &mut Project, op: &Op) -> Result<(), EditError> {
    match op {
        Op::AddAsset { id, path } => {
            if project.assets.contains_key(id) {
                return Err(EditError::new(format!("asset {id:?} already exists"))
                    .hint("pick another id, or remove_asset first"));
            }
            project
                .assets
                .insert(id.clone(), Asset { path: path.clone() });
        }
        Op::RemoveAsset { id } => {
            let users: Vec<&str> = project
                .clips()
                .filter(|(_, clip)| clip.asset.as_ref() == Some(id))
                .map(|(_, clip)| clip.id.as_str())
                .collect();
            if !users.is_empty() {
                return Err(EditError::new(format!(
                    "asset {id:?} is used by {}",
                    users.join(", ")
                ))
                .hint("remove those clips first"));
            }
            project
                .assets
                .remove(id)
                .ok_or_else(|| unknown_asset(project, id))?;
        }
        Op::AddTrack { id, kind, index } => {
            if project.tracks.iter().any(|track| track.id == *id) {
                return Err(EditError::new(format!("track {id:?} already exists")));
            }
            let index = index
                .unwrap_or(project.tracks.len())
                .min(project.tracks.len());
            project.tracks.insert(
                index,
                Track {
                    id: id.clone(),
                    kind: *kind,
                    duck: None,
                    clips: Vec::new(),
                },
            );
        }
        Op::RemoveTrack { id } => {
            let index = project
                .tracks
                .iter()
                .position(|track| track.id == *id)
                .ok_or_else(|| unknown_track(project, id))?;
            project.tracks.remove(index);
            // Other tracks stop ducking under it.
            for track in &mut project.tracks {
                if let Some(duck) = &mut track.duck {
                    duck.under.retain(|under| under != id);
                    if duck.under.is_empty() {
                        track.duck = None;
                    }
                }
            }
        }
        Op::SetTrack { track, fields } => {
            if let Some(name) = ["id", "clips"]
                .iter()
                .find(|name| fields.contains_key(**name))
            {
                let hint = match *name {
                    "id" => "ids are how edits and duck.under find the track",
                    _ => "use the clip operations to change clips",
                };
                return Err(
                    EditError::new(format!("a track's {name} cannot be set this way")).hint(hint),
                );
            }
            let target = track_mut(project, track)?;
            *target = merged(&*target, fields)
                .map_err(|error| EditError::new(format!("track {track}: {error}")))?;
        }
        Op::AddClip { track, clip } => {
            let mut clip = (**clip).clone();
            if clip.id.is_empty() {
                clip.id = fresh_id(project, "c");
            } else if project.clips().any(|(_, existing)| existing.id == clip.id) {
                return Err(EditError::new(format!("clip {:?} already exists", clip.id))
                    .hint("omit the id to have one assigned"));
            }
            track_mut(project, track)?.clips.push(clip);
        }
        Op::RemoveClip { clip, ripple } => {
            let removed = take_clip(project, clip)?.1;
            if *ripple {
                shift_from(project, removed.end(), -removed.duration);
            }
        }
        Op::MoveClip { clip, start, track } => {
            if let Some(track) = track {
                track_mut(project, track)?;
                let (_, moved) = take_clip(project, clip)?;
                track_mut(project, track)?.clips.push(moved);
            }
            let target = clip_mut(project, clip)?;
            if let Some(start) = start {
                target.start = tidy(*start);
            }
        }
        Op::Trim {
            clip,
            head,
            tail,
            ripple,
        } => {
            let target = clip_mut(project, clip)?;
            let (old_end, duration) = (target.end(), target.duration - head - tail);
            if duration <= EPSILON {
                return Err(EditError::new(format!(
                    "trimming {:.3}s leaves nothing of clip {clip} ({:.3}s long)",
                    head + tail,
                    target.duration
                ))
                .hint("use remove_clip to delete it"));
            }
            let source_head = target.source_seconds(*head);
            if target.source_in + source_head < -EPSILON {
                return Err(EditError::new(format!(
                    "clip {clip} has only {:.3}s of source before its start",
                    target.source_in
                ))
                .hint(format!(
                    "use head of at least {:.3}",
                    target.speed.seconds_for(-target.source_in)
                )));
            }
            target.source_in = tidy((target.source_in + source_head).max(0.0));
            target.duration = tidy(duration);
            // Animations stay where they were on the timeline, and a fade
            // does not survive losing the edge it was on.
            target.shift_keys(-head);
            if *head > 0.0 {
                target.fade_in = 0.0;
            }
            if *tail > 0.0 {
                target.fade_out = 0.0;
            }
            target.fade_in = target.fade_in.min(target.duration);
            target.fade_out = target.fade_out.min(target.duration - target.fade_in);
            if *ripple {
                shift_from(project, old_end, -(head + tail));
            } else {
                target.start = tidy(target.start + head);
            }
        }
        Op::Split { clip, at, new_id } => {
            let new_id = match new_id {
                Some(id) if project.clips().any(|(_, existing)| existing.id == *id) => {
                    return Err(EditError::new(format!("clip {id:?} already exists")));
                }
                Some(id) => id.clone(),
                None => fresh_id(project, &format!("{clip}_")),
            };
            let (track, index) = locate(project, clip)?;
            let first = &mut project.tracks[track].clips[index];
            if *at <= first.start + EPSILON || *at >= first.end() - EPSILON {
                return Err(EditError::new(format!(
                    "{at:.3} is not inside clip {clip} ({:.3}-{:.3})",
                    first.start,
                    first.end()
                )));
            }
            let mut second = first.clone();
            first.duration = tidy(at - first.start);
            second.id = new_id;
            second.start = tidy(*at);
            second.source_in = tidy(second.source_in + first.source_seconds(first.duration));
            second.duration = tidy(second.duration - first.duration);
            // Each half keeps the fade on its outer edge and its share of the animation.
            second.shift_keys(-first.duration);
            // The cut between the halves is a plain one.
            second.transition = None;
            second.fade_in = 0.0;
            second.fade_out = second.fade_out.min(second.duration);
            first.fade_out = 0.0;
            first.fade_in = first.fade_in.min(first.duration);
            project.tracks[track].clips.insert(index + 1, second);
        }
        Op::Set { clip, fields } => {
            if fields.contains_key("id") {
                return Err(EditError::new("clip ids cannot be changed")
                    .hint("ids are how later edits find the clip"));
            }
            let target = clip_mut(project, clip)?;
            *target = merged(&*target, fields)
                .map_err(|error| EditError::new(format!("clip {clip}: {error}")))?;
        }
        Op::SetOutput { fields } => {
            project.output = merged(&project.output, fields)
                .map_err(|error| EditError::new(format!("output: {error}")))?;
        }
        Op::Cut { start, end } => {
            if !(0.0 <= *start && start < end) {
                return Err(EditError::new(format!(
                    "cut range {start}..{end} is empty or negative"
                )));
            }
            cut(project, *start, *end);
        }
    }
    Ok(())
}

/// Overlays `fields` on a value's own JSON and reads the result back, so any
/// field can be set and unknown ones are rejected by the type itself.
fn merged<T: serde::Serialize + serde::de::DeserializeOwned>(
    value: &T,
    fields: &Map<String, Value>,
) -> Result<T, serde_json::Error> {
    let Value::Object(mut json) = serde_json::to_value(value)? else {
        unreachable!("structs serialize to objects")
    };
    for (name, field) in fields {
        match field {
            Value::Null => json.remove(name),
            field => json.insert(name.clone(), field.clone()),
        };
    }
    serde_json::from_value(Value::Object(json))
}

fn cut(project: &mut Project, from: f64, to: f64) {
    let removed = to - from;
    let mut split_off = Vec::new();
    for (index, track) in project.tracks.iter_mut().enumerate() {
        track
            .clips
            .retain(|clip| !(clip.start >= from - EPSILON && clip.end() <= to + EPSILON));
        for clip in &mut track.clips {
            let (start, end) = (clip.start, clip.end());
            if end <= from + EPSILON {
                continue;
            } else if start >= to - EPSILON {
                clip.start = tidy(start - removed);
            } else if start < from && end > to {
                // The cut falls inside the clip: keep both sides.
                let mut rest = clip.clone();
                rest.start = tidy(from);
                rest.source_in = tidy(clip.source_in + clip.source_seconds(to - start));
                rest.duration = tidy(end - to);
                rest.shift_keys(-(to - start));
                rest.transition = None;
                rest.fade_in = 0.0;
                rest.fade_out = rest.fade_out.min(rest.duration);
                clip.duration = tidy(from - start);
                clip.fade_out = 0.0;
                clip.fade_in = clip.fade_in.min(clip.duration);
                split_off.push((index, clip.id.clone(), rest));
            } else if start < from {
                clip.duration = tidy(from - start);
                clip.fade_out = 0.0;
                clip.fade_in = clip.fade_in.min(clip.duration);
            } else {
                clip.source_in = tidy(clip.source_in + clip.source_seconds(to - start));
                clip.duration = tidy(end - to);
                clip.start = tidy(from);
                clip.shift_keys(-(to - start));
                clip.fade_in = 0.0;
                clip.fade_out = clip.fade_out.min(clip.duration);
            }
        }
    }
    for (index, original, mut rest) in split_off {
        rest.id = fresh_id(project, &format!("{original}_"));
        let clips = &mut project.tracks[index].clips;
        let after = clips.iter().position(|clip| clip.id == original).unwrap() + 1;
        clips.insert(after, rest);
    }
}

/// Moves every clip that starts at or after `time` by `delta` seconds.
fn shift_from(project: &mut Project, time: f64, delta: f64) {
    for clip in project.tracks.iter_mut().flat_map(|track| &mut track.clips) {
        if clip.start >= time - EPSILON {
            clip.start = tidy(clip.start + delta);
        }
    }
}

/// `prefix2`, `prefix3`, … whichever is not taken yet.
fn fresh_id(project: &Project, prefix: &str) -> String {
    let first = if prefix == "c" {
        project.clips().count() + 1
    } else {
        2
    };
    (first..)
        .map(|n| format!("{prefix}{n}"))
        .find(|id| project.clips().all(|(_, clip)| clip.id != *id))
        .unwrap()
}

fn locate(project: &Project, id: &str) -> Result<(usize, usize), EditError> {
    project
        .tracks
        .iter()
        .enumerate()
        .find_map(|(t, track)| {
            track
                .clips
                .iter()
                .position(|clip| clip.id == id)
                .map(|c| (t, c))
        })
        .ok_or_else(|| {
            let known: Vec<&str> = project.clips().map(|(_, clip)| clip.id.as_str()).collect();
            EditError::new(format!("no clip named {id:?}")).hint(format!("clips: {}", list(&known)))
        })
}

fn clip_mut<'a>(project: &'a mut Project, id: &str) -> Result<&'a mut Clip, EditError> {
    let (track, index) = locate(project, id)?;
    Ok(&mut project.tracks[track].clips[index])
}

fn take_clip(project: &mut Project, id: &str) -> Result<(usize, Clip), EditError> {
    let (track, index) = locate(project, id)?;
    Ok((track, project.tracks[track].clips.remove(index)))
}

fn track_mut<'a>(project: &'a mut Project, id: &str) -> Result<&'a mut Track, EditError> {
    match project.tracks.iter().position(|track| track.id == id) {
        Some(index) => Ok(&mut project.tracks[index]),
        None => Err(unknown_track(project, id)),
    }
}

fn unknown_track(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project
        .tracks
        .iter()
        .map(|track| track.id.as_str())
        .collect();
    EditError::new(format!("no track named {id:?}")).hint(format!("tracks: {}", list(&known)))
}

fn unknown_asset(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project.assets.keys().map(String::as_str).collect();
    EditError::new(format!("no asset named {id:?}")).hint(format!("assets: {}", list(&known)))
}

fn list(names: &[&str]) -> String {
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Track v1 holds a (0-4), b (4-10) and c (10-12); track m holds song (0-12).
    fn project() -> Project {
        Project::parse(
            r#"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
                "assets": {"x": {"path": "x.mp4"}, "music": {"path": "m.mp3"}},
                "tracks": [
                    {"id": "v1", "kind": "video", "clips": [
                        {"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 4},
                        {"id": "b", "asset": "x", "start": 4, "in": 20, "duration": 6},
                        {"id": "c", "asset": "x", "start": 10, "in": 40, "duration": 2}]},
                    {"id": "m", "kind": "audio", "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 12}]}
                ]}"#,
        )
        .unwrap()
    }

    fn edit(project: &mut Project, ops: &str) -> Result<(), EditError> {
        let ops: Vec<Op> = serde_json::from_str(ops).unwrap();
        ops.iter().try_for_each(|op| apply(project, op))
    }

    /// Each clip as `id start in duration`.
    fn layout(project: &Project, track: &str) -> Vec<String> {
        let track = project.tracks.iter().find(|t| t.id == track).unwrap();
        track
            .clips
            .iter()
            .map(|c| format!("{} {} {} {}", c.id, c.start, c.source_in, c.duration))
            .collect()
    }

    #[test]
    fn trim_removes_material_and_ripple_closes_the_gap() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "trim", "clip": "b", "head": 1, "tail": 0.5}]"#,
        )
        .unwrap();
        assert_eq!(layout(&p, "v1"), ["a 0 10 4", "b 5 21 4.5", "c 10 40 2"]);

        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "trim", "clip": "b", "head": 1, "tail": 0.5, "ripple": true}]"#,
        )
        .unwrap();
        assert_eq!(layout(&p, "v1"), ["a 0 10 4", "b 4 21 4.5", "c 8.5 40 2"]);

        let error = edit(&mut p, r#"[{"op": "trim", "clip": "c", "tail": 2}]"#).unwrap_err();
        assert_eq!(error.hint.as_deref(), Some("use remove_clip to delete it"));
    }

    #[test]
    fn cut_removes_a_time_range_from_every_track() {
        let mut p = project();
        // Takes the end of a, all of b's first second, and splits song.
        edit(&mut p, r#"[{"op": "cut", "start": 3, "end": 5}]"#).unwrap();
        assert_eq!(layout(&p, "v1"), ["a 0 10 3", "b 3 21 5", "c 8 40 2"]);
        assert_eq!(layout(&p, "m"), ["song 0 0 3", "song_2 3 5 7"]);

        let mut p = project();
        edit(&mut p, r#"[{"op": "cut", "start": 4, "end": 10}]"#).unwrap();
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 10 4", "c 4 40 2"],
            "a clip inside the range disappears"
        );
    }

    #[test]
    fn split_remove_move_and_set() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "split", "clip": "b", "at": 6},
                {"op": "remove_clip", "clip": "a", "ripple": true},
                {"op": "add_track", "id": "v2", "kind": "video"},
                {"op": "move_clip", "clip": "c", "track": "v2", "start": 1},
                {"op": "set", "clip": "c", "fields": {"opacity": 0.5, "in": null}},
                {"op": "add_clip", "track": "v2", "clip": {"asset": "x", "start": 5, "duration": 1}}]"#,
        )
        .unwrap();
        assert_eq!(layout(&p, "v1"), ["b 0 20 2", "b_2 2 22 4"]);
        assert_eq!(layout(&p, "v2"), ["c 1 0 2", "c5 5 0 1"]);
        assert_eq!(
            p.clip_mut("c").unwrap().opacity,
            crate::project::Animated::Fixed(0.5)
        );
        assert_eq!(
            layout(&p, "m"),
            ["song 0 0 12"],
            "a clip that starts before the removed one stays put"
        );
    }

    #[test]
    fn splitting_keeps_fades_on_the_outer_edges_and_animations_in_place() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"fade_in": 1, "fade_out": 1,
                    "opacity": [{"t": 0, "v": 0}, {"t": 6, "v": 1}]}},
                {"op": "split", "clip": "b", "at": 6}]"#,
        )
        .unwrap();
        let (first, second) = (
            p.clip_mut("b").unwrap().clone(),
            p.clip_mut("b_2").unwrap().clone(),
        );
        assert_eq!((first.fade_in, first.fade_out), (1.0, 0.0));
        assert_eq!((second.fade_in, second.fade_out), (0.0, 1.0));
        // Two seconds into the original clip is the start of the second half.
        assert_eq!(first.opacity.at(2.0), second.opacity.at(0.0));
        assert_eq!(second.opacity.at(4.0), Some(1.0));
    }

    #[test]
    fn tracks_and_output_take_mixing_settings() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set_track", "track": "m", "fields": {"duck": {"under": ["v1"], "amount_db": -9}}},
                {"op": "set_output", "fields": {"loudness": -14, "limiter": {"ceiling_db": -2}}}]"#,
        )
        .unwrap();
        let duck = p.tracks[1].duck.clone().unwrap();
        assert_eq!((duck.under, duck.amount_db), (vec!["v1".to_string()], -9.0));
        assert_eq!(p.output.loudness, Some(-14.0));
        assert_eq!(p.output.limiter.as_ref().unwrap().ceiling_db, -2.0);
        assert!(p.to_json().contains(r#""duck": {"#));

        edit(
            &mut p,
            r#"[{"op": "set_output", "fields": {"loudness": null, "limiter": null}}]"#,
        )
        .unwrap();
        assert_eq!((p.output.loudness, p.output.limiter.clone()), (None, None));
        // A removed track stops being something to duck under.
        edit(&mut p, r#"[{"op": "remove_track", "id": "v1"}]"#).unwrap();
        assert_eq!(p.tracks[0].duck, None);

        let error = edit(
            &mut p,
            r#"[{"op": "set_track", "track": "m", "fields": {"id": "x"}}]"#,
        )
        .unwrap_err();
        assert_eq!(error.message, "a track's id cannot be set this way");
        let error = edit(
            &mut p,
            r#"[{"op": "set_track", "track": "m", "fields": {"duck": {"under": ["m"], "amout_db": 1}}}]"#,
        )
        .unwrap_err();
        assert!(
            error.message.contains("unknown field `amout_db`"),
            "{}",
            error.message
        );
    }

    #[test]
    fn trimming_and_splitting_keep_a_turn_in_place() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"rotation": [{"t": 0, "v": 0}, {"t": 6, "v": 90}],
                    "shadow": {"blur": 0.02}}},
                {"op": "trim", "clip": "b", "head": 1},
                {"op": "split", "clip": "b", "at": 6}]"#,
        )
        .unwrap();
        let (first, second) = (
            p.clip_mut("b").unwrap().clone(),
            p.clip_mut("b_2").unwrap().clone(),
        );
        // b started at 4 with 0°; after the trim it starts at 5, 15° in.
        assert_eq!(first.rotation.at(0.0), Some(15.0));
        assert_eq!(second.rotation.at(0.0), Some(30.0));
        assert_eq!(second.shadow, first.shadow, "both halves keep the shadow");

        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"rotation": null, "shadow": null}}]"#,
        )
        .unwrap();
        let reset = p.clip_mut("b").unwrap();
        assert_eq!(
            (&reset.rotation, &reset.shadow),
            (&crate::project::Animated::Fixed(0.0), &None)
        );
    }

    #[test]
    fn edits_keep_grade_and_effect_animations_in_place() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {
                    "grade": {"saturation": [{"t": 0, "v": 1}, {"t": 6, "v": 0}], "brightness": 0.1},
                    "effects": {"blur": [{"t": 0, "v": 0.06}, {"t": 6, "v": 0}]}}},
                {"op": "trim", "clip": "b", "head": 1},
                {"op": "split", "clip": "b", "at": 6}]"#,
        )
        .unwrap();
        let (first, second) = (
            p.clip_mut("b").unwrap().clone(),
            p.clip_mut("b_2").unwrap().clone(),
        );
        // b started at 4; after the trim it starts at 5, a sixth of the way.
        assert_eq!(first.grade.saturation.at(0.0), Some(1.0 - 1.0 / 6.0));
        assert_eq!(second.grade.saturation.at(0.0), Some(1.0 - 2.0 / 6.0));
        assert_eq!(second.effects.blur.at(0.0), Some(0.06 * 4.0 / 6.0));
        assert_eq!(second.grade.brightness, first.grade.brightness);

        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"grade": null, "effects": null}}]"#,
        )
        .unwrap();
        let reset = p.clip_mut("b").unwrap();
        assert!(reset.grade.is_neutral() && reset.effects.is_neutral());
        let text = p.to_json();
        assert!(
            text.contains("\"saturation\"") && text.matches("\"grade\"").count() == 1,
            "{text}"
        );
    }

    #[test]
    fn edits_move_in_by_the_source_a_sped_clip_plays() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": 2, "opacity": [{"t": 0, "v": 0}, {"t": 6, "v": 1}]}},
                {"op": "trim", "clip": "b", "head": 1},
                {"op": "split", "clip": "b", "at": 7}]"#,
        )
        .unwrap();
        // Trimming 1 s of timeline skips 2 s of source; the first half then
        // plays 2 s of timeline, 4 s of source.
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 10 4", "b 5 22 2", "b_2 7 26 3", "c 10 40 2"]
        );
        // Keyframes are in timeline seconds and stay where they were.
        assert_eq!(p.clip_mut("b").unwrap().opacity.at(0.0), Some(1.0 / 6.0));
        assert_eq!(p.clip_mut("b_2").unwrap().opacity.at(0.0), Some(0.5));

        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": 0.5}}, {"op": "cut", "start": 5, "end": 6}]"#,
        )
        .unwrap();
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 10 4", "b 4 20 1", "b_2 5 21 4", "c 9 40 2"]
        );

        // Along a ramp from 1× to 3× over 2 s, the first second plays 1.5 s
        // of source, and the ramp stays where it was on the timeline.
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": [{"t": 0, "v": 1}, {"t": 2, "v": 3}]}},
                {"op": "trim", "clip": "b", "head": 1},
                {"op": "split", "clip": "b", "at": 7}]"#,
        )
        .unwrap();
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 10 4", "b 5 21.5 2", "b_2 7 27 3", "c 10 40 2"]
        );
        assert_eq!(p.clip_mut("b").unwrap().speed.at(0.0), Some(2.0));
        assert_eq!(p.clip_mut("b_2").unwrap().speed.at(0.0), Some(3.0));
        let error = edit(&mut p, r#"[{"op": "trim", "clip": "b", "head": -25}]"#).unwrap_err();
        // The 21.5 s before its in: 1 s back down the ramp, then 20 s at 1×.
        assert_eq!(error.hint.as_deref(), Some("use head of at least -21.000"));

        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "a", "fields": {"speed": 4}}]"#,
        )
        .unwrap();
        let error = edit(&mut p, r#"[{"op": "trim", "clip": "a", "head": -3}]"#).unwrap_err();
        assert_eq!(error.hint.as_deref(), Some("use head of at least -2.500"));
        // A freeze frame has as much source before it as anyone wants.
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "a", "fields": {"speed": 0}}, {"op": "trim", "clip": "a", "head": 1, "tail": -5}]"#,
        )
        .unwrap();
        assert_eq!(layout(&p, "v1")[0], "a 1 10 8");
    }

    /// The project with dissolves into b and c, after `ops`; each clip of
    /// v1 as `id start` and whether it still has its transition.
    fn with_transitions(ops: &str) -> Vec<String> {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"transition": {"kind": "dissolve", "duration": 0.5}}},
                {"op": "set", "clip": "c", "fields": {"transition": {"kind": "wipe", "duration": 0.5}}}]"#,
        )
        .unwrap();
        edit(&mut p, ops).unwrap();
        let track = p.tracks.iter().find(|t| t.id == "v1").unwrap();
        track
            .clips
            .iter()
            .map(|c| {
                let kind = c.transition.as_ref().map_or("-", |t| t.name());
                format!("{} {} {kind}", c.id, c.start)
            })
            .collect()
    }

    #[test]
    fn edits_keep_a_transition_only_while_a_clip_ends_where_its_clip_starts() {
        assert_eq!(
            with_transitions("[]"),
            ["a 0 -", "b 4 dissolve", "c 10 wipe"]
        );
        // Nothing left to come in from.
        assert_eq!(
            with_transitions(r#"[{"op": "remove_clip", "clip": "a"}]"#),
            ["b 4 -", "c 10 wipe"]
        );
        // Closing the gap makes a the clip c comes in from.
        assert_eq!(
            with_transitions(r#"[{"op": "remove_clip", "clip": "b", "ripple": true}]"#),
            ["a 0 -", "c 4 wipe"]
        );
        assert_eq!(
            with_transitions(r#"[{"op": "move_clip", "clip": "b", "start": 4.5}]"#),
            ["a 0 -", "b 4.5 -", "c 10 -"]
        );
        // Trimming a head without ripple opens a gap; with ripple it does not.
        assert_eq!(
            with_transitions(r#"[{"op": "trim", "clip": "b", "head": 1}]"#),
            ["a 0 -", "b 5 -", "c 10 wipe"]
        );
        assert_eq!(
            with_transitions(r#"[{"op": "trim", "clip": "b", "head": 1, "ripple": true}]"#),
            ["a 0 -", "b 4 dissolve", "c 9 wipe"]
        );
        assert_eq!(
            with_transitions(r#"[{"op": "trim", "clip": "a", "tail": 1, "ripple": true}]"#),
            ["a 0 -", "b 3 dissolve", "c 9 wipe"]
        );
        // The first half of a split keeps the way in; the halves meet in a cut.
        assert_eq!(
            with_transitions(r#"[{"op": "split", "clip": "b", "at": 7}]"#),
            ["a 0 -", "b 4 dissolve", "b_2 7 -", "c 10 wipe"]
        );
        // A cut across a transition leaves both sides meeting, with it.
        assert_eq!(
            with_transitions(r#"[{"op": "cut", "start": 3, "end": 5}]"#),
            ["a 0 -", "b 3 dissolve", "c 8 wipe"]
        );
        // A cut that takes all of b joins a to c.
        assert_eq!(
            with_transitions(r#"[{"op": "cut", "start": 4, "end": 10}]"#),
            ["a 0 -", "c 4 wipe"]
        );
        // Moved to another track, the transitions on both sides go.
        assert_eq!(
            with_transitions(
                r#"[{"op": "add_track", "id": "v2", "kind": "video"}, {"op": "move_clip", "clip": "b", "track": "v2"}]"#
            ),
            ["a 0 -", "c 10 -"]
        );
    }

    #[test]
    fn errors_name_what_exists() {
        let mut p = project();
        let error = edit(&mut p, r#"[{"op": "remove_clip", "clip": "zz"}]"#).unwrap_err();
        assert_eq!(
            (error.message.as_str(), error.hint.as_deref()),
            ("no clip named \"zz\"", Some("clips: a, b, c, song"))
        );
        let error = edit(
            &mut p,
            r#"[{"op": "set", "clip": "a", "fields": {"opacty": 1}}]"#,
        )
        .unwrap_err();
        assert!(
            error.message.contains("unknown field `opacty`"),
            "{}",
            error.message
        );
        let error = edit(&mut p, r#"[{"op": "remove_asset", "id": "music"}]"#).unwrap_err();
        assert_eq!(error.message, "asset \"music\" is used by song");
        assert!(
            serde_json::from_str::<Op>(r#"{"op": "trim", "clip": "a", "hed": 1}"#).is_err(),
            "unknown op fields are rejected"
        );
    }

    #[test]
    fn saving_keeps_only_what_differs_from_the_defaults() {
        let text = project().to_json();
        assert!(
            !text.contains("opacity")
                && !text.contains("sample_rate")
                && !text.contains("\"in\": 0"),
            "{text}"
        );
        assert_eq!(Project::parse(&text).unwrap(), project());
    }
}
