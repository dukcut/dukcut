//! Semantic edits: small operations that change a project without the caller
//! rewriting its JSON.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

use std::collections::BTreeMap;

use crate::Issue;
use crate::beats::{self, Pick, Rhythm};
use crate::marker::{self, At, Span};
use crate::project::{Asset, CheckSettings, Clip, Composition, Marker, Project, Track, TrackKind};

/// One edit. Times are timeline seconds, or a marker reference such as
/// `"@hook_end"`, `"@b_roll.end"` or `"@hook_end+0.5"`, read on the
/// timeline the time is for as it is before the edit.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    /// Registers a media file under an id, with the transcript of what is
    /// said in it when there is one.
    AddAsset {
        id: String,
        path: String,
        #[serde(default)]
        transcript: Option<String>,
    },
    /// Sets asset fields, e.g. `{"transcript": "talk.mp4.transcript.json"}`.
    /// `null` removes the transcript.
    SetAsset {
        id: String,
        fields: Map<String, Value>,
    },
    /// Removes an asset no clip uses.
    RemoveAsset { id: String },
    /// Adds an empty track on top, or at `index` (0 is the bottom): to
    /// the project, or to the composition named.
    AddTrack {
        id: String,
        kind: TrackKind,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        composition: Option<String>,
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
    /// Moves a clip to a new start time and/or another track. Its markers
    /// go with it.
    MoveClip {
        clip: String,
        #[serde(default)]
        start: Option<At>,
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
    /// Splits a clip in two at a timeline time. The second half gets
    /// `new_id`, and the markers of the clip from `at` on.
    Split {
        clip: String,
        at: At,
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
    /// Deletes the time range `start..end` from every track of the project
    /// and closes the gap. The project's markers after it move earlier;
    /// one inside it moves to `start`.
    Cut { start: At, end: At },
    /// Deletes several time ranges, each `[start, end]` in timeline seconds
    /// as they are before this edit (or `"@id"`, a marker that spans a
    /// stretch), like one `cut` each. Overlapping ranges are joined, and
    /// the latest is cut first, so no time needs working out again after
    /// each cut.
    CutRanges { ranges: Vec<Span> },
    /// Adds an empty composition, to fill with `add_track` and `add_clip`.
    AddComposition {
        id: String,
        #[serde(default)]
        params: BTreeMap<String, String>,
    },
    /// Removes a composition no clip plays, with its tracks and clips.
    RemoveComposition { id: String },
    /// Sets composition fields, e.g. `{"params": {"name": "Name"}}`.
    SetComposition {
        composition: String,
        fields: Map<String, Value>,
    },
    /// Turns clips into a group: moves them into a new composition, which
    /// starts where the first of them did, and puts one clip that plays it
    /// in their place. That clip gets the id `clip` (the composition's own
    /// id when omitted) and goes on `track`, or on the topmost track the
    /// clips were on. It draws them all at its own place in the track
    /// order, and its settings then apply to them as one.
    Group {
        clips: Vec<String>,
        composition: String,
        #[serde(default)]
        clip: Option<String>,
        #[serde(default)]
        track: Option<String>,
    },
    /// Marks a moment (or with `duration`, a stretch) under `id`, with an
    /// optional note: on the project's timeline, on a composition's, or on
    /// a clip, where it is kept in seconds of the clip's source so that it
    /// follows that moment of the recording. `at` and `duration` are
    /// timeline seconds either way (the composition's, for a clip in one);
    /// on a clip they must lie within it.
    AddMarker {
        id: String,
        at: At,
        #[serde(default)]
        duration: f64,
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        clip: Option<String>,
        #[serde(default)]
        composition: Option<String>,
    },
    /// Removes a marker.
    RemoveMarker { id: String },
    /// Moves a marker to `at`, changes its `duration`, its `note` (`""`
    /// removes it) or its id (`rename`). Times are timeline seconds, as
    /// for `add_marker`.
    SetMarker {
        id: String,
        #[serde(default)]
        at: Option<At>,
        #[serde(default)]
        duration: Option<f64>,
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        rename: Option<String>,
    },
    /// Sets project fields: `{"note": "..."}`, `{"check": {"ignore":
    /// ["jump_cut"]}}`; `null` removes one.
    SetProject { fields: Map<String, Value> },
    /// Marks the beats (or bars, accents, onsets) of a clip's sound as
    /// markers on that clip, kept in seconds of its source so they move
    /// with it: `bar_3`, `beat_12`, `accent_2`, numbered as in the file.
    /// By default the bars when they were told apart, otherwise every 4th
    /// beat. Only what the clip plays (within `range`, when given) is
    /// marked. Markers of the clip with the same prefix are replaced, so
    /// running it again after an edit refreshes them.
    MarkBeats {
        clip: String,
        /// `beats`, `bars`, `accents` or `onsets`.
        #[serde(default)]
        what: Option<Pick>,
        /// Only every Nth, counted in the file (beats 1, 5, 9 … for 4).
        #[serde(default)]
        every: Option<u32>,
        /// The ids' prefix, `bar`, `beat`, `accent` or `onset` by default.
        #[serde(default)]
        prefix: Option<String>,
        #[serde(default)]
        range: Option<Span>,
    },
    /// Moves cuts onto the beats of the clip `of`: each cut between two
    /// adjacent clips of `track` (or at either edge of the `clips` listed)
    /// goes to the frame nearest the nearest beat (bar, accent or onset,
    /// by `to`) within `within` seconds. A rolling edit: the clip before
    /// the cut gets longer or shorter at its tail and the one after at its
    /// head, so nothing else moves. A cut that cannot move (no beat near,
    /// not enough source, a transition that would no longer fit, a clip
    /// that would vanish) stays, and the notes say why.
    Snap {
        #[serde(default)]
        track: Option<String>,
        #[serde(default)]
        clips: Vec<String>,
        /// The clip whose sound has the beats, usually the music.
        of: String,
        #[serde(default)]
        to: Pick,
        #[serde(default)]
        every: Option<u32>,
        /// Furthest a cut moves, in seconds; 0.25 by default.
        #[serde(default)]
        within: Option<f64>,
    },
}

/// What some edits need from outside the project: the rhythm of its media
/// (`mark_beats`, `snap`) and whether a changed project still holds
/// together against its media (`snap`). The engine provides it; this
/// crate does no media I/O.
pub trait Context {
    /// The rhythm of the media file an asset names, `path` as the asset
    /// writes it.
    fn rhythm(&self, path: &str) -> Result<Rhythm, String>;
    /// The problems of `project` against its media, as validation reports
    /// them.
    fn problems(&self, project: &Project) -> Vec<Issue>;
}

/// The context of [`apply`]: no media to ask about.
struct Offline;

impl Context for Offline {
    fn rhythm(&self, _: &str) -> Result<Rhythm, String> {
        Err("this needs the rhythm of the media, which only the dukcut command finds".into())
    }

    fn problems(&self, _: &Project) -> Vec<Issue> {
        Vec::new()
    }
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

impl From<marker::RefError> for EditError {
    fn from(error: marker::RefError) -> Self {
        EditError {
            message: error.message,
            hint: error.hint,
        }
    }
}

/// Applies one edit. On error the project may be partly changed; apply to a
/// copy when that matters.
pub fn apply(project: &mut Project, op: &Op) -> Result<(), EditError> {
    apply_noting(project, op, &mut Vec::new())
}

/// Like [`apply`], adding to `notes` what an edit did that its changes do
/// not show by themselves, such as a marker it moved to a cut.
pub fn apply_noting(
    project: &mut Project,
    op: &Op,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    apply_in(project, op, notes, &Offline)
}

/// Like [`apply_noting`], with the media of the project at hand through
/// `context`, as `mark_beats` and `snap` need.
pub fn apply_in(
    project: &mut Project,
    op: &Op,
    notes: &mut Vec<String>,
    context: &dyn Context,
) -> Result<(), EditError> {
    apply_op(project, op, notes, context)?;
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
            | Op::CutRanges { .. }
            | Op::Group { .. }
            | Op::Snap { .. }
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
    for track in project.all_tracks_mut() {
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

/// The seconds `at` stands for on the timeline `scope`.
fn seconds(project: &Project, scope: Option<&str>, at: &At) -> Result<f64, EditError> {
    match at {
        At::Seconds(seconds) => Ok(*seconds),
        At::Marker(_) => Ok(marker::at_seconds(at, &marker::place(project, scope))?),
    }
}

fn apply_op(
    project: &mut Project,
    op: &Op,
    notes: &mut Vec<String>,
    context: &dyn Context,
) -> Result<(), EditError> {
    match op {
        Op::AddAsset {
            id,
            path,
            transcript,
        } => {
            if project.assets.contains_key(id) {
                return Err(EditError::new(format!("asset {id:?} already exists"))
                    .hint("pick another id, or remove_asset first"));
            }
            project.assets.insert(
                id.clone(),
                Asset {
                    path: path.clone(),
                    transcript: transcript.clone(),
                },
            );
        }
        Op::SetAsset { id, fields } => {
            if fields.contains_key("id") {
                return Err(EditError::new("an asset's id cannot be set this way")
                    .hint("add_asset under the new id, move the clips to it, then remove_asset"));
            }
            let target = project
                .assets
                .get(id)
                .ok_or_else(|| unknown_asset(project, id))?;
            let changed = merged(target, fields)
                .map_err(|error| EditError::new(format!("asset {id}: {error}")))?;
            project.assets.insert(id.clone(), changed);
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
        Op::AddTrack {
            id,
            kind,
            index,
            composition,
        } => {
            if project.all_tracks().any(|track| track.id == *id) {
                return Err(EditError::new(format!("track {id:?} already exists"))
                    .hint("track ids are unique across the project and its compositions"));
            }
            let tracks = tracks_mut(project, composition.as_deref())?;
            let index = index.unwrap_or(tracks.len()).min(tracks.len());
            tracks.insert(
                index,
                Track {
                    id: id.clone(),
                    kind: *kind,
                    duck: None,
                    audio: Default::default(),
                    note: None,
                    clips: Vec::new(),
                },
            );
        }
        Op::RemoveTrack { id } => {
            let scope = scopes(project)
                .into_iter()
                .find(|scope| lanes(project, scope).iter().any(|track| track.id == *id))
                .ok_or_else(|| unknown_track(project, id))?;
            tracks_mut(project, scope.as_deref())?.retain(|track| track.id != *id);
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
            let (scope, removed) = take_clip(project, clip)?;
            if *ripple {
                shift_from(project, &scope, removed.end(), -removed.duration);
                ripple_markers(project, &scope, removed.start, removed.end(), notes);
            }
        }
        Op::MoveClip { clip, start, track } => {
            // On the timeline it goes to.
            let scope = match track {
                Some(track) => track_scope(project, track)?,
                None => locate(project, clip)?.0,
            };
            let start = start
                .as_ref()
                .map(|start| seconds(project, scope.as_deref(), start))
                .transpose()?;
            if let Some(track) = track {
                track_mut(project, track)?;
                let (_, moved) = take_clip(project, clip)?;
                track_mut(project, track)?.clips.push(moved);
            }
            let target = clip_mut(project, clip)?;
            if let Some(start) = start {
                target.start = tidy(start);
            }
        }
        Op::Trim {
            clip,
            head,
            tail,
            ripple,
        } => {
            let scope = locate(project, clip)?.0;
            let target = clip_mut(project, clip)?;
            let (old_start, old_end) = (target.start, target.end());
            trim_clip(target, *head, *tail, false)?;
            if *ripple {
                shift_from(project, &scope, old_end, -(head + tail));
                // What the clip showed moves as it does: its tail first,
                // then its head, each like a cut (or an opening).
                match *tail {
                    tail if tail > 0.0 => {
                        ripple_markers(project, &scope, old_end - tail, old_end, notes)
                    }
                    tail if tail < 0.0 => open_markers(project, &scope, old_end, -tail),
                    _ => {}
                }
                match *head {
                    head if head > 0.0 => {
                        ripple_markers(project, &scope, old_start, old_start + head, notes)
                    }
                    head if head < 0.0 => open_markers(project, &scope, old_start, -head),
                    _ => {}
                }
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
            let (scope, track, index) = locate(project, clip)?;
            let at = &seconds(project, scope.as_deref(), at)?;
            let clips = &mut tracks_mut(project, scope.as_deref())?[track].clips;
            let first = &mut clips[index];
            if *at <= first.start + EPSILON || *at >= first.end() - EPSILON {
                return Err(EditError::new(format!(
                    "{at:.3} is not inside clip {clip} ({:.3}-{:.3})",
                    first.start,
                    first.end()
                )));
            }
            let mut second = first.clone();
            let whole = first.clone();
            first.duration = tidy(at - first.start);
            second.id = new_id;
            second.start = tidy(*at);
            // Forwards the second half starts where the first one's source
            // ends; backwards the first half ends where the second's begins.
            second.source_in = tidy(whole.in_after_trim(first.duration, 0.0));
            if whole.reversed() {
                first.source_in = tidy(whole.in_after_trim(0.0, whole.duration - first.duration));
            }
            second.duration = tidy(second.duration - first.duration);
            // Each half keeps the markers of the moments it shows, the
            // second those from the split on.
            (first.markers, second.markers) = whole
                .markers
                .iter()
                .cloned()
                .partition(|m| marker::offset_on(&whole, m) < first.duration - EPSILON);
            // Each half keeps the fade on its outer edge and its share of the animation.
            second.shift_keys(-first.duration);
            // Each half shows the words said in it; a word cut through goes
            // with the half that has its middle.
            if !first.keep_words() || !second.keep_words() {
                return Err(EditError::new(format!(
                    "splitting clip {clip} at {at:.3} leaves one half without any of the words of its text"
                ))
                .hint("each word stays with the half that has its middle; split between words, or trim the clip instead"));
            }
            // The cut between the halves is a plain one.
            second.transition = None;
            second.fade_in = 0.0;
            second.fade_out = second.fade_out.min(second.duration);
            first.fade_out = 0.0;
            first.fade_in = first.fade_in.min(first.duration);
            clips.insert(index + 1, second);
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
            let (start, end) = (seconds(project, None, start)?, seconds(project, None, end)?);
            if !(0.0 <= start && start < end) {
                return Err(EditError::new(format!(
                    "cut range {start}..{end} is empty or negative"
                )));
            }
            cut(project, start, end, notes);
        }
        Op::CutRanges { ranges } => {
            if ranges.is_empty() {
                return Err(EditError::new("cut_ranges needs at least one range")
                    .hint(r#"ranges: [[12.4, 12.9], [30.1, 30.6]]"#));
            }
            let placed = marker::place(project, None);
            let ranges = ranges
                .iter()
                .map(|span| marker::span_seconds(span, &placed).map(|(a, b)| [a, b]))
                .collect::<Result<Vec<[f64; 2]>, _>>()?;
            if let Some([start, end]) = ranges.iter().find(|[start, end]| {
                !(start.is_finite() && end.is_finite() && 0.0 <= *start && start < end)
            }) {
                return Err(EditError::new(format!(
                    "cut range {start}..{end} is empty or negative"
                ))
                .hint("each range is [start, end] with start before end"));
            }
            let mut sorted = ranges.clone();
            sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let mut joined: Vec<[f64; 2]> = Vec::new();
            for [start, end] in sorted {
                match joined.last_mut() {
                    Some(last) if start <= last[1] + EPSILON => last[1] = last[1].max(end),
                    _ => joined.push([start, end]),
                }
            }
            // From the last: a cut moves only what comes after it.
            for [start, end] in joined.into_iter().rev() {
                cut(project, start, end, notes);
            }
        }
        Op::AddComposition { id, params } => {
            if project.compositions.contains_key(id) {
                return Err(EditError::new(format!("composition {id:?} already exists"))
                    .hint("pick another id, or remove_composition first"));
            }
            project.compositions.insert(
                id.clone(),
                Composition {
                    params: params.clone(),
                    tracks: Vec::new(),
                    markers: Vec::new(),
                    note: None,
                },
            );
        }
        Op::RemoveComposition { id } => {
            let users: Vec<&str> = project
                .clips()
                .filter(|(_, clip)| clip.composition.as_ref() == Some(id))
                .map(|(_, clip)| clip.id.as_str())
                .collect();
            if !users.is_empty() {
                return Err(EditError::new(format!(
                    "composition {id:?} is played by {}",
                    users.join(", ")
                ))
                .hint("remove those clips first"));
            }
            project
                .compositions
                .remove(id)
                .ok_or_else(|| unknown_composition(project, id))?;
        }
        Op::SetComposition {
            composition,
            fields,
        } => {
            if fields.contains_key("tracks") {
                return Err(
                    EditError::new("a composition's tracks cannot be set this way")
                        .hint("use the track and clip operations to change them"),
                );
            }
            let target = project
                .compositions
                .get(composition)
                .ok_or_else(|| unknown_composition(project, composition))?;
            let changed = merged(target, fields)
                .map_err(|error| EditError::new(format!("composition {composition}: {error}")))?;
            project.compositions.insert(composition.clone(), changed);
        }
        Op::Group {
            clips,
            composition,
            clip,
            track,
        } => group(
            project,
            clips,
            composition,
            clip.as_deref(),
            track.as_deref(),
        )?,
        Op::AddMarker {
            id,
            at,
            duration,
            note,
            clip,
            composition,
        } => {
            fresh_marker_id(project, id)?;
            if clip.is_some() && composition.is_some() {
                return Err(EditError::new(
                    "a marker goes on a clip or on a composition, not both",
                )
                .hint(
                    "a clip inside a composition carries its markers with it; name only the clip",
                ));
            }
            let scope = match (clip, composition) {
                (Some(clip), _) => locate(project, clip)?.0,
                (None, Some(composition)) => {
                    if !project.compositions.contains_key(composition) {
                        return Err(unknown_composition(project, composition));
                    }
                    Some(composition.clone())
                }
                (None, None) => None,
            };
            let at = seconds(project, scope.as_deref(), at)?;
            let mut marker = Marker {
                id: id.clone(),
                at: tidy(at),
                duration: tidy(*duration),
                note: note.clone().filter(|note| !note.is_empty()),
            };
            check_marker_times(&marker)?;
            match clip {
                Some(clip) => {
                    let target = clip_mut(project, clip)?;
                    anchor(target, &mut marker, at, *duration)?;
                    target.markers.push(marker);
                }
                None => markers_mut(project, &scope)?.push(marker),
            }
        }
        Op::RemoveMarker { id } => {
            let markers = owner_of_marker(project, id)?;
            markers.retain(|marker| marker.id != *id);
        }
        Op::SetMarker {
            id,
            at,
            duration,
            note,
            rename,
        } => set_marker(
            project,
            id,
            at.as_ref(),
            *duration,
            note.as_deref(),
            rename.as_deref(),
        )?,
        Op::MarkBeats {
            clip,
            what,
            every,
            prefix,
            range,
        } => mark_beats(
            project,
            context,
            clip,
            *what,
            *every,
            prefix.as_deref(),
            range.as_ref(),
            notes,
        )?,
        Op::Snap {
            track,
            clips,
            of,
            to,
            every,
            within,
        } => snap(
            project,
            context,
            track.as_deref(),
            clips,
            of,
            *to,
            every.unwrap_or(1),
            within.unwrap_or(0.25),
            notes,
        )?,
        Op::SetProject { fields } => {
            for (name, value) in fields {
                let hint = match name.as_str() {
                    "note" | "check" => None,
                    "output" => Some("use set_output"),
                    "assets" => Some("use add_asset, set_asset and remove_asset"),
                    "tracks" => Some("use the track and clip operations"),
                    "compositions" => Some("use add_composition and set_composition"),
                    "markers" => Some("use add_marker, set_marker and remove_marker"),
                    _ => Some("the project's own fields are note and check"),
                };
                if let Some(hint) = hint {
                    return Err(EditError::new(format!(
                        "a project's {name} cannot be set this way"
                    ))
                    .hint(hint));
                }
                if name == "check" {
                    project.check = match value {
                        Value::Null => None,
                        value => Some(
                            serde_json::from_value::<CheckSettings>(value.clone()).map_err(
                                |error| {
                                    EditError::new(format!("check: {error}")).hint(
                                        r#"{"check": {"ignore": ["jump_cut", "upscaled:logo"]}}"#,
                                    )
                                },
                            )?,
                        ),
                    };
                    continue;
                }
                project.note = match value {
                    Value::Null => None,
                    Value::String(text) if text.is_empty() => None,
                    Value::String(text) => Some(text.clone()),
                    other => {
                        return Err(EditError::new(format!(
                            "note must be text or null, not {other}"
                        )));
                    }
                };
            }
        }
    }
    Ok(())
}

/// The rhythm of the sound clip `id` plays, the timeline it is on, and
/// the clip.
fn rhythm_of<'a>(
    project: &'a Project,
    context: &dyn Context,
    id: &str,
) -> Result<(Rhythm, Scope, &'a Clip), EditError> {
    let (scope, track, index) = locate(project, id)?;
    let clip = &lanes(project, &scope)[track].clips[index];
    let Some(asset) = &clip.asset else {
        return Err(
            EditError::new(format!("clip {id} plays no media file, so it has no beats"))
                .hint("name the clip that plays the music"),
        );
    };
    if clip.speed == crate::project::Animated::Fixed(0.0) {
        return Err(EditError::new(format!(
            "clip {id} is a freeze frame: it plays no sound, so no beats"
        )));
    }
    let path = &project
        .assets
        .get(asset)
        .ok_or_else(|| unknown_asset(project, asset))?
        .path;
    let rhythm = context
        .rhythm(path)
        .map_err(|error| EditError::new(format!("clip {id}: {error}")))?;
    Ok((rhythm, scope, clip))
}

/// `mark_beats`.
#[allow(clippy::too_many_arguments)]
fn mark_beats(
    project: &mut Project,
    context: &dyn Context,
    id: &str,
    what: Option<Pick>,
    every: Option<u32>,
    prefix: Option<&str>,
    range: Option<&Span>,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let (rhythm, scope, clip) = rhythm_of(project, context, id)?;
    // Bars when there are, else every 4th beat: a marker every bar or so.
    let (what, every) = match (what, every) {
        (Some(what), every) => (what, every.unwrap_or(1)),
        (None, every) if rhythm.meter.is_some() => (Pick::Bars, every.unwrap_or(1)),
        (None, every) => (Pick::Beats, every.unwrap_or(4)),
    };
    if every == 0 {
        return Err(EditError::new("every must be 1 or more"));
    }
    if let Some(why) = beats::missing(&rhythm, what) {
        return Err(EditError::new(format!("clip {id}: {why}")));
    }
    let prefix = prefix.unwrap_or(what.prefix()).to_string();
    marker::valid_id(&prefix).map_err(|problem| {
        EditError::new(format!("prefix {prefix:?} {problem}")).hint("use letters, digits and _")
    })?;
    let within = range
        .map(|range| marker::span_seconds(range, &marker::place(project, scope.as_deref())))
        .transpose()?;
    let picked: Vec<beats::Placed> = beats::place(clip, &rhythm, what, every)
        .into_iter()
        .filter(|placed| {
            within.is_none_or(|(from, to)| placed.time >= from - EPSILON && placed.time < to)
        })
        .collect();
    if picked.is_empty() {
        return Err(EditError::new(format!(
            "clip {id} plays none of the {} of its sound{}",
            what.name(),
            match within {
                Some(_) => " in that range",
                None => "",
            }
        )));
    }
    // This clip's markers of the same name go, to be made again.
    let ours = |marker_id: &str| {
        marker_id
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    let target = clip_mut(project, id)?;
    let replaced = target.markers.len();
    target.markers.retain(|marker| !ours(&marker.id));
    let replaced = replaced - target.markers.len();
    let taken: Vec<String> = marker::ids(project).into_iter().map(String::from).collect();
    let mut made = Vec::new();
    for placed in &picked {
        let marker_id = format!("{prefix}_{}", placed.number);
        if taken.contains(&marker_id) {
            return Err(
                EditError::new(format!("marker id {marker_id:?} is already used"))
                    .hint("give these markers another prefix, e.g. \"prefix\": \"song_bar\""),
            );
        }
        made.push(Marker {
            id: marker_id,
            at: tidy(placed.source),
            duration: 0.0,
            note: None,
        });
    }
    let target = clip_mut(project, id)?;
    target.markers.extend(made);
    target.markers.sort_by(|a, b| a.at.total_cmp(&b.at));
    let (first, last) = (&picked[0], &picked[picked.len() - 1]);
    let mut note = format!(
        "marked {} {} of clip {id}: {prefix}_{} at {:.3} to {prefix}_{} at {:.3}",
        picked.len(),
        what.name(),
        first.number,
        first.time,
        last.number,
        last.time
    );
    if replaced > 0 {
        note.push_str(&format!(", replacing {replaced} marked before"));
    }
    notes.push(note);
    Ok(())
}

/// `snap`: rolling edits that put cuts on beats.
#[allow(clippy::too_many_arguments)]
fn snap(
    project: &mut Project,
    context: &dyn Context,
    track: Option<&str>,
    clips: &[String],
    of: &str,
    to: Pick,
    every: u32,
    within: f64,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    if !(within.is_finite() && within >= 0.0) {
        return Err(EditError::new(format!(
            "within is {within}, must be 0 or more seconds"
        )));
    }
    if every == 0 {
        return Err(EditError::new("every must be 1 or more"));
    }
    let (rhythm, music_scope, music) = rhythm_of(project, context, of)?;
    if let Some(why) = beats::missing(&rhythm, to) {
        return Err(EditError::new(format!("clip {of}: {why}")));
    }
    let targets: Vec<f64> = beats::place(music, &rhythm, to, every)
        .iter()
        .map(|placed| placed.time)
        .collect();
    // The tracks whose cuts move, with the clips whose edges do.
    let (scope, tracks): (Scope, Vec<usize>) = match (track, clips.is_empty()) {
        (Some(_), false) => {
            return Err(EditError::new("snap takes a track or clips, not both"));
        }
        (None, true) => {
            return Err(
                EditError::new("snap needs the track whose cuts move, or the clips")
                    .hint(r#"e.g. {"op": "snap", "track": "v1", "of": "song"}"#),
            );
        }
        (Some(id), true) => {
            let scope = track_scope(project, id)?;
            let index = lanes(project, &scope)
                .iter()
                .position(|t| t.id == id)
                .expect("the track is in its scope");
            (scope, vec![index])
        }
        (None, false) => {
            let mut scope = None;
            let mut tracks = Vec::new();
            for id in clips {
                let (own, track, _) = locate(project, id)?;
                if scope.as_ref().is_some_and(|s| *s != own) {
                    return Err(EditError::new(
                        "the clips to snap are on different timelines",
                    ));
                }
                scope = Some(own);
                if !tracks.contains(&track) {
                    tracks.push(track);
                }
            }
            (scope.flatten(), tracks)
        }
    };
    if scope != music_scope {
        let name = |scope: &Scope| match scope {
            Some(id) => format!("composition {id}"),
            None => "the project".to_string(),
        };
        return Err(EditError::new(format!(
            "clip {of} is on the timeline of {}, the cuts on that of {}",
            name(&music_scope),
            name(&scope)
        ))
        .hint("snap to a clip on the same timeline as the cuts"));
    }
    let fps = project.output.fps;
    let frame = |seconds: f64| crate::Time::from_secs_f64(seconds).round_to_frame(fps);
    let at_frame = |frame: i64| tidy(fps.frame_time(frame).as_secs_f64());
    // Each cut by the clips on either side of it, in time order.
    let mut cuts: Vec<(f64, String, String)> = Vec::new();
    for &t in &tracks {
        let mut order: Vec<&Clip> = lanes(project, &scope)[t].clips.iter().collect();
        order.sort_by(|a, b| a.start.total_cmp(&b.start));
        for pair in order.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            let wanted =
                clips.is_empty() || clips.iter().any(|id| *id == before.id || *id == after.id);
            if wanted && frame(before.end()) == frame(after.start) {
                cuts.push((after.start, before.id.clone(), after.id.clone()));
            }
        }
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if cuts.is_empty() {
        notes.push("snap: no cuts there: no two clips meet".into());
        return Ok(());
    }
    let key = |issue: &Issue| (issue.code, issue.path.clone());
    let mut known: Vec<_> = context.problems(project).iter().map(key).collect();
    let one_frame = at_frame(1);
    let (mut moved, mut kept) = (0, 0);
    for (_, before, after) in cuts {
        let cut = clip_mut(project, &after)?.start;
        let name = format!("cut {before}|{after} at {cut:.3}");
        let Some(&beat) = targets
            .iter()
            .filter(|t| (*t - cut).abs() <= within + EPSILON)
            .min_by(|a, b| (*a - cut).abs().total_cmp(&(*b - cut).abs()))
        else {
            notes.push(format!(
                "{name}: stays, no {} within {within}s",
                what_one(to)
            ));
            kept += 1;
            continue;
        };
        let target = at_frame(frame(beat));
        let delta = tidy(target - cut);
        if delta.abs() < 1e-6 {
            continue;
        }
        let mut changed = project.clone();
        let rolled = (|| -> Result<(), EditError> {
            let out = clip_mut(&mut changed, &before)?;
            let tail = out.end() - target;
            trim_clip(out, 0.0, tail, true)?;
            let into = clip_mut(&mut changed, &after)?;
            let head = target - into.start;
            trim_clip(into, head, 0.0, true)?;
            into.start = target;
            for id in [&before, &after] {
                let clip = clip_mut(&mut changed, id)?;
                if clip.duration < one_frame - 1e-6 {
                    return Err(EditError::new(format!(
                        "clip {id} would be shorter than a frame"
                    )));
                }
            }
            Ok(())
        })();
        let problem = match rolled {
            Err(error) => Some(error.message),
            Ok(()) => {
                let now = context.problems(&changed);
                now.iter()
                    .find(|issue| !known.contains(&key(issue)))
                    .map(|issue| issue.message.clone())
            }
        };
        match problem {
            Some(why) => {
                notes.push(format!(
                    "{name}: stays, moving it {delta:+.3}s to the {} at {beat:.3}: {why}",
                    what_one(to)
                ));
                kept += 1;
            }
            None => {
                notes.push(format!(
                    "{name} -> {target:.3} ({delta:+.3}s), the {} at {beat:.3}",
                    what_one(to)
                ));
                *project = changed;
                known = context.problems(project).iter().map(key).collect();
                moved += 1;
            }
        }
    }
    notes.push(format!("snap: {moved} cuts moved, {kept} stayed"));
    Ok(())
}

/// One of what `pick` names: `beat`, `bar`, `accent`, `onset`.
fn what_one(pick: Pick) -> &'static str {
    pick.prefix()
}

/// Takes `head` seconds off the start of `target` and `tail` off its end
/// (negative lengthens it), keeping its start: what `trim` does to the
/// clip itself. With `free`, a clip that plays no source (text, a shape,
/// an adjustment) may grow at its head past `in` 0.
fn trim_clip(target: &mut Clip, head: f64, tail: f64, free: bool) -> Result<(), EditError> {
    let clip = target.id.clone();
    let duration = target.duration - head - tail;
    if duration <= EPSILON {
        return Err(EditError::new(format!(
            "trimming {:.3}s leaves nothing of clip {clip} ({:.3}s long)",
            head + tail,
            target.duration
        ))
        .hint("use remove_clip to delete it"));
    }
    let source_in = target.in_after_trim(head, tail);
    let sourceless = target.asset.is_none() && target.composition.is_none();
    if source_in < -EPSILON && !(free && sourceless) {
        // Played backwards, the clip ends on its `in`.
        let pace = target.speed.magnitude();
        return Err(match target.reversed() {
            false => EditError::new(format!(
                "clip {clip} has only {:.3}s of source before its start",
                target.source_in
            ))
            .hint(format!(
                "use head of at least {:.3}",
                pace.seconds_for(-target.source_in)
            )),
            true => EditError::new(format!(
                "clip {clip} plays backwards and has only {:.3}s of source after its end",
                target.source_in
            ))
            .hint(format!(
                "use tail of at least {:.3}",
                target.duration
                    - pace.seconds_for(target.source_seconds(target.duration) + target.source_in)
            )),
        });
    }
    target.source_in = tidy(source_in.max(0.0));
    target.duration = tidy(duration);
    // Animations stay where they were on the timeline, and a fade
    // does not survive losing the edge it was on.
    target.shift_keys(-head);
    if !target.keep_words() {
        return Err(EditError::new(format!(
            "trimming clip {clip} leaves none of the words of its text"
        ))
        .hint("each word stays with the part that has its middle; use remove_clip to delete it"));
    }
    if head > 0.0 {
        target.fade_in = 0.0;
    }
    if tail > 0.0 {
        target.fade_out = 0.0;
    }
    target.fade_in = target.fade_in.min(target.duration);
    target.fade_out = target.fade_out.min(target.duration - target.fade_in);
    Ok(())
}

/// `Ok` when `id` can name a new marker.
fn fresh_marker_id(project: &Project, id: &str) -> Result<(), EditError> {
    marker::valid_id(id).map_err(|problem| {
        EditError::new(format!("marker id {id:?} {problem}"))
            .hint("use letters, digits and _, e.g. hook_end; @id refers to it")
    })?;
    if marker::ids(project).contains(&id) {
        return Err(EditError::new(format!("marker {id:?} already exists"))
            .hint("pick another id, or move it with set_marker"));
    }
    Ok(())
}

fn check_marker_times(marker: &Marker) -> Result<(), EditError> {
    if !marker.at.is_finite() || marker.at < 0.0 {
        return Err(EditError::new(format!(
            "marker {} would be at {}, before the start",
            marker.id, marker.at
        )));
    }
    if !marker.duration.is_finite() || marker.duration < 0.0 {
        return Err(EditError::new(format!(
            "marker {}: duration {} is negative",
            marker.id, marker.duration
        ))
        .hint("0 marks a moment; a stretch runs from at to at + duration"));
    }
    Ok(())
}

/// Puts `marker` on `clip` at timeline seconds `at` (of the clip's own
/// timeline) for `duration`, in seconds of the clip's source.
fn anchor(clip: &Clip, marker: &mut Marker, at: f64, duration: f64) -> Result<(), EditError> {
    let local = at - clip.start;
    let fits = match duration > 0.0 {
        true => local >= -EPSILON && local + duration <= clip.duration + 1e-6,
        false => local >= -EPSILON && local < clip.duration - EPSILON,
    };
    if !fits {
        return Err(EditError::new(format!(
            "marker {} at {at:.3}{} is not inside clip {} ({:.3}-{:.3})",
            marker.id,
            match duration > 0.0 {
                true => format!("-{:.3}", at + duration),
                false => String::new(),
            },
            clip.id,
            clip.start,
            clip.end()
        ))
        .hint("a clip's marker marks a moment the clip shows; put it on the timeline instead (no clip)"));
    }
    let (a, b) = (clip.source_at(local), clip.source_at(local + duration));
    marker.at = tidy(a.min(b));
    marker.duration = tidy((b - a).abs());
    Ok(())
}

fn set_marker(
    project: &mut Project,
    id: &str,
    at: Option<&At>,
    duration: Option<f64>,
    note: Option<&str>,
    rename: Option<&str>,
) -> Result<(), EditError> {
    if let Some(new) = rename.filter(|new| *new != id) {
        fresh_marker_id(project, new)?;
    }
    // Which timeline it is on, and which clip.
    let (scope, clip) = scopes(project)
        .into_iter()
        .find_map(|scope| {
            let (markers, tracks) = match &scope {
                None => (&project.markers, &project.tracks),
                Some(id) => {
                    let composition = &project.compositions[id];
                    (&composition.markers, &composition.tracks)
                }
            };
            if markers.iter().any(|marker| marker.id == id) {
                return Some((scope, None));
            }
            let clip = tracks
                .iter()
                .flat_map(|track| &track.clips)
                .find(|clip| clip.markers.iter().any(|marker| marker.id == id))?;
            Some((scope, Some(clip.clone())))
        })
        .ok_or_else(|| unknown_marker(project, id))?;
    let at = at
        .map(|at| seconds(project, scope.as_deref(), at))
        .transpose()?;
    let markers = owner_of_marker(project, id)?;
    let target = markers
        .iter_mut()
        .find(|marker| marker.id == id)
        .expect("found above");
    if at.is_some() || duration.is_some() {
        match &clip {
            None => {
                target.at = tidy(at.unwrap_or(target.at));
                target.duration = tidy(duration.unwrap_or(target.duration));
                check_marker_times(target)?;
            }
            Some(clip) => {
                // Where it is now, in timeline seconds of the clip.
                let (a, b) = (
                    clip.seconds_showing(target.at),
                    clip.seconds_showing(target.end()),
                );
                let at = at.unwrap_or(clip.start + a.min(b));
                let duration = duration.unwrap_or((b - a).abs());
                let mut moved = target.clone();
                moved.at = at;
                moved.duration = duration;
                check_marker_times(&moved)?;
                anchor(clip, &mut moved, at, duration)?;
                *target = moved;
            }
        }
    }
    if let Some(note) = note {
        target.note = (!note.is_empty()).then(|| note.to_string());
    }
    if let Some(new) = rename {
        target.id = new.to_string();
    }
    Ok(())
}

/// The list holding the marker `id`: a timeline's or a clip's.
fn owner_of_marker<'a>(
    project: &'a mut Project,
    id: &str,
) -> Result<&'a mut Vec<Marker>, EditError> {
    let has = |markers: &Vec<Marker>| markers.iter().any(|marker| marker.id == id);
    if !marker::ids(project).contains(&id) {
        return Err(unknown_marker(project, id));
    }
    if has(&project.markers) {
        return Ok(&mut project.markers);
    }
    let composition = project
        .compositions
        .iter()
        .find(|(_, composition)| has(&composition.markers))
        .map(|(name, _)| name.clone());
    if let Some(name) = composition {
        return Ok(&mut project.compositions.get_mut(&name).unwrap().markers);
    }
    Ok(project
        .all_tracks_mut()
        .flat_map(|track| &mut track.clips)
        .map(|clip| &mut clip.markers)
        .find(|markers| has(markers))
        .expect("its id is known"))
}

fn unknown_marker(project: &Project, id: &str) -> EditError {
    let known = marker::ids(project);
    EditError::new(format!("no marker named {id:?}")).hint(format!("markers: {}", list(&known)))
}

/// The markers of the timeline `scope`.
fn markers_mut<'a>(
    project: &'a mut Project,
    scope: &Scope,
) -> Result<&'a mut Vec<Marker>, EditError> {
    match scope {
        None => Ok(&mut project.markers),
        Some(id) if project.compositions.contains_key(id) => {
            Ok(&mut project.compositions.get_mut(id).unwrap().markers)
        }
        Some(id) => Err(unknown_composition(project, id)),
    }
}

/// Moves the markers of a timeline as taking `from..to` out of it does.
fn ripple_markers(
    project: &mut Project,
    scope: &Scope,
    from: f64,
    to: f64,
    notes: &mut Vec<String>,
) {
    if let Ok(markers) = markers_mut(project, scope) {
        marker::close_gap(markers, from, to, notes);
    }
}

/// Moves the markers of a timeline as opening `length` seconds at `at` does.
fn open_markers(project: &mut Project, scope: &Scope, at: f64, length: f64) {
    if let Ok(markers) = markers_mut(project, scope) {
        marker::open_gap(markers, at, length);
    }
}

/// Moves `clips` into a new composition and leaves one clip playing it.
fn group(
    project: &mut Project,
    clips: &[String],
    composition: &str,
    clip: Option<&str>,
    track: Option<&str>,
) -> Result<(), EditError> {
    if project.compositions.contains_key(composition) {
        return Err(
            EditError::new(format!("composition {composition:?} already exists"))
                .hint("pick another id for the group"),
        );
    }
    let Some(first) = clips.first() else {
        return Err(
            EditError::new("group names no clips").hint("list the ids of the clips to group")
        );
    };
    let scope = locate(project, first)?.0;
    for id in clips {
        if locate(project, id)?.0 != scope {
            return Err(EditError::new(format!(
                "clips {first} and {id} are not on the same timeline"
            ))
            .hint("group clips of the project, or clips of one composition"));
        }
        // Inside a composition they would only see its own clips.
        let found = project.clips().find(|(_, clip)| clip.id == *id);
        if let Some((_, clip)) = found.filter(|(_, clip)| {
            clip.adjustment.is_some() || clip.blend != crate::project::BlendMode::Normal
        }) {
            let what = match clip.adjustment {
                Some(_) => "is an adjustment clip, which changes".to_string(),
                None => format!("blends ({}) with", clip.blend.name()),
            };
            return Err(EditError::new(format!(
                "clip {id} {what} what is beneath it; in a group it would only see the group's own clips"
            ))
            .hint("leave it out of the group, on a track above the group's clip"));
        }
    }
    let id = match clip {
        Some(id) => id.to_string(),
        None if project.clips().all(|(_, clip)| clip.id != composition) => composition.to_string(),
        None => fresh_id(project, &format!("{composition}_")),
    };
    if project.clips().any(|(_, clip)| clip.id == id) {
        return Err(EditError::new(format!("clip {id:?} already exists")));
    }
    if let Some(track) = track
        && !lanes(project, &scope).iter().any(|lane| lane.id == track)
    {
        return Err(unknown_track(project, track)
            .hint("the group's clip goes on a track of the timeline its clips were on"));
    }
    let mut taken: Vec<String> = project.all_tracks().map(|track| track.id.clone()).collect();
    // One track of the composition for each track the clips were on, in
    // the same order, so they keep covering each other as they did.
    let mut inside: Vec<Track> = Vec::new();
    // The track each of them came from.
    let mut lanes_of: Vec<String> = Vec::new();
    let mut home = None;
    for lane in tracks_mut(project, scope.as_deref())? {
        let (moved, kept): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut lane.clips)
            .into_iter()
            .partition(|clip| clips.contains(&clip.id));
        lane.clips = kept;
        if moved.is_empty() {
            continue;
        }
        // The topmost of their tracks, a video one if any is.
        if lane.kind == TrackKind::Video
            || home
                .as_ref()
                .is_none_or(|(_, kind)| *kind != TrackKind::Video)
        {
            home = Some((lane.id.clone(), lane.kind));
        }
        let name = (1..)
            .map(|n| match n {
                1 => format!("{composition}_{}", lane.id),
                n => format!("{composition}_{}{n}", lane.id),
            })
            .find(|name| !taken.contains(name))
            .unwrap();
        taken.push(name.clone());
        lanes_of.push(lane.id.clone());
        inside.push(Track {
            id: name,
            kind: lane.kind,
            duck: None,
            // Kept for the tracks other than the one the group's clip goes
            // on, whose own processing goes on applying to them.
            audio: lane.audio.clone(),
            note: None,
            clips: moved,
        });
    }
    let grouped = || inside.iter().flat_map(|track| &track.clips);
    let start = grouped()
        .map(|clip| clip.start)
        .fold(f64::INFINITY, f64::min);
    let end = grouped().map(Clip::end).fold(0.0, f64::max);
    for clip in inside.iter_mut().flat_map(|track| &mut track.clips) {
        clip.start = tidy(clip.start - start);
    }
    let playing: Clip = serde_json::from_value(serde_json::json!({
        "id": id,
        "composition": composition,
        "start": tidy(start),
        "duration": tidy(end - start),
    }))
    .expect("a clip that plays a composition");
    let home = track.map(str::to_string).or(home.map(|(id, _)| id));
    let home = home.expect("the clips were on some track");
    for (inner, lane) in inside.iter_mut().zip(&lanes_of) {
        if *lane == home {
            inner.audio = Default::default();
        }
    }
    track_mut(project, &home)?.clips.push(playing);
    project.compositions.insert(
        composition.to_string(),
        Composition {
            params: BTreeMap::new(),
            tracks: inside,
            markers: Vec::new(),
            note: None,
        },
    );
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

fn cut(project: &mut Project, from: f64, to: f64, notes: &mut Vec<String>) {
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
                // The cut falls inside the clip: keep both sides. Markers
                // after the cut go with the second; those inside it stay,
                // trimmed away, with the first.
                let whole = clip.clone();
                (clip.markers, _) = whole
                    .markers
                    .iter()
                    .cloned()
                    .partition(|m| marker::offset_on(&whole, m) < to - start - EPSILON);
                let mut rest = clip.clone();
                rest.markers = whole
                    .markers
                    .iter()
                    .filter(|m| !clip.markers.contains(m))
                    .cloned()
                    .collect();
                rest.start = tidy(from);
                rest.source_in = tidy(clip.in_after_trim(to - start, 0.0));
                if clip.reversed() {
                    clip.source_in = tidy(clip.in_after_trim(0.0, end - from));
                }
                rest.duration = tidy(end - to);
                rest.shift_keys(-(to - start));
                rest.keep_words();
                rest.transition = None;
                rest.fade_in = 0.0;
                rest.fade_out = rest.fade_out.min(rest.duration);
                clip.duration = tidy(from - start);
                clip.keep_words();
                clip.fade_out = 0.0;
                clip.fade_in = clip.fade_in.min(clip.duration);
                split_off.push((index, clip.id.clone(), rest));
            } else if start < from {
                if clip.reversed() {
                    clip.source_in = tidy(clip.in_after_trim(0.0, end - from));
                }
                clip.duration = tidy(from - start);
                clip.keep_words();
                clip.fade_out = 0.0;
                clip.fade_in = clip.fade_in.min(clip.duration);
            } else {
                clip.source_in = tidy(clip.in_after_trim(to - start, 0.0));
                clip.duration = tidy(end - to);
                clip.start = tidy(from);
                clip.shift_keys(-(to - start));
                clip.keep_words();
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
    // A caption whose words were all cut away has nothing left to show.
    for track in &mut project.tracks {
        track.clips.retain_mut(|clip| clip.keep_words());
    }
    marker::close_gap(&mut project.markers, from, to, notes);
}

/// Moves every clip of one timeline that starts at or after `time` by
/// `delta` seconds.
fn shift_from(project: &mut Project, scope: &Scope, time: f64, delta: f64) {
    let Ok(tracks) = tracks_mut(project, scope.as_deref()) else {
        return;
    };
    for clip in tracks.iter_mut().flat_map(|track| &mut track.clips) {
        if clip.start >= time - EPSILON {
            clip.start = tidy(clip.start + delta);
        }
    }
}

/// The timeline the track `id` is on.
fn track_scope(project: &Project, id: &str) -> Result<Scope, EditError> {
    scopes(project)
        .into_iter()
        .find(|scope| lanes(project, scope).iter().any(|track| track.id == id))
        .ok_or_else(|| unknown_track(project, id))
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

/// A timeline with a time of its own: the project's (`None`) or that of
/// the composition named.
type Scope = Option<String>;

fn scopes(project: &Project) -> Vec<Scope> {
    std::iter::once(None)
        .chain(project.compositions.keys().cloned().map(Some))
        .collect()
}

fn lanes<'a>(project: &'a Project, scope: &Scope) -> &'a [Track] {
    match scope {
        None => &project.tracks,
        Some(id) => project
            .compositions
            .get(id)
            .map_or(&[], |composition| &composition.tracks),
    }
}

fn tracks_mut<'a>(
    project: &'a mut Project,
    scope: Option<&str>,
) -> Result<&'a mut Vec<Track>, EditError> {
    match scope {
        None => Ok(&mut project.tracks),
        Some(id) if project.compositions.contains_key(id) => {
            Ok(&mut project.compositions.get_mut(id).unwrap().tracks)
        }
        Some(id) => Err(unknown_composition(project, id)),
    }
}

/// The timeline a clip is on, and its track and place there.
fn locate(project: &Project, id: &str) -> Result<(Scope, usize, usize), EditError> {
    scopes(project)
        .into_iter()
        .find_map(|scope| {
            lanes(project, &scope)
                .iter()
                .enumerate()
                .find_map(|(t, track)| {
                    track
                        .clips
                        .iter()
                        .position(|clip| clip.id == id)
                        .map(|c| (t, c))
                })
                .map(|(t, c)| (scope, t, c))
        })
        .ok_or_else(|| {
            let known: Vec<&str> = project.clips().map(|(_, clip)| clip.id.as_str()).collect();
            EditError::new(format!("no clip named {id:?}")).hint(format!("clips: {}", list(&known)))
        })
}

fn clip_mut<'a>(project: &'a mut Project, id: &str) -> Result<&'a mut Clip, EditError> {
    let (scope, track, index) = locate(project, id)?;
    Ok(&mut tracks_mut(project, scope.as_deref())?[track].clips[index])
}

