//! Semantic edits: small operations that change a project without the caller
//! rewriting its JSON.

mod censor;
mod clips;
mod compositions;
mod cuts;
mod lookup;
mod markers;
mod motion;
mod punch;
mod reframe;
mod rhythm;
mod silences;
mod structure;
mod styles;
mod sync;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

use std::collections::BTreeMap;

pub use censor::Hide;

use crate::beats::{Pick, Rhythm};
use crate::marker::{self, At, Span};
use crate::motion::{Reframe, ReframeRequest, Steady, SteadyRequest, Track, TrackRequest, Zoom};

use crate::project::{Clip, Curve, Ease, Mask, Project, TrackKind};
use crate::transcript::Transcript;
use crate::{FrameRate, Issue};
pub use motion::FollowWhat;
pub use sync::{Adjust, Silence};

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
        /// The file, relative to the project file. May be left out when
        /// `url` is given, until `dukcut fetch` downloads it.
        #[serde(default)]
        path: String,
        #[serde(default)]
        transcript: Option<String>,
        /// Frames per second of an image sequence; the project's when
        /// omitted.
        #[serde(default)]
        fps: Option<FrameRate>,
        /// Where `dukcut fetch` downloads the file from.
        #[serde(default)]
        url: Option<String>,
        /// The SHA-256 the downloaded file must have.
        #[serde(default)]
        sha256: Option<String>,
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
    /// Sets track fields, e.g. `{"duck": {"under": ["voice"]}}`. `null` resets a field to its default;
    /// a dotted name sets one nested field, e.g. `{"audio.highpass": 80}`.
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
    /// Sets fields of a clip, or with `track` instead of `clip` of every
    /// clip of that track, e.g. `{"opacity": 0.5, "mute": true}`. A field
    /// replaces its value whole (an object too); `null` resets it to its
    /// default. A dotted name sets one field inside an object and keeps the
    /// rest: `{"text.font": "Anton.ttf", "text.outline": 0.1}`.
    Set {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Every clip of this track, in place of `clip`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
        fields: Map<String, Value>,
    },
    /// Sets output fields, e.g. `{"width": 1080, "height": 1920}`; a dotted
    /// name sets one nested field, as for `set`.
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
    /// Sets composition fields, e.g. `{"params": {"name": "Name"}}`; a dotted
    /// name sets one nested field, e.g. `{"params.name": "Name"}`.
    SetComposition {
        composition: String,
        fields: Map<String, Value>,
    },
    /// Defines a look for text clips under `id`: any of the fields of
    /// `text` that say how it looks, e.g. `{"font": "fonts/Anton.ttf",
    /// "size": 0.07, "outline": 0.14}`. Text clips use it with
    /// `text.style`.
    AddStyle {
        id: String,
        #[serde(default)]
        fields: Map<String, Value>,
    },
    /// Sets fields of a style, as `set` does for a clip: a field replaces
    /// its value whole (`karaoke` too), `null` removes it, a dotted name
    /// sets one field inside an object, e.g. `{"karaoke.active_color":
    /// "#ffd400"}`. Every clip that uses the style changes with it.
    SetStyle {
        style: String,
        fields: Map<String, Value>,
    },
    /// Removes a style no clip uses.
    RemoveStyle { id: String },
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
    /// optional note, and with `chapter` the title of a chapter of the
    /// rendered file that starts there: on the project's timeline, on a composition's, or on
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
        chapter: Option<String>,
        #[serde(default)]
        clip: Option<String>,
        #[serde(default)]
        composition: Option<String>,
    },
    /// Removes a marker.
    RemoveMarker { id: String },
    /// Moves a marker to `at`, changes its `duration`, its `note` or its
    /// `chapter` title (`""` removes either) or its id (`rename`). Times
    /// are timeline seconds, as for `add_marker`.
    SetMarker {
        id: String,
        #[serde(default)]
        at: Option<At>,
        #[serde(default)]
        duration: Option<f64>,
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        chapter: Option<String>,
        #[serde(default)]
        rename: Option<String>,
    },
    /// Sets project fields: `{"note": "..."}`, `{"check": {"ignore":
    /// ["jump_cut"]}}` (or `{"check.ignore": ["jump_cut"]}`), `{"metadata":
    /// {"title": "..."}}`; `null` removes one.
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
    /// Pushes the picture in on a stretch and brings it back: the clips
    /// of `track` that play in `range` (or the one `clip`) are held
    /// `scale` times larger from the start of `range` to its end, as
    /// `scale` keyframes. The push in takes `ramp` seconds and ends at the
    /// start of `range`; the way back takes `out` seconds and starts at
    /// its end; 0 is a hard punch, a jump on that frame. Across a cut
    /// between clips that both play in `range`, both stay pushed in. A
    /// ramp that does not fit in its clip is shortened, and the notes say
    /// so. It multiplies the clip's scale where that holds still; where
    /// the clip's scale (or position) already moves, as in another
    /// punch_in, it is an error.
    PunchIn {
        #[serde(default)]
        track: Option<String>,
        #[serde(default)]
        clip: Option<String>,
        /// The stretch held pushed in, `[start, end]` in timeline seconds
        /// or marker references, or `"@id"` for a marker that spans it.
        range: Span,
        /// How far in, times the clip's scale outside the punch; 1.15 by
        /// default. Below 1 pulls out.
        #[serde(default)]
        scale: Option<f64>,
        /// Seconds the push in takes, ending at the start of `range`; 0.2
        /// by default, 0 for a hard punch.
        #[serde(default)]
        ramp: Option<f64>,
        /// Seconds the way back takes, from the end of `range`; `ramp` by default.
        #[serde(default)]
        out: Option<f64>,
        /// The point of the canvas to push in on, in the coordinates of
        /// `position` (`[0, 0]` the centre, `[1, 1]` the bottom-right
        /// corner): it stays where it is on screen, `position` moving with
        /// `scale`. The clip's own centre by default: only `scale` changes.
        #[serde(default)]
        to: Option<[f64; 2]>,
        /// The ease of both ramps; `in_out_cubic` by default.
        #[serde(default)]
        ease: Option<Ease>,
        /// The ease of the way back, when it differs from `ease`.
        #[serde(default)]
        ease_out: Option<Ease>,
    },
    /// Hides a region of the picture for a stretch: adds an adjustment
    /// clip with `region` as its mask on a new track on top (or on
    /// `track`), which pixelates, blurs or covers what every track beneath
    /// it shows there. The stretch is `range`, or as long as `clip` shows,
    /// its transitions included. Times are rounded out to whole frames.
    Censor {
        #[serde(default)]
        clip: Option<String>,
        /// `[start, end]` in timeline seconds or marker references, or
        /// `"@id"` for a marker that spans it.
        #[serde(default)]
        range: Option<Span>,
        /// Where, as a mask on the canvas: `kind` (`rect`, `ellipse`,
        /// `path`), `size`, `position`, `radius`, `feather`. Its keyframes
        /// are seconds from the start of the stretch, so it can follow
        /// what it hides. A feather is added outside the region, which is
        /// hidden in full.
        region: Mask,
        /// `pixelate` (the default), `blur` or `cover`.
        #[serde(default)]
        how: Hide,
        /// The side of a block, or the blur's radius, as a fraction of the
        /// canvas height. By default an eighth of the region's shorter
        /// side for a block, a quarter for a blur.
        #[serde(default)]
        amount: Option<f64>,
        /// A video track of the project, above the clip it hides.
        #[serde(default)]
        track: Option<String>,
        /// The new clip's id; `censor`, `censor2`, … by default.
        #[serde(default)]
        id: Option<String>,
    },
    /// Glues `clip` (a text, a shape, an image, or the mask of an
    /// adjustment clip) to a point of the footage of clip `target`: the
    /// point at `point` on the canvas at timeline second `at` is followed
    /// through the footage, before and after `at`, and written as
    /// `position` keys of `clip`, a key on as few frames as come within
    /// `tolerance` pixels of the track. Where the track is lost (the point
    /// leaves the picture or is covered) it stops, and the notes say
    /// where; the clip holds its last position after it. Its earlier keys
    /// of that position are replaced.
    Follow {
        clip: String,
        /// The clip whose footage is followed: a video on the project's
        /// own timeline.
        target: String,
        at: At,
        /// Where the point is on the canvas at `at`, as `position` writes
        /// it: `[0, 0]` the centre, `[1, 1]` the bottom-right corner.
        point: [f64; 2],
        /// Added to the tracked point, in `position` units: `[0, -0.2]`
        /// keeps the clip a tenth of the canvas above it. `[0, 0]` by default.
        #[serde(default)]
        offset: Option<[f64; 2]>,
        /// `position` (the default) or `mask`: the position of the mask of
        /// an adjustment clip.
        #[serde(default)]
        property: Option<FollowWhat>,
        /// Only this stretch of the timeline; where `clip` plays by default.
        #[serde(default)]
        range: Option<Span>,
        /// The side of the patch of picture followed, as a fraction of the
        /// footage's height; 0.08 by default.
        #[serde(default)]
        size: Option<f64>,
        /// The most the keys may stray from the track, in canvas pixels;
        /// 0.5 by default.
        #[serde(default)]
        tolerance: Option<f64>,
    },
    /// Takes the shake out of a clip's footage: the camera's motion from
    /// frame to frame (moving, turning, zooming) is found, smoothed, and
    /// the difference written as `position`, `rotation` and `scale` keys
    /// of the clip, with what those already did kept, plus the zoom that
    /// keeps the frame covered. Applying it again stabilizes the
    /// stabilized clip again: set those three back to redo it.
    Stabilize {
        clip: String,
        /// From 0 (unchanged) to 1 (held still as far as the crop allows):
        /// how much of the motion is removed; lower keeps slow, intended
        /// moves. 0.7 by default.
        #[serde(default)]
        strength: Option<f64>,
        /// `"auto"` (the default): the least zoom that keeps the frame
        /// covered, at most 1.3; or a zoom, from 1 to 4.
        #[serde(default)]
        crop: Option<Zoom>,
    },
    /// Keeps the subject of the footage in the frame of another aspect:
    /// the frame of `variant` (a 9:16 cut of a 16:9 project) is moved over
    /// the picture, shot by shot, as the variant's `focus` keys; without
    /// `variant`, each clip's `position` keys move its picture on the
    /// project's own canvas. The subject is estimated without any model,
    /// from what moves against the camera's motion, what looks like skin
    /// and what stands out from its surroundings, kept where it persists;
    /// the frame holds still while the subject stays in it, pans smoothly
    /// when it walks out, and cuts when it jumps, never across a cut of
    /// the picture. The notes give each shot's behaviour and confidence,
    /// and the shots to look at. Applying it again replaces what it wrote.
    Reframe {
        /// A variant with `fit: cover`.
        #[serde(default)]
        variant: Option<String>,
        /// The footage clips to follow; every video clip of the project's
        /// own timeline by default. Where several show at once, the one on
        /// top is followed.
        #[serde(default)]
        clips: Option<Vec<String>>,
        /// Or the footage clips of this track.
        #[serde(default)]
        track: Option<String>,
        /// From 0 (follows closely) to 1 (holds each framing as long as it
        /// can); 0.5 by default.
        #[serde(default)]
        smooth: Option<f64>,
    },
    /// Cuts the silences inside what the clips of `track` (or the `clips`
    /// listed) play, as `cut_ranges` would, leaving `keep` seconds of each
    /// silence at either side. Without `track` or `clips`, every track that
    /// does not `duck` is listened to, and a stretch is silent where all
    /// of their clips playing there are. Time where none of them plays is
    /// left alone. A silence at the start or end of the timeline is cut
    /// to its edge, keeping `keep` on its inner side only. Clips whose
    /// sound cannot be followed exactly (a speed ramp, a composition with
    /// sound) are not cut into, and the notes name them.
    CutSilences {
        #[serde(default)]
        track: Option<String>,
        #[serde(default)]
        clips: Vec<String>,
        /// Shortest silence to cut, in timeline seconds; 0.5 by default.
        #[serde(default)]
        min: Option<f64>,
        /// Seconds of silence left at each side of a cut; 0.15 by default.
        #[serde(default)]
        keep: Option<f64>,
        /// Sound below this level, in dB relative to full scale, is
        /// silence; -35 by default, as for `dukcut analyze`.
        #[serde(default)]
        threshold_db: Option<f64>,
        /// Only the silences within this stretch of the timeline.
        #[serde(default)]
        range: Option<Span>,
    },
    /// Lines up clips that recorded the same moment (a camera and a sound
    /// recorder, several cameras) by their sound: each clip of `clips` but
    /// the `reference` (the first by default) moves on the timeline so that
    /// the same moment plays at the same time, to the frame, with the rest
    /// (up to half a frame) taken up by its `in`, so its sound lines up to
    /// the sample. Or, with `asset`, `with` and `track` in place of `clips`,
    /// every clip that plays `asset` (the pieces of a camera file left by
    /// cuts) is given a clip of `with` (the recorder's file) on `track`
    /// playing the same moment. Refused when the sound does not clearly
    /// match; the notes give each clip's offset, confidence and drift.
    Sync {
        #[serde(default)]
        clips: Vec<String>,
        /// The clip that stays where it is; the first of `clips` by default.
        #[serde(default)]
        reference: Option<String>,
        /// Every clip of this asset is given a companion of `with`.
        #[serde(default)]
        asset: Option<String>,
        #[serde(default)]
        with: Option<String>,
        /// The track the companions go on.
        #[serde(default)]
        track: Option<String>,
        /// `"start"` (the default) moves the clips; `"in"` keeps them where
        /// they are and changes what they play.
        #[serde(default)]
        adjust: Adjust,
        /// `"others"` silences every clip but the reference (the camera's
        /// sound once the recorder's is the reference), `"reference"` the
        /// reference (the clips of `asset`); `"none"` by default.
        #[serde(default)]
        mute: Silence,
        /// The least confidence taken, from 0 to 1; 0.4 by default.
        #[serde(default)]
        min_confidence: Option<f64>,
        /// Takes the best match however unsure it is.
        #[serde(default)]
        force: bool,
        /// Takes out the drift between the two clocks too, with a `speed`
        /// such as 1.000012 and `pitch: "shift"` (resampled, so the sound
        /// is not stretched). Only where drift could be measured.
        #[serde(default)]
        drift: bool,
    },
}

/// Sound below this level, in dB relative to full scale, is silence: what
/// `cut_silences` and `dukcut analyze` use when not told otherwise.
pub const SILENCE_DB: f64 = -35.0;

/// What some edits need from outside the project: the rhythm of its media
/// (`mark_beats`, `snap`), where it is silent and what is said in it
/// (`cut_silences`), and whether a changed project still holds together
/// against its media (`snap`). The engine provides it; this crate does no
/// media I/O.
pub trait Context {
    /// The rhythm of the media file an asset names, `path` as the asset
    /// writes it.
    fn rhythm(&self, path: &str) -> Result<Rhythm, String>;
    /// The problems of `project` against its media, as validation reports
    /// them.
    fn problems(&self, project: &Project) -> Vec<Issue>;
    /// Every stretch of the media file an asset names (`path` as the asset
    /// writes it) where its sound stays below `threshold_db`, however
    /// short, as `(start, end)` seconds of the file in order; `None` when
    /// the file has no sound.
    fn silences(&self, path: &str, threshold_db: f64) -> Result<Option<Vec<(f64, f64)>>, String> {
        let _ = (path, threshold_db);
        Err("this needs the sound of the media, which only the dukcut command hears".into())
    }
    /// The transcript an asset names, `path` as the asset writes it.
    fn transcript(&self, path: &str) -> Result<Transcript, String> {
        Err(format!(
            "cannot read the transcript {path}: only the dukcut command reads files"
        ))
    }
    /// How the sound of the media file `other` lines up with that of
    /// `reference` (both as an asset writes its path).
    fn sync(&self, reference: &str, other: &str) -> Result<crate::sync::Match, String> {
        let _ = (reference, other);
        Err("this needs the sound of the media, which only the dukcut command hears".into())
    }
    /// Where a point of a clip's footage goes, frame by frame.
    fn track(&self, project: &Project, request: &TrackRequest) -> Result<Track, String> {
        let _ = (project, request);
        Err("this needs the pictures of the media, which only the dukcut command sees".into())
    }
    /// A clip's pose on every frame with the shake of its footage taken out.
    fn steady(&self, project: &Project, request: &SteadyRequest) -> Result<Steady, String> {
        let _ = (project, request);
        Err("this needs the pictures of the media, which only the dukcut command sees".into())
    }
    /// Where the frame goes over the footage to keep its subject in view.
    fn reframe(&self, project: &Project, request: &ReframeRequest) -> Result<Reframe, String> {
        let _ = (project, request);
        Err("this needs the pictures of the media, which only the dukcut command sees".into())
    }
}