fn take_clip(project: &mut Project, id: &str) -> Result<(Scope, Clip), EditError> {
    let (scope, track, index) = locate(project, id)?;
    let clip = tracks_mut(project, scope.as_deref())?[track]
        .clips
        .remove(index);
    Ok((scope, clip))
}

fn track_mut<'a>(project: &'a mut Project, id: &str) -> Result<&'a mut Track, EditError> {
    if !project.all_tracks().any(|track| track.id == id) {
        return Err(unknown_track(project, id));
    }
    Ok(project
        .all_tracks_mut()
        .find(|track| track.id == id)
        .expect("just found"))
}

fn unknown_track(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project
        .all_tracks()
        .map(|track| track.id.as_str())
        .collect();
    EditError::new(format!("no track named {id:?}")).hint(format!("tracks: {}", list(&known)))
}

fn unknown_composition(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project.compositions.keys().map(String::as_str).collect();
    EditError::new(format!("no composition named {id:?}"))
        .hint(format!("compositions: {}", list(&known)))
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
    fn cut_ranges_cuts_each_range_where_it_was() {
        // In any order, two of them overlapping: 1-2, 3-5 (from 3-4 and
        // 3.5-5), and 11-11.5, each in times from before the edit.
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "cut_ranges", "ranges": [[11, 11.5], [3, 4], [1, 2], [3.5, 5]]}]"#,
        )
        .unwrap();
        let mut q = project();
        edit(
            &mut q,
            r#"[{"op": "cut", "start": 11, "end": 11.5}, {"op": "cut", "start": 3, "end": 5}, {"op": "cut", "start": 1, "end": 2}]"#,
        )
        .unwrap();
        assert_eq!(p, q);
        assert_eq!(
            layout(&p, "v1"),
            [
                "a 0 10 1",
                "a_2 1 12 1",
                "b 2 21 5",
                "c 7 40 1",
                "c_2 8 41.5 0.5"
            ]
        );
        assert_eq!(p.tracks[1].clips.last().unwrap().end(), 8.5);

        for ranges in ["[]", "[[2, 1]]", "[[-1, 1]]"] {
            let ops = format!(r#"[{{"op": "cut_ranges", "ranges": {ranges}}}]"#);
            assert!(edit(&mut project(), &ops).is_err(), "{ranges}");
        }
    }

    #[test]
    fn assets_take_a_transcript() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "add_asset", "id": "talk", "path": "talk.mp4", "transcript": "talk.mp4.transcript.json"},
                {"op": "set_asset", "id": "x", "fields": {"transcript": "x.json"}}]"#,
        )
        .unwrap();
        assert_eq!(
            p.assets["talk"].transcript.as_deref(),
            Some("talk.mp4.transcript.json")
        );
        assert_eq!(p.assets["x"].transcript.as_deref(), Some("x.json"));
        edit(
            &mut p,
            r#"[{"op": "set_asset", "id": "x", "fields": {"transcript": null}}]"#,
        )
        .unwrap();
        assert_eq!(p.assets["x"].transcript, None);
        assert!(
            edit(
                &mut p,
                r#"[{"op": "set_asset", "id": "nope", "fields": {}}]"#
            )
            .is_err()
        );
        assert!(
            edit(
                &mut p,
                r#"[{"op": "set_asset", "id": "x", "fields": {"id": "y"}}]"#
            )
            .is_err()
        );
        assert!(
            edit(
                &mut p,
                r#"[{"op": "set_asset", "id": "x", "fields": {"speakers": 2}}]"#
            )
            .is_err()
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
    fn splitting_inside_any_ease_keeps_every_value() {
        for ease in [
            r#""out_back""#,
            r#""in_out_elastic""#,
            r#""out_bounce""#,
            "[0.68, -0.6, 0.32, 1.6]",
            r#"{"kind": "spring", "bounce": 0.5}"#,
            r#"{"kind": "steps", "count": 4}"#,
        ] {
            let mut p = project();
            edit(
                &mut p,
                &format!(
                    r#"[{{"op": "set", "clip": "b", "fields": {{
                        "position": [{{"t": 0.5, "v": [0, 0], "ease": {ease}}}, {{"t": 5, "v": [1, -0.5]}}]}}}},
                        {{"op": "split", "clip": "b", "at": 6.25}},
                        {{"op": "trim", "clip": "b_2", "head": 0.5}}]"#
                ),
            )
            .unwrap();
            let whole = project();
            let mut whole = whole.clips().find(|(_, c)| c.id == "b").unwrap().1.clone();
            edit_clip(&mut whole, ease);
            let (first, second) = (
                p.clip_mut("b").unwrap().clone(),
                p.clip_mut("b_2").unwrap().clone(),
            );
            // The keys stay where they were on the timeline, each half
            // reading them on its own clock: 2.25 s and 2.75 s in.
            for n in 0..=60 {
                let t = n as f64 * 0.1;
                let original = whole.position.at(t).unwrap();
                let half = match t < 2.25 {
                    true => first.position.at(t).unwrap(),
                    false => second.position.at(t - 2.75).unwrap(),
                };
                for i in 0..2 {
                    assert!((half[i] - original[i]).abs() < 1e-12, "{ease} at {t}");
                }
            }
        }

        // A ramp that does not overshoot plays the same source either way.
        for ease in [
            r#""in_out_quint""#,
            "[0.2, 0.8, 0.2, 1]",
            r#"{"kind": "spring", "bounce": 0}"#,
            r#""out_bounce""#,
        ] {
            let mut p = project();
            edit(
                &mut p,
                &format!(
                    r#"[{{"op": "set", "clip": "b", "fields": {{
                        "speed": [{{"t": 0, "v": 0.5, "ease": {ease}}}, {{"t": 6, "v": 2}}]}}}},
                        {{"op": "split", "clip": "b", "at": 7}}]"#
                ),
            )
            .unwrap();
            let (first, second) = (
                p.clip_mut("b").unwrap().clone(),
                p.clip_mut("b_2").unwrap().clone(),
            );
            let mut whole = first.clone();
            whole.duration = 6.0;
            assert!(
                (second.source_in - (20.0 + whole.source_seconds(3.0))).abs() < 1e-6,
                "{ease}"
            );
            for t in [0.5, 1.5, 2.9] {
                let along = second.source_in + second.source_seconds(t);
                assert!(
                    (along - (20.0 + whole.source_seconds(3.0 + t))).abs() < 1e-6,
                    "{ease}"
                );
            }
        }
    }

    /// Gives clip `b` of [`project`] the position animation of the test above.
    fn edit_clip(clip: &mut Clip, ease: &str) {
        clip.position = serde_json::from_str(&format!(
            r#"[{{"t": 0.5, "v": [0, 0], "ease": {ease}}}, {{"t": 5, "v": [1, -0.5]}}]"#
        ))
        .unwrap();
    }

    /// A caption of four words, a second each, from 1 s.
    fn caption() -> Project {
        Project::parse(
            r#"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
                "tracks": [{"id": "subs", "kind": "video", "clips": [
                    {"id": "t", "start": 1, "duration": 4, "text": {"content": "one two,\nthree four",
                     "words": [{"text": "one", "start": 0, "end": 1}, {"text": "two", "start": 1, "end": 2},
                               {"text": "three", "start": 2, "end": 3}, {"text": "four", "start": 3, "end": 4}],
                     "karaoke": {}}}]}]}"#,
        )
        .unwrap()
    }

    /// `text start-end` of each word of a clip's text, and its content.
    fn said(project: &mut Project, clip: &str) -> (String, Vec<String>) {
        let text = project.clip_mut(clip).unwrap().text.clone().unwrap();
        let words = text
            .words
            .iter()
            .map(|w| format!("{} {}-{}", w.text, w.start.unwrap(), w.end.unwrap()))
            .collect();
        (text.content, words)
    }

    #[test]
    fn splitting_and_trimming_a_caption_keep_its_words_in_place() {
        // A cut in the middle of `two` (1–2 s of the clip): it has more of
        // itself before, so it stays with the first half.
        let mut p = caption();
        edit(&mut p, r#"[{"op": "split", "clip": "t", "at": 2.6}]"#).unwrap();
        assert_eq!(
            said(&mut p, "t"),
            ("one two,".into(), vec!["one 0-1".into(), "two 1-2".into()])
        );
        assert_eq!(
            said(&mut p, "t_2"),
            (
                "three four".into(),
                vec!["three 0.4-1.4".into(), "four 1.4-2.4".into()]
            )
        );
        assert!(crate::resolve(&p, std::path::Path::new("."), &mut |_| unreachable!()).is_ok());

        // Trimming the head shifts the words like keyframes and drops the
        // one no longer said.
        let mut p = caption();
        edit(
            &mut p,
            r#"[{"op": "trim", "clip": "t", "head": 0.6, "tail": 0.6}]"#,
        )
        .unwrap();
        assert_eq!(
            said(&mut p, "t"),
            (
                "two,\nthree".into(),
                vec!["two 0.4-1.4".into(), "three 1.4-2.4".into()]
            )
        );
        // A word cut through stays when most of it is kept, and may end
        // after the clip.
        let mut p = caption();
        edit(&mut p, r#"[{"op": "trim", "clip": "t", "tail": 0.4}]"#).unwrap();
        assert_eq!(said(&mut p, "t").1.last().unwrap(), "four 3-4");
        assert!(crate::resolve(&p, std::path::Path::new("."), &mut |_| unreachable!()).is_ok());

        // Without any of its words a half would show nothing.
        let mut p = caption();
        let error = edit(&mut p, r#"[{"op": "split", "clip": "t", "at": 1.3}]"#).unwrap_err();
        assert!(
            error.message.contains("without any of the words"),
            "{}",
            error.message
        );

        // Words written without content keep no content.
        let mut p = caption();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "t", "fields": {"text": {"words": [{"text": "a", "start": 0, "end": 2}, {"text": "b", "start": 2, "end": 4}], "karaoke": {}}}},
                {"op": "split", "clip": "t", "at": 3}]"#,
        )
        .unwrap();
        assert_eq!(said(&mut p, "t"), (String::new(), vec!["a 0-2".into()]));
        assert_eq!(said(&mut p, "t_2"), (String::new(), vec!["b 0-2".into()]));

        // A cut removes the captions it leaves without words.
        let mut p = caption();
        edit(
            &mut p,
            r#"[{"op": "add_clip", "track": "subs", "clip": {"id": "u", "start": 6, "duration": 1,
                  "text": {"words": [{"text": "gone", "start": 0, "end": 0.4}], "karaoke": {}}}},
                {"op": "cut", "start": 5.9, "end": 6.5}]"#,
        )
        .unwrap();
        assert!(p.clip_mut("u").is_none());
        assert_eq!(said(&mut p, "t").1.len(), 4);
    }

    #[test]
    fn text_without_words_is_described_as_it_always_was() {
        // Render cache keys are made of this.
        let text: crate::project::Text =
            serde_json::from_str(r#"{"content": "Hi", "highlight": "Hi"}"#).unwrap();
        assert_eq!(
            format!("{text:?}"),
            r#"Text { content: "Hi", size: 0.06, color: Fixed(Color([255, 255, 255])), font: None, align: Center, max_width: 0.9, background: None, background_opacity: 0.6, outline: 0.0, outline_color: Color([0, 0, 0]), highlight: Some("Hi"), highlight_color: Color([255, 212, 0]), line_height: None }"#
        );
        assert_eq!(
            serde_json::to_string(&text).unwrap(),
            r#"{"content":"Hi","highlight":"Hi"}"#
        );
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
    fn edits_keep_keys_in_place_and_groups_refuse_what_blends() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {
                    "chroma_key": {"tolerance": [{"t": 0, "v": 0.1}, {"t": 6, "v": 0.4}], "spill": 1},
                    "blend": "screen"}},
                {"op": "trim", "clip": "b", "head": 1},
                {"op": "split", "clip": "b", "at": 6}]"#,
        )
        .unwrap();
        let (first, second) = (
            p.clip_mut("b").unwrap().clone(),
            p.clip_mut("b_2").unwrap().clone(),
        );
        let key = |clip: &Clip| clip.chroma_key.clone().unwrap();
        assert!((key(&first).tolerance.at(0.0).unwrap() - 0.15).abs() < 1e-9);
        assert!((key(&second).tolerance.at(0.0).unwrap() - 0.2).abs() < 1e-9);
        assert_eq!(key(&second).spill, key(&first).spill);
        assert_eq!(second.blend, crate::project::BlendMode::Screen);

        // A clip that blends, or an adjustment, would see only the group.
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "add_track", "id": "v2", "kind": "video"},
                {"op": "add_clip", "track": "v2", "clip": {"id": "look", "adjustment": {}, "start": 0, "duration": 2}}]"#,
        )
        .unwrap();
        for ops in [
            r#"[{"op": "group", "clips": ["a", "look"], "composition": "g"}]"#,
            r#"[{"op": "set", "clip": "a", "fields": {"blend": "multiply"}},
                {"op": "group", "clips": ["a"], "composition": "g"}]"#,
        ] {
            let error = edit(&mut p.clone(), ops).unwrap_err();
            assert!(
                error
                    .message
                    .contains("in a group it would only see the group's own clips")
                    && error.hint.is_some(),
                "{error:?}"
            );
        }
        edit(
            &mut p,
            r#"[{"op": "group", "clips": ["a", "b"], "composition": "g"}]"#,
        )
        .unwrap();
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

    #[test]
    fn edits_of_a_reversed_clip_keep_its_frames_where_they_were() {
        // b plays 20 to 26 s of x backwards: it ends on its in.
        let reversed = |ops: &str| {
            let mut p = project();
            edit(
                &mut p,
                r#"[{"op": "set", "clip": "b", "fields": {"speed": -1}}]"#,
            )
            .unwrap();
            edit(&mut p, ops).map(|()| layout(&p, "v1")[1..].to_vec())
        };
        // Its head plays the top of the stretch, so trimming it keeps in;
        // its tail plays the bottom, so trimming that moves in.
        assert_eq!(
            reversed(r#"[{"op": "trim", "clip": "b", "head": 1}]"#).unwrap(),
            ["b 5 20 5", "c 10 40 2"]
        );
        assert_eq!(
            reversed(r#"[{"op": "trim", "clip": "b", "tail": 1}]"#).unwrap(),
            ["b 4 21 5", "c 10 40 2"]
        );
        // The first half plays 26 down to 23 s, the second 23 down to 20 s.
        assert_eq!(
            reversed(r#"[{"op": "split", "clip": "b", "at": 7}]"#).unwrap(),
            ["b 4 23 3", "b_2 7 20 3", "c 10 40 2"]
        );
        assert_eq!(
            reversed(r#"[{"op": "cut", "start": 5, "end": 6}]"#).unwrap(),
            ["b 4 25 1", "b_2 5 20 4", "c 9 40 2"]
        );
        assert_eq!(
            reversed(
                r#"[{"op": "set", "clip": "b", "fields": {"speed": -2}}, {"op": "split", "clip": "b", "at": 7}]"#
            )
            .unwrap(),
            ["b 4 26 3", "b_2 7 20 3", "c 10 40 2"]
        );
        // Lengthening its tail reads below in, which has 20 s.
        let error = reversed(r#"[{"op": "trim", "clip": "b", "tail": -21}]"#).unwrap_err();
        assert_eq!(
            error.message,
            "clip b plays backwards and has only 20.000s of source after its end"
        );
        assert_eq!(error.hint.as_deref(), Some("use tail of at least -20.000"));

        // Along a ramp from 1× to 3× backwards over 2 s, 16 s of source,
        // 20 to 36 s. Without its first second, it plays from 34.5 s; the
        // half from 5 to 7 s on the timeline plays down to 29 s.
        let ramp = reversed(
            r#"[{"op": "set", "clip": "b", "fields": {"speed": [{"t": 0, "v": -1}, {"t": 2, "v": -3}]}},
                {"op": "trim", "clip": "b", "head": 1},
                {"op": "split", "clip": "b", "at": 7}]"#,
        )
        .unwrap();
        assert_eq!(ramp, ["b 5 29 2", "b_2 7 20 3", "c 10 40 2"]);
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

    /// The project with a title over a: a band (1-3) on v2 and words (1.5-3) on v3.
    fn titled() -> Project {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "add_track", "id": "v2", "kind": "video"},
                {"op": "add_track", "id": "v3", "kind": "video"},
                {"op": "add_clip", "track": "v2", "clip": {"id": "band", "shape": {"size": [1, 0.2]}, "start": 1, "duration": 2}},
                {"op": "add_clip", "track": "v2", "clip": {"id": "later", "shape": {"size": [1, 0.2]}, "start": 8, "duration": 1}},
                {"op": "add_clip", "track": "v3", "clip": {"id": "words", "text": {"content": "Hi"}, "start": 1.5, "duration": 1.5,
                    "opacity": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}}]"#,
        )
        .unwrap();
        p
    }

    #[test]
    fn grouping_moves_clips_into_a_composition_that_one_clip_plays() {
        let mut p = titled();
        edit(
            &mut p,
            r#"[{"op": "group", "clips": ["band", "words"], "composition": "title"}]"#,
        )
        .unwrap();
        // The group starts where its first clip did and its clips keep
        // their order, each on a track named after the one it was on.
        let title = &p.compositions["title"];
        let inside: Vec<String> = title
            .tracks
            .iter()
            .flat_map(|track| {
                track
                    .clips
                    .iter()
                    .map(move |c| format!("{} {} {} {}", track.id, c.id, c.start, c.duration))
            })
            .collect();
        assert_eq!(inside, ["title_v2 band 0 2", "title_v3 words 0.5 1.5"]);
        assert_eq!(layout(&p, "v2"), ["later 8 0 1"]);
        assert_eq!(
            layout(&p, "v3"),
            ["title 1 0 2"],
            "on the topmost of their tracks"
        );
        assert_eq!(
            p.clip_mut("title").unwrap().composition.as_deref(),
            Some("title")
        );
        // Animations are in each clip's own time and stay as they were.
        assert_eq!(p.clip_mut("words").unwrap().opacity.at(0.5), Some(0.5));

        // Clips inside are edited by id; a ripple stays inside the composition.
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "words", "fields": {"scale": 2}},
                {"op": "add_track", "id": "title_top", "kind": "video", "composition": "title"},
                {"op": "add_clip", "track": "title_v2", "clip": {"id": "tail", "shape": {"size": [1, 1]}, "start": 2, "duration": 1}},
                {"op": "trim", "clip": "band", "tail": 0.5, "ripple": true},
                {"op": "set_composition", "composition": "title", "fields": {"params": {"name": "Name"}}},
                {"op": "set", "clip": "title", "fields": {"params": {"name": "Ana"}, "opacity": 0.5}}]"#,
        )
        .unwrap();
        let title = &p.compositions["title"];
        assert_eq!(title.tracks.len(), 3);
        assert_eq!(title.tracks[0].clips[1].start, 1.5, "tail follows band");
        assert_eq!(layout(&p, "v1")[2], "c 10 40 2", "the project's clips stay");
        assert_eq!(title.params["name"], "Name");
        let text = p.to_json();
        assert_eq!(Project::parse(&text).unwrap(), p);
        assert!(text.contains(r#""composition": "title""#), "{text}");

        let error = edit(&mut p, r#"[{"op": "remove_composition", "id": "title"}]"#).unwrap_err();
        assert_eq!(error.message, "composition \"title\" is played by title");
        let error = edit(
            &mut p,
            r#"[{"op": "group", "clips": ["a", "band"], "composition": "mixed"}]"#,
        )
        .unwrap_err();
        assert_eq!(
            error.message,
            "clips a and band are not on the same timeline"
        );
        let error = edit(
            &mut p,
            r#"[{"op": "add_track", "id": "title_v2", "kind": "video"}]"#,
        )
        .unwrap_err();
        assert_eq!(error.message, "track \"title_v2\" already exists");
        edit(
            &mut p,
            r#"[{"op": "remove_clip", "clip": "title"}, {"op": "remove_composition", "id": "title"},
                {"op": "add_composition", "id": "fresh", "params": {"a": "b"}}]"#,
        )
        .unwrap();
        assert_eq!(p.compositions.keys().collect::<Vec<_>>(), ["fresh"]);
    }

    #[test]
    fn edits_reach_sound_processing_and_keep_pan_keys_in_place() {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "song", "fields": {"audio": {"channels": "mono", "highpass": 90,
                    "pan": [{"t": 0, "v": -1}, {"t": 12, "v": 1}]}}},
                {"op": "set_track", "track": "m", "fields": {"audio": {"compressor": {"ratio": 4}}}},
                {"op": "split", "clip": "song", "at": 6},
                {"op": "trim", "clip": "song_2", "head": 3}]"#,
        )
        .unwrap();
        let first = p.clip_mut("song").unwrap().clone();
        let second = p.clip_mut("song_2").unwrap().clone();
        assert_eq!(first.audio.pan.at(6.0), Some(0.0));
        // Nine seconds into the original clip, three into what is left of the second half.
        assert_eq!(second.audio.pan.at(0.0), Some(0.5));
        assert_eq!(second.audio.highpass, Some(90.0));
        assert_eq!(p.tracks[1].audio.compressor.as_ref().unwrap().ratio, 4.0);
        assert!(p.to_json().contains(r#""audio": {"#));
        // Grouped, clips keep their own processing; the track the group's
        // clip lands on keeps its own, and other tracks lend theirs.
        edit(
            &mut p,
            r#"[{"op": "set_track", "track": "v1", "fields": {"audio": {"lowpass": 8000}}},
                {"op": "group", "clips": ["c", "song_2"], "composition": "end"}]"#,
        )
        .unwrap();
        let end = &p.compositions["end"];
        let lowpass: Vec<Option<f64>> = end.tracks.iter().map(|t| t.audio.lowpass).collect();
        let compressor: Vec<bool> = end
            .tracks
            .iter()
            .map(|t| t.audio.compressor.is_some())
            .collect();
        assert_eq!(layout(&p, "v1").last().unwrap(), "end 9 0 3");
        assert_eq!(
            lowpass,
            [None, None],
            "the group plays on v1, under its lowpass"
        );
        assert_eq!(compressor, [false, true], "song_2 keeps m's compressor");
        assert_eq!(
            p.clip_mut("song_2").unwrap().audio.channels,
            crate::project::Channels::Mono
        );
        edit(
            &mut p,
            r#"[{"op": "set_track", "track": "m", "fields": {"audio": null}}]"#,
        )
        .unwrap();
        assert_eq!(p.tracks[1].audio, Default::default());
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

    /// The project's markers as `id at duration`.
    fn timeline_markers(project: &Project) -> Vec<String> {
        project
            .markers
            .iter()
            .map(|m| format!("{} {} {}", m.id, m.at, m.duration))
            .collect()
    }

    /// Where marker `id` is on the project's timeline, if it is.
    fn placed(project: &Project, id: &str) -> Option<(f64, f64)> {
        marker::place(project, None)
            .into_iter()
            .find(|placed| placed.id == id)
            .unwrap()
            .times()
    }

    /// The clip whose marker `id` is.
    fn holder(project: &Project, id: &str) -> String {
        project
            .clips()
            .find(|(_, clip)| clip.markers.iter().any(|m| m.id == id))
            .map(|(_, clip)| clip.id.clone())
            .unwrap_or_default()
    }

    fn noting(project: &mut Project, ops: &str) -> Result<Vec<String>, EditError> {
        let ops: Vec<Op> = match ops.trim_start().starts_with('{') {
            true => vec![serde_json::from_str(ops).unwrap()],
            false => serde_json::from_str(ops).unwrap(),
        };
        let mut notes = Vec::new();
        for op in &ops {
            apply_noting(project, op, &mut notes)?;
        }
        Ok(notes)
    }

    const MARKED: &str = r#"[{"op": "add_marker", "id": "early", "at": 1},
        {"op": "add_marker", "id": "inside", "at": 4.5, "note": "in the cut"},
        {"op": "add_marker", "id": "late", "at": 11},
        {"op": "add_marker", "id": "across", "at": 3, "duration": 3},
        {"op": "add_marker", "id": "tail", "at": 4.8, "duration": 2}]"#;

    #[test]
    fn cuts_move_later_markers_and_collapse_those_inside() {
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        let notes = noting(&mut p, r#"[{"op": "cut", "start": 4, "end": 5}]"#).unwrap();
        assert_eq!(
            timeline_markers(&p),
            [
                "early 1 0",
                "inside 4 0",
                "late 10 0",
                "across 3 2",
                "tail 4 1.8"
            ]
        );
        assert_eq!(notes.len(), 3, "{notes:#?}");
        assert!(notes[0].contains("inside was inside the removed 4.000-5.000: it is now at 4.000"));

        // Several ranges, as they were before the edit: 1-2 and 4-5, one
        // of them given by a marker that spans it.
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        noting(
            &mut p,
            r#"[{"op": "add_marker", "id": "dead_air", "at": 4, "duration": 1},
                {"op": "cut_ranges", "ranges": [[1, 2], "@dead_air"]}]"#,
        )
        .unwrap();
        assert_eq!(
            timeline_markers(&p),
            [
                "early 1 0",
                "inside 3 0",
                "late 9 0",
                "across 2 2",
                "tail 3 1.8",
                "dead_air 3 0"
            ]
        );
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 10 1", "a_2 1 12 2", "b 3 21 5", "c 8 40 2"]
        );
        // The same cut with times from markers and numbers.
        let mut q = project();
        noting(
            &mut q,
            r#"[{"op": "add_marker", "id": "from", "at": 4}, {"op": "cut", "start": "@from", "end": "@from+1"}]"#,
        )
        .unwrap();
        let mut r = project();
        noting(&mut r, r#"[{"op": "cut", "start": 4, "end": 5}]"#).unwrap();
        assert_eq!(layout(&q, "v1"), layout(&r, "v1"));
    }

    #[test]
    fn ripple_edits_move_the_markers_of_their_timeline() {
        // Trimming a's tail by 1 with ripple takes 3-4 out of the timeline.
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        noting(
            &mut p,
            r#"[{"op": "trim", "clip": "a", "tail": 1, "ripple": true}]"#,
        )
        .unwrap();
        assert_eq!(
            timeline_markers(&p),
            [
                "early 1 0",
                "inside 3.5 0",
                "late 10 0",
                "across 3 2",
                "tail 3.8 2"
            ]
        );
        // Its head: 0-1 goes, so everything after moves 1 earlier.
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        let notes = noting(
            &mut p,
            r#"[{"op": "trim", "clip": "a", "head": 1.5, "ripple": true}]"#,
        )
        .unwrap();
        assert_eq!(
            timeline_markers(&p),
            [
                "early 0 0",
                "inside 3 0",
                "late 9.5 0",
                "across 1.5 3",
                "tail 3.3 2"
            ]
        );
        assert_eq!(notes.len(), 1, "{notes:#?}");
        // Lengthening it opens the timeline instead.
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        noting(
            &mut p,
            r#"[{"op": "trim", "clip": "b", "tail": -1, "ripple": true}]"#,
        )
        .unwrap();
        assert_eq!(
            timeline_markers(&p),
            [
                "early 1 0",
                "inside 4.5 0",
                "late 12 0",
                "across 3 3",
                "tail 4.8 2"
            ]
        );
        // Without ripple nothing on the timeline moves.
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        let before = timeline_markers(&p);
        noting(
            &mut p,
            r#"[{"op": "trim", "clip": "a", "tail": 1}, {"op": "remove_clip", "clip": "c"}, {"op": "move_clip", "clip": "b", "start": 5}]"#,
        )
        .unwrap();
        assert_eq!(timeline_markers(&p), before);
        // Removing b (4-10) with ripple takes its stretch out.
        let mut p = project();
        noting(&mut p, MARKED).unwrap();
        noting(
            &mut p,
            r#"[{"op": "remove_clip", "clip": "b", "ripple": true}]"#,
        )
        .unwrap();
        assert_eq!(
            timeline_markers(&p),
            [
                "early 1 0",
                "inside 4 0",
                "late 5 0",
                "across 3 1",
                "tail 4 0"
            ]
        );
    }

    #[test]
    fn clip_markers_stay_on_their_moment_of_the_source() {
        let mut p = project();
        // b plays 20-26 of x at 4-10.
        noting(
            &mut p,
            r#"[{"op": "add_marker", "id": "laugh", "clip": "b", "at": 5, "note": "she laughs"},
                {"op": "add_marker", "id": "line", "clip": "b", "at": 8, "duration": 1}]"#,
        )
        .unwrap();
        let laugh = |p: &Project| {
            p.clips()
                .flat_map(|(_, c)| &c.markers)
                .find(|m| m.id == "laugh")
                .unwrap()
                .at
        };
        assert_eq!(laugh(&p), 21.0);
        assert_eq!(placed(&p, "laugh"), Some((5.0, 5.0)));
        assert_eq!(placed(&p, "line"), Some((8.0, 9.0)));

        // Moving the clip takes them along.
        let mut moved = p.clone();
        noting(
            &mut moved,
            r#"[{"op": "move_clip", "clip": "b", "start": 20}]"#,
        )
        .unwrap();
        assert_eq!(placed(&moved, "laugh"), Some((21.0, 21.0)));

        // Trimming its head past the moment hides it; lengthening it again
        // brings it back.
        let mut trimmed = p.clone();
        noting(&mut trimmed, r#"[{"op": "trim", "clip": "b", "head": 2}]"#).unwrap();
        assert_eq!(placed(&trimmed, "laugh"), None);
        assert_eq!(placed(&trimmed, "line"), Some((8.0, 9.0)));
        assert_eq!(laugh(&trimmed), 21.0);
        noting(
            &mut trimmed,
            r#"[{"op": "trim", "clip": "b", "head": -1.5}]"#,
        )
        .unwrap();
        assert_eq!(placed(&trimmed, "laugh"), Some((5.0, 5.0)));
        // A tail trimmed into a stretch shortens it.
        let mut tail = p.clone();
        noting(&mut tail, r#"[{"op": "trim", "clip": "b", "tail": 1.5}]"#).unwrap();
        assert_eq!(placed(&tail, "line"), Some((8.0, 8.5)));

        // Split: each half keeps what it shows, the second from the split on.
        let mut split = p.clone();
        noting(&mut split, r#"[{"op": "split", "clip": "b", "at": 5}]"#).unwrap();
        assert_eq!(
            (holder(&split, "laugh"), holder(&split, "line")),
            ("b_2".into(), "b_2".into())
        );
        assert_eq!(placed(&split, "laugh"), Some((5.0, 5.0)));
        let mut split = p.clone();
        noting(
            &mut split,
            r#"[{"op": "split", "clip": "b", "at": "@line"}]"#,
        )
        .unwrap();
        assert_eq!(
            (holder(&split, "laugh"), holder(&split, "line")),
            ("b".into(), "b_2".into())
        );

        // A cut through the clip: what is after it goes with the second
        // part, what is inside it stays with the first, trimmed away.
        let mut cut = p.clone();
        noting(&mut cut, r#"[{"op": "cut", "start": 4.5, "end": 6}]"#).unwrap();
        assert_eq!(
            (holder(&cut, "laugh"), placed(&cut, "laugh")),
            ("b".into(), None)
        );
        assert_eq!(
            (holder(&cut, "line"), placed(&cut, "line")),
            ("b_2".into(), Some((6.5, 7.5)))
        );

        // Speed: twice as fast the clip reaches 21 after 0.5 s, at half
        // speed after 2 s; a marker added on a fast clip is kept in source.
        for (speed, at) in [(2.0, 4.5), (0.5, 6.0)] {
            let mut sped = p.clone();
            noting(
                &mut sped,
                &format!(r#"[{{"op": "set", "clip": "b", "fields": {{"speed": {speed}}}}}]"#),
            )
            .unwrap();
            assert_eq!(placed(&sped, "laugh"), Some((at, at)), "speed {speed}");
        }
        let mut fast = project();
        noting(
            &mut fast,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": 2}},
                {"op": "add_marker", "id": "m", "clip": "b", "at": 5, "duration": 1}]"#,
        )
        .unwrap();
        let m = &fast.clip_mut("b").unwrap().markers[0];
        assert_eq!((m.at, m.duration), (22.0, 2.0));

        // Backwards b shows 26 at its start and 20 at its end: 21 is 1 s
        // before its end; split in two, the second half has it.
        let mut back = p.clone();
        noting(
            &mut back,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": -1}}]"#,
        )
        .unwrap();
        assert_eq!(placed(&back, "laugh"), Some((9.0, 9.0)));
        assert_eq!(placed(&back, "line"), Some((5.0, 6.0)));
        noting(&mut back, r#"[{"op": "split", "clip": "b", "at": 7}]"#).unwrap();
        assert_eq!(
            (holder(&back, "laugh"), holder(&back, "line")),
            ("b_2".into(), "b".into())
        );
        assert_eq!(placed(&back, "laugh"), Some((9.0, 9.0)));
        let mut back = project();
        noting(
            &mut back,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": -1}},
                {"op": "add_marker", "id": "m", "clip": "b", "at": 5, "duration": 1}]"#,
        )
        .unwrap();
        let m = &back.clip_mut("b").unwrap().markers[0];
        assert_eq!((m.at, m.duration), (24.0, 1.0));

        // Grouped into a composition, the clips' markers stay where they
        // were on the timeline.
        let mut grouped = p.clone();
        noting(
            &mut grouped,
            r#"[{"op": "group", "clips": ["a", "b"], "composition": "g"}]"#,
        )
        .unwrap();
        assert_eq!(placed(&grouped, "laugh"), Some((5.0, 5.0)));
        assert_eq!(placed(&grouped, "line"), Some((8.0, 9.0)));
        let inside = marker::place(&grouped, None)
            .into_iter()
            .find(|placed| placed.id == "laugh")
            .unwrap();
        assert_eq!(
            (inside.clip.as_deref(), inside.via.clone()),
            (Some("b"), vec!["g".to_string()])
        );
        // And it can be split inside the composition, at its own times.
        noting(
            &mut grouped,
            r#"[{"op": "split", "clip": "b", "at": "@laugh"}]"#,
        )
        .unwrap();
        assert_eq!(holder(&grouped, "laugh"), "b_2");
        // Removing the clip removes them.
        noting(&mut p, r#"[{"op": "remove_clip", "clip": "b"}]"#).unwrap();
        assert!(marker::ids(&p).is_empty());
    }

    #[test]
    fn markers_are_added_changed_and_removed_with_checks() {
        let mut p = project();
        noting(
            &mut p,
            r#"[{"op": "add_marker", "id": "hook_end", "at": 4.2, "note": "hook ends"},
                {"op": "add_composition", "id": "title"},
                {"op": "add_marker", "id": "inner", "composition": "title", "at": 0.5},
                {"op": "add_marker", "id": "next", "at": "@hook_end+1"}]"#,
        )
        .unwrap();
        assert_eq!(timeline_markers(&p), ["hook_end 4.2 0", "next 5.2 0"]);
        assert_eq!(p.compositions["title"].markers[0].at, 0.5);
        let fails = |ops: &str| noting(&mut p.clone(), ops).unwrap_err();
        let error = fails(r#"{"op": "add_marker", "id": "hook_end", "at": 1}"#);
        assert_eq!(error.message, r#"marker "hook_end" already exists"#);
        let error = fails(r#"{"op": "add_marker", "id": "hook end", "at": 1}"#);
        assert!(error.message.contains("letters, digits and _"), "{error:?}");
        let error = fails(r#"{"op": "add_marker", "id": "m", "at": 1, "duration": -1}"#);
        assert!(error.message.contains("negative"), "{error:?}");
        let error = fails(r#"{"op": "add_marker", "id": "m", "at": 11, "clip": "b"}"#);
        assert!(
            error.message.contains("not inside clip b (4.000-10.000)"),
            "{error:?}"
        );
        let error =
            fails(r#"{"op": "add_marker", "id": "m", "at": 5, "clip": "b", "duration": 6}"#);
        assert!(error.message.contains("not inside clip b"), "{error:?}");
        let error = fails(r#"{"op": "add_marker", "id": "m", "at": "@outro"}"#);
        assert_eq!(
            (error.message.as_str(), error.hint.as_deref()),
            (
                r#"no marker named "outro" on this timeline"#,
                Some("markers: hook_end, next, inner")
            )
        );
        let error = fails(r#"{"op": "remove_marker", "id": "outro"}"#);
        assert_eq!(
            error.hint.as_deref(),
            Some("markers: hook_end, next, inner")
        );
        let error = fails(r#"{"op": "split", "clip": "b", "at": "@nowhere"}"#);
        assert!(error.message.contains("no marker named"), "{error:?}");
        let error = fails(r#"{"op": "cut", "start": "hook_end", "end": 6}"#);
        assert!(error.message.contains("starts with @"), "{error:?}");
        let error = fails(r#"{"op": "set_project", "fields": {"output": {}}}"#);
        assert_eq!(error.hint.as_deref(), Some("use set_output"));

        noting(
            &mut p,
            r#"[{"op": "set_marker", "id": "hook_end", "at": 4, "duration": 1, "note": "", "rename": "hook"},
                {"op": "remove_marker", "id": "next"},
                {"op": "set_project", "fields": {"note": "rough cut"}},
                {"op": "set", "clip": "a", "fields": {"note": "client wants it shorter"}},
                {"op": "set_track", "track": "m", "fields": {"note": "TODO: replace music"}},
                {"op": "set_composition", "composition": "title", "fields": {"note": "lower third"}}]"#,
        )
        .unwrap();
        assert_eq!(timeline_markers(&p), ["hook 4 1"]);
        assert_eq!(p.markers[0].note, None);
        assert_eq!(p.note.as_deref(), Some("rough cut"));
        assert_eq!(
            p.clip_mut("a").unwrap().note.as_deref(),
            Some("client wants it shorter")
        );
        assert_eq!(p.tracks[1].note.as_deref(), Some("TODO: replace music"));
        assert_eq!(p.compositions["title"].note.as_deref(), Some("lower third"));
        noting(&mut p, r#"{"op": "set_project", "fields": {"note": null}}"#).unwrap();
        assert_eq!(p.note, None);

        // A clip's marker is moved in timeline seconds, within its clip.
        noting(
            &mut p,
            r#"[{"op": "add_marker", "id": "laugh", "clip": "b", "at": 5},
                {"op": "set_marker", "id": "laugh", "at": 6.5, "note": "later"}]"#,
        )
        .unwrap();
        let laugh = &p.clip_mut("b").unwrap().markers[0];
        assert_eq!((laugh.at, laugh.note.as_deref()), (22.5, Some("later")));
        let error = noting(&mut p, r#"{"op": "set_marker", "id": "laugh", "at": 2}"#).unwrap_err();
        assert!(error.message.contains("not inside clip b"), "{error:?}");
    }
    /// Media for the beat edits: `x.mp4` 30 s of picture and sound,
    /// `m.mp3` 60 s of music at 120 BPM in 4/4 from 0, a beat every 0.5 s.
    struct Music;

    impl Context for Music {
        fn rhythm(&self, path: &str) -> Result<Rhythm, String> {
            if path != "m.mp3" {
                return Err(format!("no rhythm for {path}"));
            }
            let beats = (0..120)
                .map(|i| crate::beats::Beat {
                    time: i as f64 * 0.5,
                    strength: 0.5,
                    bar: Some(i / 4 + 1),
                    position: Some(i % 4 + 1),
                })
                .collect();
            let onsets = (0..120)
                .map(|i| crate::beats::Onset {
                    time: i as f64 * 0.5,
                    strength: 0.5,
                    accent: i == 16,
                })
                .collect();
            Ok(Rhythm {
                duration: 60.0,
                tempo: Some(120.0),
                confidence: 0.9,
                tempo_range: None,
                meter: Some(4),
                beats,
                onsets,
            })
        }

        fn problems(&self, project: &Project) -> Vec<Issue> {
            let probe = &mut |path: &std::path::Path| {
                let (seconds, video) = match path.file_name().and_then(|n| n.to_str()) {
                    Some("x.mp4") => (30.0, true),
                    Some("m.mp3") => (60.0, false),
                    _ => return Err("missing".to_string()),
                };
                Ok(crate::MediaInfo {
                    duration: crate::Time::from_secs_f64(seconds),
                    still: false,
                    video: video.then(|| crate::VideoStreamInfo {
                        codec: "h264".into(),
                        width: 1920,
                        height: 1080,
                        fps: crate::FrameRate::new(30, 1),
                        pixel_format: "yuv420p".into(),
                        color: Default::default(),
                    }),
                    audio: Some(crate::AudioStreamInfo {
                        codec: "aac".into(),
                        sample_rate: 48_000,
                        channels: 2,
                    }),
                })
            };
            crate::timeline::resolve(project, std::path::Path::new("/p"), probe)
                .err()
                .unwrap_or_default()
        }
    }

    fn with_music(project: &mut Project, ops: &str) -> Result<Vec<String>, EditError> {
        let ops: Vec<Op> = match ops.trim_start().starts_with('[') {
            true => serde_json::from_str(ops).unwrap(),
            false => vec![serde_json::from_str(ops).unwrap()],
        };
        let mut notes = Vec::new();
        for op in &ops {
            apply_in(project, op, &mut notes, &Music)?;
        }
        Ok(notes)
    }

    /// Track v1 holds a, b and c with cuts at 3.9 and 7.2; m holds the
    /// song from 0, so its beats are on the half seconds of the timeline.
    fn montage(b: &str, c: &str) -> Project {
        Project::parse(&format!(
            r#"{{"version": 1, "output": {{"width": 1920, "height": 1080, "fps": 30}},
                "assets": {{"x": {{"path": "x.mp4"}}, "music": {{"path": "m.mp3"}}}},
                "tracks": [
                    {{"id": "v1", "kind": "video", "clips": [
                        {{"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 3.9}},
                        {{"id": "b", "asset": "x", "start": 3.9, {b}}},
                        {{"id": "c", "asset": "x", "start": 7.2, {c}}}]}},
                    {{"id": "m", "kind": "audio", "clips": [{{"id": "song", "asset": "music", "start": 0, "duration": 12}}]}}
                ]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn snap_rolls_cuts_onto_the_nearest_beats() {
        let mut p = montage(
            r#""in": 20, "duration": 3.3"#,
            r#""in": 2, "duration": 2.8"#,
        );
        let notes = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
        // 3.9 -> 4.0: a grows at its tail, b loses 0.1 at its head; 7.2 -> 7.0.
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 10 4", "b 4 20.1 3", "c 7 1.8 3"],
            "{notes:#?}"
        );
        assert!(
            notes[0].contains("cut a|b at 3.900 -> 4.000 (+0.100s)"),
            "{notes:#?}"
        );
        assert_eq!(notes.last().unwrap(), "snap: 2 cuts moved, 0 stayed");
        // On the beat already: nothing to do.
        let notes = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
        assert_eq!(notes, ["snap: 0 cuts moved, 0 stayed"]);
    }

    #[test]
    fn snap_follows_speed_and_playing_backwards() {
        // b plays at twice the speed; c backwards, ending on its in.
        let mut p = montage(
            r#""in": 20, "duration": 3.3, "speed": 2"#,
            r#""in": 2, "duration": 2.8, "speed": -1"#,
        );
        with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
        // b's head loses 0.1 s of timeline, 0.2 s of source; its end (in
        // 20.2 + 3.0 × 2 = 26.2) stays where it was (20 + 3.3 × 2).
        // c gains 0.2 s at its head, which played backwards is the top of
        // its stretch: in stays, it now plays 2 to 5 instead of 2 to 4.8.
        assert_eq!(layout(&p, "v1"), ["a 0 10 4", "b 4 20.2 3", "c 7 2 3"]);

        // Played backwards, c's tail moves its in.
        let mut p = montage(
            r#""in": 20, "duration": 3.3"#,
            r#""in": 2, "duration": 2.8, "speed": -1"#,
        );
        p.tracks[0].clips.push(
            serde_json::from_str(
                r#"{"id": "d", "asset": "x", "start": 10.1, "in": 3, "duration": 1}"#,
            )
            .unwrap(),
        );
        p.tracks[0].clips[2].duration = 2.9;
        with_music(&mut p, r#"{"op": "snap", "clips": ["d"], "of": "song"}"#).unwrap();
        // Only the cut into d (10.1 -> 10.0) moves: c loses 0.1 at its
        // tail, which backwards is the bottom of its stretch.
        assert_eq!(
            layout(&p, "v1"),
            [
                "a 0 10 3.9",
                "b 3.9 20 3.3",
                "c 7.2 2.1 2.8",
                "d 10 2.9 1.1"
            ]
        );
    }

    #[test]
    fn snap_leaves_a_cut_that_cannot_move_and_says_why() {
        // c has no source before its in; a's tail would run past the end
        // of x.mp4 (30 s); b's dissolve needs 0.2 s of a after its end.
        let mut p = montage(
            r#""in": 26.1, "duration": 3.3"#,
            r#""in": 0, "duration": 2.8"#,
        );
        p.tracks[0].clips[0].source_in = 26.1;
        let notes = with_music(
            &mut p,
            r#"{"op": "snap", "track": "v1", "of": "song", "within": 0.25}"#,
        )
        .unwrap();
        assert_eq!(
            layout(&p, "v1"),
            ["a 0 26.1 3.9", "b 3.9 26.1 3.3", "c 7.2 0 2.8"],
            "{notes:#?}"
        );
        assert!(
            notes[0].contains("stays") && notes[0].contains("30"),
            "{notes:#?}"
        );
        assert!(
            notes[1].contains("stays") && notes[1].contains("source before its start"),
            "{notes:#?}"
        );
        assert_eq!(notes[2], "snap: 0 cuts moved, 2 stayed");

        // A transition that would lose its handles.
        let mut p = montage(
            r#""in": 20, "duration": 3.3"#,
            r#""in": 0.25, "duration": 2.8, "transition": {"kind": "dissolve", "duration": 0.4}"#,
        );
        let notes = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
        assert_eq!(layout(&p, "v1")[2], "c 7.2 0.25 2.8");
        assert!(
            notes[1].contains("needs 0.200s of its source before its in"),
            "{notes:#?}"
        );
        assert!(p.tracks[0].clips[2].transition.is_some());

        // Too far from any beat; and nothing to snap to without bars.
        let mut p = montage(
            r#""in": 20, "duration": 3.3"#,
            r#""in": 2, "duration": 2.8"#,
        );
        let notes = with_music(
            &mut p,
            r#"{"op": "snap", "track": "v1", "of": "song", "within": 0.05}"#,
        )
        .unwrap();
        assert!(
            notes[0].ends_with("stays, no beat within 0.05s"),
            "{notes:#?}"
        );
        let error = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "a"}"#).unwrap_err();
        assert!(error.message.contains("no rhythm for x.mp4"), "{error:?}");
        let error = with_music(&mut p, r#"{"op": "snap", "of": "song"}"#).unwrap_err();
        assert!(error.message.contains("needs the track"), "{error:?}");
    }

    #[test]
    fn mark_beats_puts_bars_on_the_music_clip() {
        let mut p = montage(
            r#""in": 20, "duration": 3.3"#,
            r#""in": 2, "duration": 2.8"#,
        );
        // The song from 1 s of the file, placed at 2 s: bars at 2, 4 … of
        // the file show at 3, 5 … of the timeline.
        let song = p.clip_mut("song").unwrap();
        (song.start, song.source_in, song.duration) = (2.0, 1.0, 9.0);
        let notes = with_music(&mut p, r#"{"op": "mark_beats", "clip": "song"}"#).unwrap();
        let marks: Vec<(String, f64)> = p
            .clip_mut("song")
            .unwrap()
            .markers
            .iter()
            .map(|m| (m.id.clone(), m.at))
            .collect();
        assert_eq!(
            marks,
            [
                ("bar_2", 2.0),
                ("bar_3", 4.0),
                ("bar_4", 6.0),
                ("bar_5", 8.0)
            ]
            .map(|(id, at)| (id.to_string(), at))
        );
        assert_eq!(
            notes,
            ["marked 4 bars of clip song: bar_2 at 3.000 to bar_5 at 9.000"]
        );
        let placed = marker::place(&p, None);
        assert_eq!(
            placed.iter().map(|m| m.start.unwrap()).collect::<Vec<_>>(),
            [3.0, 5.0, 7.0, 9.0]
        );

        // Again, every second beat within a range: the bars go, replaced.
        let notes = with_music(
            &mut p,
            r#"{"op": "mark_beats", "clip": "song", "what": "beats", "every": 2, "range": [3, 4.5], "prefix": "bar"}"#,
        )
        .unwrap();
        let marks: Vec<String> = p
            .clip_mut("song")
            .unwrap()
            .markers
            .iter()
            .map(|m| m.id.clone())
            .collect();
        assert_eq!(marks, ["bar_5", "bar_7"]);
        assert!(notes[0].ends_with("replacing 4 marked before"), "{notes:?}");

        // Accents, and ids that would clash.
        with_music(
            &mut p,
            r#"{"op": "mark_beats", "clip": "song", "what": "accents"}"#,
        )
        .unwrap();
        assert!(
            p.clip_mut("song")
                .unwrap()
                .markers
                .iter()
                .any(|m| m.id == "accent_1" && m.at == 8.0)
        );
        with_music(&mut p, r#"{"op": "add_marker", "id": "beat_3", "at": 1}"#).unwrap();
        let error = with_music(
            &mut p,
            r#"{"op": "mark_beats", "clip": "song", "what": "beats"}"#,
        )
        .unwrap_err();
        assert!(
            error.message.contains("\"beat_3\" is already used"),
            "{error:?}"
        );
    }

    #[test]
    fn beats_are_placed_through_in_speed_and_direction() {
        let rhythm = Music.rhythm("m.mp3").unwrap();
        let clip = |fields: &str| -> Clip {
            serde_json::from_str(&format!(
                r#"{{"id": "s", "asset": "music", "start": 10, {fields}}}"#
            ))
            .unwrap()
        };
        let times = |clip: &Clip| -> Vec<f64> {
            beats::place(clip, &rhythm, Pick::Beats, 1)
                .iter()
                .map(|p| p.time)
                .collect()
        };
        // in 1.25: the file's 1.5, 2.0 … at 10.25, 10.75 …
        assert_eq!(
            times(&clip(r#""in": 1.25, "duration": 1.5"#)),
            [10.25, 10.75, 11.25]
        );
        // Twice as fast: two beats a second of the timeline.
        assert_eq!(
            times(&clip(r#""in": 1, "duration": 1, "speed": 2"#)),
            [10.0, 10.25, 10.5, 10.75]
        );
        // Backwards from 3 down to 1: the file's 3 is not played (the
        // clip ends before its in, at 12), 2.5 is at 10.5.
        assert_eq!(
            times(&clip(r#""in": 1, "duration": 2, "speed": -1"#)),
            [10.0, 10.5, 11.0, 11.5]
        );
        let backwards = beats::place(
            &clip(r#""in": 1, "duration": 2, "speed": -1"#),
            &rhythm,
            Pick::Beats,
            1,
        );
        assert_eq!(
            backwards.iter().map(|p| p.source).collect::<Vec<_>>(),
            [3.0, 2.5, 2.0, 1.5]
        );
        // A freeze frame plays none.
        assert!(times(&clip(r#""in": 1, "duration": 2, "speed": 0"#)).is_empty());
    }
}