/// Checks a `reframe` and makes the engine's request of it, for the
/// `dukcut reframe` command, which shows the plan without writing it.
pub fn reframe_request(
    project: &Project,
    variant: Option<&str>,
    clips: Option<&[String]>,
    smooth: f64,
) -> Result<ReframeRequest, EditError> {
    reframe::request(
        project,
        &reframe::Ask {
            variant,
            clips,
            track: None,
            smooth,
        },
    )
}

/// The notes `reframe` gives for a plan.
pub fn reframe_notes(plan: &Reframe, variant: Option<&str>) -> Vec<String> {
    reframe::described(plan, variant)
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
    // Moving clips around can leave a transition, or a crossing of sound,
    // with nothing before it to come in from; it is dropped (the change
    // shows in the edit's reply).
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
            | Op::CutSilences { .. }
            | Op::Sync { .. }
    ) {
        drop_orphan_transitions(project);
    }
    Ok(())
}

/// Removes the transitions, audio crossfades and split edits of clips
/// that no clip on their track ends right before, to the output frame.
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
                clip.audio.crossfade = 0.0;
                clip.audio.split = 0.0;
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

/// Applies `op` by the operation it names.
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
            fps,
            url,
            sha256,
        } => structure::add_asset(
            project,
            id,
            path,
            transcript.as_deref(),
            *fps,
            url.as_deref(),
            sha256.as_deref(),
        )?,
        Op::SetAsset { id, fields } => structure::set_asset(project, id, fields)?,
        Op::RemoveAsset { id } => structure::remove_asset(project, id)?,
        Op::AddTrack {
            id,
            kind,
            index,
            composition,
        } => structure::add_track(project, id, *kind, *index, composition.as_deref())?,
        Op::RemoveTrack { id } => structure::remove_track(project, id)?,
        Op::SetTrack { track, fields } => structure::set_track(project, track, fields)?,
        Op::AddClip { track, clip } => clips::add_clip(project, track, clip)?,
        Op::RemoveClip { clip, ripple } => clips::remove_clip(project, clip, *ripple, notes)?,
        Op::MoveClip { clip, start, track } => {
            clips::move_clip(project, clip, start.as_ref(), track.as_deref())?
        }
        Op::Trim {
            clip,
            head,
            tail,
            ripple,
        } => clips::trim(project, clip, *head, *tail, *ripple, notes)?,
        Op::Split { clip, at, new_id } => clips::split(project, clip, at, new_id.as_deref())?,
        Op::Set {
            clip,
            track,
            fields,
        } => match (clip, track) {
            (Some(clip), None) => clips::set_clip(project, clip, fields)?,
            (None, Some(track)) => clips::set_track_clips(project, track, fields)?,
            _ => {
                return Err(EditError::new("set takes either `clip` or `track`")
                    .hint("`clip` sets one clip; `track` sets every clip of a track"));
            }
        },
        Op::SetOutput { fields } => {
            project.output = merged(&project.output, fields)
                .map_err(|error| EditError::new(format!("output: {error}")))?;
        }
        Op::Cut { start, end } => cuts::cut_between(project, start, end, notes)?,
        Op::CutRanges { ranges } => cuts::cut_ranges(project, ranges, notes)?,
        Op::AddComposition { id, params } => compositions::add_composition(project, id, params)?,
        Op::RemoveComposition { id } => compositions::remove_composition(project, id)?,
        Op::SetComposition {
            composition,
            fields,
        } => compositions::set_composition(project, composition, fields)?,
        Op::AddStyle { id, fields } => styles::add_style(project, id, fields)?,
        Op::SetStyle { style, fields } => styles::set_style(project, style, fields)?,
        Op::RemoveStyle { id } => styles::remove_style(project, id)?,
        Op::Group {
            clips,
            composition,
            clip,
            track,
        } => compositions::group(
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
            chapter,
            clip,
            composition,
        } => markers::add_marker(
            project,
            id,
            at,
            *duration,
            note.as_deref(),
            chapter.as_deref(),
            clip.as_deref(),
            composition.as_deref(),
        )?,
        Op::RemoveMarker { id } => markers::remove_marker(project, id)?,
        Op::SetMarker {
            id,
            at,
            duration,
            note,
            chapter,
            rename,
        } => markers::set_marker(
            project,
            id,
            at.as_ref(),
            *duration,
            note.as_deref(),
            chapter.as_deref(),
            rename.as_deref(),
        )?,
        Op::MarkBeats {
            clip,
            what,
            every,
            prefix,
            range,
        } => rhythm::mark_beats(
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
        } => rhythm::snap(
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
        Op::CutSilences {
            track,
            clips,
            min,
            keep,
            threshold_db,
            range,
        } => silences::cut_silences(
            project,
            context,
            &silences::Listen {
                track: track.as_deref(),
                clips,
                min: min.unwrap_or(0.5),
                keep: keep.unwrap_or(0.15),
                threshold_db: threshold_db.unwrap_or(SILENCE_DB),
                range: range.as_ref(),
            },
            notes,
        )?,
        Op::Censor {
            clip,
            range,
            region,
            how,
            amount,
            track,
            id,
        } => censor::censor(
            project,
            &censor::Censor {
                clip: clip.as_deref(),
                range: range.as_ref(),
                region,
                how: *how,
                amount: *amount,
                track: track.as_deref(),
                id: id.as_deref(),
            },
            notes,
        )?,
        Op::PunchIn {
            track,
            clip,
            range,
            scale,
            ramp,
            out,
            to,
            ease,
            ease_out,
        } => {
            let ease = ease.unwrap_or(Ease::Curve(Curve::InOutCubic));
            let ramp = ramp.unwrap_or(0.2);
            punch::punch_in(
                project,
                &punch::Punch {
                    track: track.as_deref(),
                    clip: clip.as_deref(),
                    range,
                    scale: scale.unwrap_or(1.15),
                    ramp,
                    out: out.unwrap_or(ramp),
                    to: *to,
                    ease,
                    ease_out: ease_out.unwrap_or(ease),
                },
                notes,
            )?
        }
        Op::Follow {
            clip,
            target,
            at,
            point,
            offset,
            property,
            range,
            size,
            tolerance,
        } => motion::follow(
            project,
            context,
            &motion::Follow {
                clip,
                target,
                at: seconds(project, None, at)?,
                point: *point,
                offset: offset.unwrap_or([0.0, 0.0]),
                property: property.unwrap_or_default(),
                range: range.as_ref(),
                size: size.unwrap_or(crate::motion::PATCH),
                tolerance: tolerance.unwrap_or(0.5),
            },
            notes,
        )?,
        Op::Stabilize {
            clip,
            strength,
            crop,
        } => motion::stabilize(
            project,
            context,
            clip,
            strength.unwrap_or(0.7),
            crop.unwrap_or_default(),
            notes,
        )?,
        Op::Reframe {
            variant,
            clips,
            track,
            smooth,
        } => reframe::reframe(
            project,
            context,
            &reframe::Ask {
                variant: variant.as_deref(),
                clips: clips.as_deref(),
                track: track.as_deref(),
                smooth: smooth.unwrap_or(crate::motion::SMOOTH),
            },
            notes,
        )?,
        Op::Sync {
            clips,
            reference,
            asset,
            with,
            track,
            adjust,
            mute,
            min_confidence,
            force,
            drift,
        } => sync::sync(
            project,
            context,
            &sync::Sync {
                clips,
                reference: reference.as_deref(),
                asset: asset.as_deref(),
                with: with.as_deref(),
                track: track.as_deref(),
                adjust: *adjust,
                mute: *mute,
                min_confidence: min_confidence.unwrap_or(crate::sync::MIN_CONFIDENCE),
                force: *force,
                drift: *drift,
            },
            notes,
        )?,
        Op::SetProject { fields } => structure::set_project(project, fields)?,
    }
    Ok(())
}

/// Overlays `fields` on a value's own JSON and reads the result back, so any
/// field can be set and unknown ones are rejected by the type itself. A
/// field replaces what was there whole, objects too, and `null` removes it
/// (back to its default). A name with dots, `"text.font"`, reaches into
/// nested objects and sets (or with `null` removes) only that field,
/// making the objects on its way when they are missing. A number in it
/// picks an item of a list that is there (`"text.words.1.font"`): the
/// item can be reached into or replaced, not removed, as the list is
/// otherwise set whole.
fn merged<T: serde::Serialize + serde::de::DeserializeOwned>(
    value: &T,
    fields: &Map<String, Value>,
) -> Result<T, serde_json::Error> {
    use serde::de::Error;
    let mut json = serde_json::to_value(value)?;
    for (name, field) in fields {
        let mut path: Vec<&str> = name.split('.').collect();
        if path.iter().any(|part| part.is_empty()) {
            return Err(serde_json::Error::custom(format!(
                "`{name}` is not a field name or a path of them like `text.font`"
            )));
        }
        let last = path.pop().expect("split gives one part at least");
        let mut at = &mut json;
        let mut walked = String::new();
        for part in path {
            if !walked.is_empty() {
                walked.push('.');
            }
            walked.push_str(part);
            at = match at {
                Value::Object(object) => object
                    .entry(part)
                    .and_modify(|next| {
                        if next.is_null() {
                            *next = Value::Object(Map::new());
                        }
                    })
                    .or_insert_with(|| Value::Object(Map::new())),
                Value::Array(items) => item(items, part, name, &walked)?,
                _ => unreachable!("only objects and lists are walked into"),
            };
            if !at.is_object() && !at.is_array() {
                return Err(serde_json::Error::custom(format!(
                    "`{name}`: `{walked}` is not an object; set `{walked}` whole"
                )));
            }
        }
        match (at, field) {
            (Value::Object(object), Value::Null) => {
                object.remove(last);
            }
            (Value::Object(object), field) => {
                object.insert(last.to_string(), field.clone());
            }
            (Value::Array(_), Value::Null) => {
                return Err(serde_json::Error::custom(format!(
                    "`{name}`: an item of a list cannot be removed this way; set the list whole"
                )));
            }
            (Value::Array(items), field) => {
                *item(items, last, name, name)? = field.clone();
            }
            _ => unreachable!("only objects and lists are walked into"),
        }
    }
    serde_json::from_value(json)
}

/// The item of `items` that `part` of the path `name` (walked so far to
/// `walked`) numbers.
fn item<'v>(
    items: &'v mut [Value],
    part: &str,
    name: &str,
    walked: &str,
) -> Result<&'v mut Value, serde_json::Error> {
    use serde::de::Error;
    let count = items.len();
    part.parse::<usize>()
        .ok()
        .and_then(|index| items.get_mut(index))
        .ok_or_else(|| {
            serde_json::Error::custom(format!(
                "`{name}`: `{walked}` is not an item of a list of {count} (counted from 0)"
            ))
        })
}

#[cfg(test)]
mod tests;
