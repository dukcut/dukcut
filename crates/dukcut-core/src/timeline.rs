//! Turns a [`Project`] into a validated, frame-aligned [`Timeline`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use crate::caption::{Timing, WordsAt};
use crate::cube::Cube;
use crate::transcript::Transcript;

use crate::project::{
    self, Animated, Blend, BlendMode, ChromaKey, ClipAudio, Effects, Frames, Grade, Mask, MaskKind,
    Pitch, Project, Shadow, Shape, ShapeKind, Text, TrackAudio, Transition,
};
use crate::{Fit, FrameRate, MediaInfo, Time, TrackKind};

/// A problem in a project, addressed so an agent can fix it without guessing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Issue {
    /// Stable machine-readable identifier.
    pub code: &'static str,
    /// JSON pointer to the offending value.
    pub path: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Issue {
    pub fn new(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Issue {
            code,
            path: path.into(),
            message: message.into(),
            hint: None,
        }
    }

    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// A project that passed validation, with clip edges snapped to output frames.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub sample_rate: u32,
    /// R'G'B'.
    pub background: [u8; 3],
    /// A gradient shown instead of `background`.
    pub background_gradient: Option<project::Gradient>,
    /// Total length in output frames.
    pub frames: i64,
    pub tracks: Vec<Track>,
    /// The limiter on the final mix; set whenever `loudness` is.
    pub limiter: Option<project::Limiter>,
    /// Integrated loudness to normalize the mix to, in LUFS.
    pub loudness: Option<f64>,
    /// The project's compositions by id, each as it plays with its own
    /// params. Empty on the timeline of a composition.
    pub compositions: BTreeMap<String, Timeline>,
    /// Where the markers are on this timeline, in time order. They play no
    /// part in what is rendered.
    pub markers: Vec<crate::marker::Placed>,
    /// The project's (or composition's) note. No part in what is rendered.
    pub note: Option<String>,
    /// The project's `check.ignore`. No part in what is rendered.
    pub check_ignore: Vec<String>,
    /// Ids of the project's assets that no clip plays, in id order. Empty
    /// on the timeline of a composition.
    pub unused_assets: Vec<String>,
}

impl Timeline {
    /// Frames at which what the timeline plays changes: where clips and
    /// transitions begin and end, those inside the compositions it plays
    /// included. In no order, and frames may repeat. With `pictures`, only
    /// clips that show a picture count.
    pub fn edges(&self, pictures: bool) -> Vec<i64> {
        let mut edges = Vec::new();
        for clip in self.tracks.iter().flat_map(|track| &track.clips) {
            if let Some(entering) = &clip.transition {
                edges.extend([
                    clip.start_frame - entering.before,
                    clip.start_frame + entering.after,
                ]);
            }
            if pictures && !clip.changes_picture() {
                continue;
            }
            edges.extend([clip.start_frame, clip.end_frame]);
            if let Source::Composition(nested) = &clip.source {
                let shown = clip.shown();
                let offset = clip.start_frame - nested.first;
                edges.extend(
                    nested
                        .timeline
                        .edges(pictures)
                        .into_iter()
                        .map(|edge| edge + offset)
                        .filter(|edge| shown.contains(edge)),
                );
            }
        }
        edges
    }

    /// Frames at which a caption's words change how it looks (see
    /// [`crate::caption`]), those inside the compositions it plays
    /// included. These are not [`Timeline::edges`]: render pieces run
    /// across them and describe the words frame by frame instead, so a
    /// caption does not cut the video into many short pieces.
    pub fn caption_changes(&self) -> Vec<i64> {
        let mut frames = Vec::new();
        for clip in self.tracks.iter().flat_map(|track| &track.clips) {
            let shown = clip.shown();
            match &clip.source {
                Source::Text { text, .. } => {
                    if let Some(timing) = Timing::of(text, self.fps) {
                        frames.extend(
                            timing
                                .changes()
                                .into_iter()
                                .map(|frame| frame + clip.start_frame)
                                .filter(|frame| shown.contains(frame)),
                        );
                    }
                }
                Source::Composition(nested) => {
                    let offset = clip.start_frame - nested.first;
                    frames.extend(
                        nested
                            .timeline
                            .caption_changes()
                            .into_iter()
                            .map(|frame| frame + offset)
                            .filter(|frame| shown.contains(frame)),
                    );
                }
                _ => {}
            }
        }
        frames
    }

    /// Every clip with its track, those inside the compositions on the
    /// timeline included, each composition's after the clip that plays it.
    pub fn all_clips(&self) -> Vec<(&Track, &Clip)> {
        let mut clips = Vec::new();
        for track in &self.tracks {
            for clip in &track.clips {
                clips.push((track, clip));
                if let Source::Composition(nested) = &clip.source {
                    clips.extend(nested.timeline.all_clips());
                }
            }
        }
        clips
    }

    pub fn duration(&self) -> Time {
        self.fps.frame_time(self.frames)
    }

    pub fn clip_count(&self) -> usize {
        self.tracks.iter().map(|track| track.clips.len()).sum()
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    /// Sorted by start, never overlapping.
    pub clips: Vec<Clip>,
    pub duck: Option<Duck>,
    /// Filters, EQ, gate and compressor of the track's summed sound.
    pub audio: TrackAudio,
    /// No part in what is rendered.
    pub note: Option<String>,
}

/// A track's ducking, with the tracks that trigger it as indices.
#[derive(Clone, Debug, PartialEq)]
pub struct Duck {
    /// Indices into the timeline's tracks, never this track's own.
    pub under: Vec<usize>,
    pub amount_db: f64,
    pub threshold_db: f64,
    /// Seconds.
    pub attack: f64,
    pub hold: f64,
    pub release: f64,
}

impl Track {
    /// The clip covering output frame `frame`, if any. During a transition
    /// this is the clip whose own frames these are; see [`Track::playing`].
    pub fn clip_at(&self, frame: i64) -> Option<(usize, &Clip)> {
        let index = self.clips.partition_point(|clip| clip.end_frame <= frame);
        self.clips
            .get(index)
            .filter(|clip| clip.start_frame <= frame)
            .map(|clip| (index, clip))
    }

    /// What the track plays at `frame`: one clip, or two in a transition.
    pub fn playing(&self, frame: i64) -> Option<Playing<'_>> {
        let (index, clip) = self.clip_at(frame)?;
        let blend = |from: usize, to: usize| {
            let (outgoing, incoming) = (&self.clips[from], &self.clips[to]);
            let entering = incoming.transition.as_ref()?;
            let first = incoming.start_frame - entering.before;
            (first..incoming.start_frame + entering.after)
                .contains(&frame)
                .then_some(Playing::Transition {
                    from: (from, outgoing),
                    to: (to, incoming),
                    entering,
                    step: frame - first,
                })
        };
        let entering = index.checked_sub(1).and_then(|from| blend(from, index));
        let leaving = (index + 1 < self.clips.len())
            .then(|| blend(index, index + 1))
            .flatten();
        Some(entering.or(leaving).unwrap_or(Playing::Clip(index, clip)))
    }
}

/// What one track plays at one frame.
#[derive(Clone, Copy, Debug)]
pub enum Playing<'a> {
    Clip(usize, &'a Clip),
    /// Two clips, each with its index on the track.
    Transition {
        from: (usize, &'a Clip),
        to: (usize, &'a Clip),
        entering: &'a Entering,
        /// Frames since the transition began.
        step: i64,
    },
}

impl<'a> Playing<'a> {
    /// The clips heard and seen, outgoing first.
    pub fn clips(&self) -> Vec<(usize, &'a Clip)> {
        match *self {
            Playing::Clip(index, clip) => vec![(index, clip)],
            Playing::Transition { from, to, .. } => vec![from, to],
        }
    }
}

/// How a clip takes over from the one before it, in output frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Entering {
    pub style: Transition,
    /// Frames of the transition before the cut, when the previous clip
    /// plays on past its end, and after it, when this one has started.
    pub before: i64,
    pub after: i64,
}

impl Entering {
    pub fn frames(&self) -> i64 {
        self.before + self.after
    }

    /// How far the picture has gone from the outgoing clip to the incoming
    /// one at `step` frames in, from 0 to 1, sampled mid-frame like fades.
    pub fn progress(&self, step: i64) -> f64 {
        ((step as f64 + 0.5) / self.frames() as f64).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub id: String,
    /// First output frame the clip covers.
    pub start_frame: i64,
    /// One past the last output frame the clip covers.
    pub end_frame: i64,
    pub source: Source,
    /// Part of the source picture shown: `[x, y, width, height]` fractions.
    pub crop: Option<Animated<[f64; 4]>>,
    pub fit: Fit,
    /// Corner rounding as a fraction of the canvas height at scale 1.
    pub radius: Animated<f64>,
    pub scale: Animated<f64>,
    pub position: Animated<[f64; 2]>,
    pub opacity: Animated<f64>,
    /// Degrees clockwise about the picture's center.
    pub rotation: Animated<f64>,
    /// The shape the picture is cut to.
    pub mask: Option<Mask>,
    pub shadow: Option<Shadow>,
    pub grade: Grade,
    /// The LUT `grade.lut` names, read from its file.
    pub lut: Option<Arc<Cube>>,
    pub effects: Effects,
    /// Makes a color of the picture transparent, before anything else.
    pub chroma_key: Option<ChromaKey>,
    /// How the picture combines with what is beneath it.
    pub blend: BlendMode,
    /// Frames over which the clip fades in and out.
    pub fade_in: i64,
    pub fade_out: i64,
    pub gain_db: Animated<f64>,
    /// Channels, filters, EQ, gate, compressor and pan of its sound.
    pub audio: ClipAudio,
    /// Source seconds played per timeline second; 0 holds one frame and
    /// below 0 plays backwards. Keyframes make a speed ramp.
    pub speed: Animated<f64>,
    pub pitch: Pitch,
    /// How its pictures are made between and across source frames.
    pub frames: Frames,
    /// How it comes in from the clip that ends where it starts.
    pub transition: Option<Entering>,
    /// Frames it plays before `start_frame`, in its own transition, and
    /// after `end_frame`, in the next clip's.
    pub lead_in: i64,
    pub lead_out: i64,
    /// No part in what is rendered.
    pub note: Option<String>,
}

/// What a clip plays.
#[derive(Clone, Debug)]
pub enum Source {
    Media(Media),
    Text {
        text: Text,
        /// The font file to use; a system font when `None`.
        font: Option<PathBuf>,
    },
    Shape(Shape),
    Composition(Nested),
    /// Nothing of its own: the clip's grade and effects change what is
    /// drawn beneath it.
    Adjustment,
}

/// A composition as one clip plays it.
#[derive(Clone, Debug)]
pub struct Nested {
    /// Id of the composition.
    pub id: String,
    /// Its tracks, with the clip's params filled in. Frame 0 is the start
    /// of the composition.
    pub timeline: Box<Timeline>,
    /// The frame of the composition shown at the clip's first frame.
    pub first: i64,
    /// Whether the clip draws it.
    pub picture: bool,
    /// Whether the clip contributes its sound.
    pub audio: bool,
}

#[derive(Clone, Debug)]
pub struct Media {
    /// Id of the asset.
    pub asset: String,
    pub path: PathBuf,
    /// The clip's `in`: the source time shown at its first frame, or, when
    /// it plays backwards, where the stretch it plays ends, at its last.
    pub source_in: Time,
    /// Total length of the asset.
    pub source_duration: Time,
    /// Source picture size, when the clip is drawn.
    pub picture: Option<(u32, u32)>,
    /// A single image rather than moving video.
    pub still: bool,
    /// Whether the clip contributes sound.
    pub audio: bool,
    /// Whether the asset has sound at all.
    pub has_sound: bool,
    /// What is said in the asset, when it names a transcript. It plays no
    /// part in what is rendered.
    pub transcript: Option<Arc<Transcript>>,
}

impl Clip {
    pub fn media(&self) -> Option<&Media> {
        match &self.source {
            Source::Media(media) => Some(media),
            Source::Text { .. }
            | Source::Shape(_)
            | Source::Composition(_)
            | Source::Adjustment => None,
        }
    }

    /// The composition the clip plays, and the frame of it that output
    /// frame `frame` shows.
    pub fn nested(&self, frame: i64) -> Option<(&Nested, i64)> {
        match &self.source {
            Source::Composition(nested) => Some((nested, frame - self.start_frame + nested.first)),
            _ => None,
        }
    }

    /// Whether the clip draws something on the canvas. An adjustment
    /// clip draws nothing of its own; see [`Clip::changes_picture`].
    pub fn shows_picture(&self) -> bool {
        match &self.source {
            Source::Media(media) => media.picture.is_some(),
            Source::Composition(nested) => nested.picture,
            Source::Text { .. } | Source::Shape(_) => true,
            Source::Adjustment => false,
        }
    }

    /// Whether the clip changes the picture: it draws something, or it is
    /// an adjustment clip that changes what is beneath it.
    pub fn changes_picture(&self) -> bool {
        self.shows_picture() || self.is_adjustment()
    }

    pub fn is_adjustment(&self) -> bool {
        matches!(self.source, Source::Adjustment)
    }

    /// Whether what the clip shows depends on what is beneath it, beyond
    /// covering it: an adjustment clip, or a picture with a blend mode.
    pub fn uses_backdrop(&self) -> bool {
        self.is_adjustment() || (self.blend != BlendMode::Normal && self.shows_picture())
    }

    /// Whether the clip contributes sound.
    pub fn plays_audio(&self) -> bool {
        match &self.source {
            Source::Media(media) => media.audio,
            Source::Composition(nested) => nested.audio,
            Source::Text { .. } | Source::Shape(_) | Source::Adjustment => false,
        }
    }

    /// Seconds from the start of the clip to the start of `frame`.
    pub fn local_seconds(&self, frame: i64, fps: FrameRate) -> f64 {
        (fps.frame_time(frame) - fps.frame_time(self.start_frame)).as_secs_f64()
    }

    /// The source time on screen at `frame`: `in` plus the time since the
    /// clip's start times `speed` (along a ramp, the speeds added up over
    /// that time), to the nearest flick. A still stays on
    /// its one picture.
    ///
    /// Played backwards, the clip mirrors that: it plays the same stretch
    /// of source, `in` to `in` plus its length times `|speed|`, from its
    /// end down, and `frame` shows the source time reached at the frame's
    /// end. At `-1` its frames are those of the clip at `1` in reverse
    /// order.
    pub fn source_time(&self, frame: i64, fps: FrameRate) -> Time {
        let elapsed = |frame: i64| fps.frame_time(frame) - fps.frame_time(self.start_frame);
        match self.reversed() {
            false => self.source_position(elapsed(frame), fps),
            true => self.source_position(elapsed(frame + 1), fps),
        }
    }

    /// Where in its source the clip is `elapsed` after its start: `in` plus
    /// the source played, or, played backwards, the top of its stretch of
    /// source less what has been played. A still stays on its one picture.
    pub fn source_position(&self, elapsed: Time, fps: FrameRate) -> Time {
        match self.media() {
            Some(media) if !media.still => match self.reversed() {
                false => media.source_in + self.source_span(elapsed),
                true => {
                    let length = fps.frame_time(self.end_frame) - fps.frame_time(self.start_frame);
                    media.source_in + self.source_span(length) - self.source_span(elapsed)
                }
            },
            _ => Time::ZERO,
        }
    }

    /// How much source the clip plays from its start to `elapsed` after it,
    /// whichever way it plays it; negative before its start.
    pub fn source_span(&self, elapsed: Time) -> Time {
        match self.speed.fixed() {
            Some(1.0 | -1.0) => elapsed,
            Some(speed) => Time((elapsed.0 as f64 * speed.abs()).round() as i64),
            None => {
                let played = self.speed.integral(elapsed.as_secs_f64());
                Time::from_secs_f64(match self.reversed() {
                    true => -played,
                    false => played,
                })
            }
        }
    }

    /// Whether the clip plays its source backwards: its speed is negative.
    pub fn reversed(&self) -> bool {
        self.speed.reverses()
    }

    /// The stretch of source output frame `frame` covers, from its lower
    /// end up: from the time it shows ([`Clip::source_time`]) to where the
    /// next frame starts, or played backwards, to where the previous one
    /// does. At speed 1 it is one output frame long; empty for a freeze
    /// frame or a still.
    pub fn source_frame_span(&self, frame: i64, fps: FrameRate) -> (Time, Time) {
        let elapsed = |frame: i64| fps.frame_time(frame) - fps.frame_time(self.start_frame);
        let (a, b) = (
            self.source_position(elapsed(frame), fps),
            self.source_position(elapsed(frame + 1), fps),
        );
        (a.min(b), a.max(b))
    }

    /// Whether the clip mixes source frames into its pictures: it plays
    /// moving video with `frames` set to `blend` and is no freeze frame.
    pub fn blends_frames(&self) -> bool {
        self.frames == Frames::Blend
            && !self.is_frozen()
            && self
                .media()
                .is_some_and(|media| !media.still && media.picture.is_some())
    }

    /// Every frame the clip is seen or heard in, transitions included.
    pub fn shown(&self) -> std::ops::Range<i64> {
        self.start_frame - self.lead_in..self.end_frame + self.lead_out
    }

    /// Seconds of the timeline the clip could be extended by at its start
    /// and its end before it runs out of source; `None` when unlimited.
    pub fn spare(&self, fps: FrameRate) -> (Option<f64>, Option<f64>) {
        if let Source::Composition(nested) = &self.source {
            let seconds = |frames: i64| fps.frame_time(frames.max(0)).as_secs_f64();
            let out = nested.first + self.end_frame - self.start_frame;
            return (
                Some(seconds(nested.first)),
                Some(seconds(nested.timeline.frames - out)),
            );
        }
        match self.media() {
            Some(media) if !media.still && !self.is_frozen() => {
                let length = fps.frame_time(self.end_frame) - fps.frame_time(self.start_frame);
                let played = self.source_span(length);
                let out = media.source_in + played;
                let below = media.source_in.as_secs_f64();
                let above = (media.source_duration - out).as_secs_f64().max(0.0);
                // Played backwards, the clip's start is the top of its
                // stretch of source and its end is `in`.
                let (at_start, at_end) = match self.reversed() {
                    true => (above, below),
                    false => (below, above),
                };
                let pace = self.speed.magnitude();
                match pace.fixed() {
                    Some(speed) => (Some(at_start / speed), Some(at_end / speed)),
                    // A ramp goes on at its first speed before its first
                    // key and at its last after the last one.
                    None => {
                        // All the source from where the clip starts on.
                        let whole = match self.reversed() {
                            true => out.as_secs_f64(),
                            false => (media.source_duration - media.source_in).as_secs_f64(),
                        };
                        let end = pace.seconds_for(whole) - length.as_secs_f64();
                        (Some(-pace.seconds_for(-at_start)), Some(end.max(0.0)))
                    }
                }
            }
            _ => (None, None),
        }
    }

    /// Whether the clip plays its source at another pace than its own,
    /// or holds a single frame of it.
    pub fn is_sped(&self) -> bool {
        self.speed != Animated::Fixed(1.0)
    }

    /// Whether the clip holds one frame of its source.
    pub fn is_frozen(&self) -> bool {
        self.speed == Animated::Fixed(0.0)
    }

    /// How far the fades let the clip through at `position` frames from its
    /// start (fractions allowed), from 0 to 1.
    pub fn fade(&self, position: f64) -> f64 {
        let length = (self.end_frame - self.start_frame) as f64;
        let rise = if self.fade_in > 0 {
            position / self.fade_in as f64
        } else {
            1.0
        };
        let fall = if self.fade_out > 0 {
            (length - position) / self.fade_out as f64
        } else {
            1.0
        };
        rise.min(fall).clamp(0.0, 1.0)
    }

    /// Opacity at `frame`, fades included.
    pub fn opacity_at(&self, frame: i64, fps: FrameRate) -> f64 {
        // Sampled mid-frame so the first frame of a fade-in is not fully transparent.
        let fade = self.fade((frame - self.start_frame) as f64 + 0.5);
        self.opacity
            .at(self.local_seconds(frame, fps))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
            * fade
    }

    /// Linear audio gain at `position` frames from the clip's start, fades included.
    pub fn gain_at(&self, position: f64, fps: FrameRate) -> f64 {
        let seconds = position * fps.den as f64 / fps.num as f64;
        10f64.powf(self.gain_db.at(seconds).unwrap_or(0.0) / 20.0) * self.fade(position)
    }

    /// Stereo balance at `position` frames from the clip's start, from -1 to 1.
    pub fn pan_at(&self, position: f64, fps: FrameRate) -> f64 {
        let seconds = position * fps.den as f64 / fps.num as f64;
        self.audio.pan.at(seconds).unwrap_or(0.0).clamp(-1.0, 1.0)
    }

    /// How far the words of a caption have got at `frame`; `None` for any
    /// other clip, and for text whose look does not follow its words.
    pub fn words_at(&self, frame: i64, fps: FrameRate) -> Option<WordsAt> {
        match &self.source {
            Source::Text { text, .. } => {
                Timing::of(text, fps).map(|timing| timing.at(frame - self.start_frame))
            }
            _ => None,
        }
    }

    /// Whether the clip looks the same on every frame it covers, apart from
    /// its source moving forward. The words of a caption are not counted:
    /// see [`Clip::words_at`].
    pub fn is_steady(&self) -> bool {
        self.fade_in == 0
            && self.fade_out == 0
            && self.scale.fixed().is_some()
            && self.position.fixed().is_some()
            && self.opacity.fixed().is_some()
            && self.rotation.fixed().is_some()
            && self.gain_db.fixed().is_some()
            && self.audio.pan.fixed().is_some()
            && self.speed.fixed().is_some()
            && self.looks_fixed()
            && self.grade.is_fixed()
            && self.effects.is_fixed()
    }

    /// Whether crop, corners, mask, chroma key and color stay as they are
    /// for the whole clip.
    pub fn looks_fixed(&self) -> bool {
        self.radius.fixed().is_some()
            && self.crop.as_ref().is_none_or(|crop| crop.fixed().is_some())
            && self.mask.as_ref().is_none_or(Mask::is_fixed)
            && self.chroma_key.as_ref().is_none_or(ChromaKey::is_fixed)
            && match &self.source {
                Source::Media(_) | Source::Composition(_) | Source::Adjustment => true,
                Source::Text { text, .. } => text.color.fixed().is_some(),
                Source::Shape(shape) => shape.is_fixed(),
            }
    }
}

/// Validates `project` and resolves it against its media.
///
/// `base` is the directory asset paths are relative to. `probe` inspects one
/// media file; it is called once per asset that a clip uses. Every problem
/// found is reported, not just the first.
pub fn resolve(
    project: &Project,
    base: &Path,
    probe: &mut dyn FnMut(&Path) -> Result<MediaInfo, String>,
) -> Result<Timeline, Vec<Issue>> {
    let mut issues = Vec::new();
    let output = &project.output;

    if project.version != project::VERSION {
        issues.push(
            Issue::new(
                "unsupported_version",
                "/version",
                format!("version {} is not supported", project.version),
            )
            .hint(format!("set version to {}", project::VERSION)),
        );
    }
    for (name, value) in [("width", output.width), ("height", output.height)] {
        if value == 0 || value % 2 != 0 || value > 8192 {
            issues.push(
                Issue::new(
                    "invalid_size",
                    format!("/output/{name}"),
                    format!("{name} is {value}"),
                )
                .hint("use an even number between 2 and 8192"),
            );
        }
    }
    if !(8_000..=192_000).contains(&output.sample_rate) {
        issues.push(
            Issue::new(
                "invalid_sample_rate",
                "/output/sample_rate",
                format!("sample_rate is {}", output.sample_rate),
            )
            .hint("use 48000"),
        );
    }

    if let project::Background::Gradient(gradient) = &output.background {
        issues.extend(gradient_issues(
            gradient,
            "/output/background",
            "output background",
            true,
        ));
    }

    issues.extend(crate::marker::issues(project));
    for (index, entry) in project
        .check
        .iter()
        .flat_map(|check| check.ignore.iter())
        .enumerate()
    {
        if let Err(problem) = project::check_ignore_entry(entry) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("/check/ignore/{index}"),
                    format!("check.ignore entry {entry:?}: {problem}"),
                )
                .hint(format!(
                    "use a code, or a code and a clip or track id as in \"upscaled:logo\"; the codes are {}",
                    project::CHECK_CODES.join(", ")
                )),
            );
        }
    }
    let (order, looping, cycles) = composition_order(project);
    issues.extend(cycles);
    let transcripts = read_transcripts(project, base, &mut issues);
    let mut env = Env {
        project,
        base,
        probe,
        media: BTreeMap::new(),
        luts: BTreeMap::new(),
        transcripts,
        track_ids: HashSet::new(),
        clip_ids: HashSet::new(),
        issues,
        broken: looping,
        quiet: false,
    };
    // Each composition on its own first, with its own params, so that its
    // problems are reported once and where they are.
    let mut compositions = BTreeMap::new();
    for id in order {
        if env.broken.contains(id) {
            continue;
        }
        let composition = &project.compositions[id];
        let prefix = format!("/compositions/{}", pointer(id));
        let before = env.issues.len();
        let resolved = resolve_tracks(
            &mut env,
            &composition.tracks,
            &prefix,
            Some(&composition.params),
        );
        for (t, track) in composition.tracks.iter().enumerate() {
            if track.duck.is_some() {
                env.issues.push(
                    Issue::new(
                        "invalid_value",
                        format!("{prefix}/tracks/{t}/duck"),
                        format!("track {}: tracks of a composition cannot duck", track.id),
                    )
                    .hint("duck the project track that plays the composition instead"),
                );
            }
        }
        let mut resolved = nested_timeline(output, resolved);
        resolved.markers = crate::marker::place(project, Some(id));
        resolved.note = composition.note.clone();
        if env.issues.len() == before && resolved.frames == 0 {
            env.issues.push(
                Issue::new(
                    "empty_composition",
                    format!("{prefix}/tracks"),
                    format!("composition {id} has no clips"),
                )
                .hint("add a track with at least one clip to it, or remove it"),
            );
        }
        match env.issues.len() == before {
            true => {
                compositions.insert(id.to_string(), resolved);
            }
            false => {
                env.broken.insert(id);
            }
        }
    }
    let mut tracks = resolve_tracks(&mut env, &project.tracks, "", None);
    let unused_assets: Vec<String> = project
        .assets
        .keys()
        .filter(|id| !env.media.contains_key(id.as_str()))
        .cloned()
        .collect();
    let mut issues = env.issues;
    let mixing = mixing_issues(project);
    if mixing.is_empty() {
        for (resolved, track) in tracks.iter_mut().zip(&project.tracks) {
            resolved.duck = track.duck.as_ref().map(|duck| Duck {
                // A set: a track named twice must not count twice in the level.
                under: duck
                    .under
                    .iter()
                    .filter_map(|id| project.tracks.iter().position(|t| t.id == *id))
                    .collect::<std::collections::BTreeSet<usize>>()
                    .into_iter()
                    .collect(),
                amount_db: duck.amount_db,
                threshold_db: duck.threshold_db,
                attack: duck.attack,
                hold: duck.hold,
                release: duck.release,
            });
        }
    }
    issues.extend(mixing);

    let frames = tracks
        .iter()
        .filter_map(|track| track.clips.last())
        .map(|clip| clip.end_frame)
        .max()
        .unwrap_or(0);
    if issues.is_empty() && frames == 0 {
        issues.push(
            Issue::new("empty_timeline", "/tracks", "the project has no clips")
                .hint("add a track with at least one clip"),
        );
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    Ok(Timeline {
        width: output.width,
        height: output.height,
        fps: output.fps,
        sample_rate: output.sample_rate,
        background: match &output.background {
            project::Background::Color(color) => color.0,
            project::Background::Gradient(_) => [0; 3],
        },
        background_gradient: match &output.background {
            project::Background::Color(_) => None,
            project::Background::Gradient(gradient) => Some(gradient.clone()),
        },
        frames,
        tracks,
        limiter: output
            .limiter
            .clone()
            .or_else(|| output.loudness.map(|_| project::Limiter::default())),
        loudness: output.loudness,
        compositions,
        markers: crate::marker::place(project, None),
        note: project.note.clone(),
        check_ignore: project
            .check
            .as_ref()
            .map_or_else(Vec::new, |check| check.ignore.clone()),
        unused_assets,
    })
}

/// What resolving needs to know and remember across tracks.
struct Env<'p, 'f> {
    project: &'p Project,
    base: &'p Path,
    probe: &'f mut dyn FnMut(&Path) -> Result<MediaInfo, String>,
    /// What probing each asset gave; `None` when it could not be read.
    media: BTreeMap<&'p str, Option<MediaInfo>>,
    /// Each LUT file read, or the issue code and message reading it gave.
    luts: BTreeMap<PathBuf, Result<Arc<Cube>, (&'static str, String)>>,
    /// The transcript of each asset that names a readable one.
    transcripts: BTreeMap<&'p str, Arc<Transcript>>,
    track_ids: HashSet<&'p str>,
    clip_ids: HashSet<&'p str>,
    issues: Vec<Issue>,
    /// Compositions that have problems of their own, already reported.
    broken: BTreeSet<&'p str>,
    /// Set while a composition is resolved again for a clip that plays
    /// it: its ids were checked the first time.
    quiet: bool,
}

/// Resolves `tracks`, those of the project or of one composition, found
/// at JSON pointer `prefix`. Inside a composition, `params` holds the
/// values its text shows.
fn resolve_tracks<'p>(
    env: &mut Env<'p, '_>,
    tracks: &'p [project::Track],
    prefix: &str,
    params: Option<&BTreeMap<String, String>>,
) -> Vec<Track> {
    let project = env.project;
    let base = env.base;
    let output = &project.output;
    let one_frame = output.fps.frame_time(1).as_secs_f64();
    let mut resolved_tracks = Vec::new();
    for (t, track) in tracks.iter().enumerate() {
        let track_path = format!("{prefix}/tracks/{t}");
        if !env.quiet && (track.id.is_empty() || !env.track_ids.insert(track.id.as_str())) {
            env.issues.push(
                Issue::new(
                    "duplicate_id",
                    format!("{track_path}/id"),
                    format!("track id {:?} is empty or already used", track.id),
                )
                .hint("give every track a unique id, those of compositions included"),
            );
        }

        if !env.quiet {
            env.issues.extend(audio_issues(
                track.audio.chain(),
                &format!("{track_path}/audio"),
                &format!("track {}", track.id),
                output.sample_rate,
            ));
        }
        let track_start = env.issues.len();
        let mut clips: Vec<(usize, Clip)> = Vec::new();
        for (c, clip) in track.clips.iter().enumerate() {
            let path = format!("{track_path}/clips/{c}");
            let before = env.issues.len();

            if !env.quiet && (clip.id.is_empty() || !env.clip_ids.insert(clip.id.as_str())) {
                env.issues.push(
                    Issue::new(
                        "duplicate_id",
                        format!("{path}/id"),
                        format!("clip id {:?} is empty or already used", clip.id),
                    )
                    .hint("give every clip a unique id across all tracks and compositions"),
                );
            }
            for (name, value, min) in [
                ("start", clip.start, 0.0),
                ("in", clip.source_in, 0.0),
                ("duration", clip.duration, f64::MIN_POSITIVE),
            ] {
                if !value.is_finite() || value < min {
                    let bound = if min > 0.0 {
                        "greater than 0"
                    } else {
                        "0 or greater"
                    };
                    env.issues.push(Issue::new(
                        "invalid_time",
                        format!("{path}/{name}"),
                        format!("clip {}: {name} is {value}, must be {bound}", clip.id),
                    ));
                }
            }
            let mut animated = |name: &str,
                                problem: Option<&'static str>,
                                in_range: bool,
                                range: &str| {
                // `grade/hue` reads as `grade hue`.
                let label = name.replace('/', " ");
                if let Some(problem) = problem {
                    env.issues.push(
                        Issue::new("invalid_animation", format!("{path}/{name}"), format!("clip {}: {label} {problem}", clip.id))
                            .hint(r#"use a number, or keyframes like [{"t": 0, "v": 0}, {"t": 1, "v": 1}]"#),
                    );
                } else if !in_range {
                    env.issues.push(Issue::new(
                        "invalid_value",
                        format!("{path}/{name}"),
                        format!("clip {}: {label} must be {range}", clip.id),
                    ));
                }
            };
            let all = |values: Vec<f64>, ok: fn(f64) -> bool| {
                values
                    .into_iter()
                    .all(|value| value.is_finite() && ok(value))
            };
            animated(
                "opacity",
                clip.opacity.problem(),
                all(clip.opacity.values(), |v| (0.0..=1.0).contains(&v)),
                "between 0 and 1",
            );
            animated(
                "scale",
                clip.scale.problem(),
                all(clip.scale.values(), |v| v > 0.0),
                "greater than 0",
            );
            animated(
                "gain_db",
                clip.gain_db.problem(),
                all(clip.gain_db.values(), |_| true),
                "finite",
            );
            animated(
                "audio/pan",
                clip.audio.pan.problem(),
                all(clip.audio.pan.values(), |v| (-1.0..=1.0).contains(&v)),
                "between -1 (left) and 1 (right)",
            );
            animated(
                "rotation",
                clip.rotation.problem(),
                all(clip.rotation.values(), |_| true),
                "finite",
            );
            let position_ok = clip
                .position
                .values()
                .iter()
                .all(|value| value.components().iter().all(|v| v.is_finite()));
            animated("position", clip.position.problem(), position_ok, "finite");
            animated(
                "radius",
                clip.radius.problem(),
                all(clip.radius.values(), |v| (0.0..=4.0).contains(&v)),
                "between 0 and 4",
            );
            if let Some(text) = &clip.text {
                animated("text/color", text.color.problem(), true, "");
            }
            if let Some(shape) = &clip.shape {
                animated("shape/color", shape.color.problem(), true, "");
            }
            let looks = clip
                .grade
                .values()
                .map(|(name, value, _)| ("grade", name, value))
                .into_iter()
                .chain(
                    clip.effects
                        .values()
                        .map(|(name, value, _)| ("effects", name, value)),
                );
            for (group, name, value) in looks {
                let (low, high, range) = look_range(name);
                animated(
                    &format!("{group}/{name}"),
                    value.problem(),
                    value
                        .values()
                        .into_iter()
                        .all(|v| v.is_finite() && (low..=high).contains(&v)),
                    range,
                );
            }
            if let Some(lut) = &clip.grade.lut {
                animated(
                    "grade/lut/intensity",
                    lut.intensity.problem(),
                    all(lut.intensity.values(), |v| (0.0..=1.0).contains(&v)),
                    "between 0 and 1",
                );
            }
            for (name, value) in clip.chroma_key.iter().flat_map(ChromaKey::values) {
                animated(
                    &format!("chroma_key/{name}"),
                    value.problem(),
                    all(value.values(), |v| (0.0..=1.0).contains(&v)),
                    "between 0 and 1",
                );
            }
            let forward: fn(f64) -> bool = |v| (0.1..=10.0).contains(&v);
            let backward: fn(f64) -> bool = |v| (-10.0..=-0.1).contains(&v);
            let speed_ok = match clip.speed.fixed() {
                Some(speed) => speed == 0.0 || forward(speed) || backward(speed),
                None => all(clip.speed.values(), forward) || all(clip.speed.values(), backward),
            };
            if clip.speed.problem().is_some() {
                animated("speed", clip.speed.problem(), true, "");
            } else if !speed_ok {
                let values = clip.speed.values();
                let one_way = values.iter().all(|&v| forward(v) || backward(v));
                let (found, hint) = match clip.speed.fixed() {
                    Some(speed) => (
                        format!(
                            "speed is {speed}, must be 0 (a freeze frame), between 0.1 and 10, or between -10 and -0.1 (backwards)"
                        ),
                        "2 plays twice as fast, 0.5 at half speed, -1 backwards; use keyframes for a speed ramp",
                    ),
                    // Each key is fine on its own: the ramp changes direction.
                    None if one_way => (
                        "a speed ramp cannot change direction: its keyframes must all be between 0.1 and 10 or all between -10 and -0.1".to_string(),
                        "to rewind, follow the clip with one of the same asset at a negative speed whose stretch ends where this one stops: in + duration × |speed|",
                    ),
                    None => (
                        "every speed keyframe must be between 0.1 and 10, or every one between -10 and -0.1".to_string(),
                        "to end a ramp on a still picture, follow the clip with one at speed 0",
                    ),
                };
                env.issues.push(
                    Issue::new(
                        "invalid_value",
                        format!("{path}/speed"),
                        format!("clip {}: {found}", clip.id),
                    )
                    .hint(hint),
                );
            } else if clip.speed.overshoots() {
                // Past its keys a ramp could leave 0.1 to 10, stop or turn round.
                env.issues.push(
                    Issue::new(
                        "invalid_value",
                        format!("{path}/speed"),
                        format!(
                            "clip {}: a speed ramp's eases must stay between its keyframes, and back, elastic, a spring with bounce and a cubic bezier with y1 or y2 outside 0 to 1 overshoot them",
                            clip.id
                        ),
                    )
                    .hint(r#"use a curve that does not overshoot, such as in_out_cubic, out_expo, out_bounce, {"kind": "spring", "bounce": 0} or a bezier with y1 and y2 between 0 and 1"#),
                );
            }
            if let Some(key) = &clip.chroma_key {
                // Gray has no chroma to tell the screen from anything else by.
                let [r, g, b] = key.color.0.map(|c| c as f64 / 255.0);
                let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let (cb, cr) = ((b - y) / 1.8556, (r - y) / 1.5748);
                if cb.hypot(cr) < 0.02 {
                    env.issues.push(
                        Issue::new(
                            "invalid_value",
                            format!("{path}/chroma_key/color"),
                            format!(
                                "clip {}: chroma key color {} is gray, so it cannot be told apart by its color",
                                clip.id,
                                String::from(key.color)
                            ),
                        )
                        .hint("use the color of the screen: #00b140 for green, #0047bb for blue"),
                    );
                }
            }
            let lut = clip.grade.lut.as_ref().and_then(|lut| {
                let at = format!("{path}/grade/lut/path");
                if lut.path.trim().is_empty() {
                    env.issues.push(
                        Issue::new("lut_unreadable", at, format!("clip {}: grade lut path is empty", clip.id))
                            .hint("set path to a .cube file, relative to the project file"),
                    );
                    return None;
                }
                let file = base.join(&lut.path);
                let read = env.luts.entry(file.clone()).or_insert_with(|| {
                    match std::fs::read(&file) {
                        Err(error) => Err(("lut_unreadable", format!("cannot read {}: {error}", lut.path))),
                        Ok(bytes) => Cube::parse(&bytes)
                            .map(Arc::new)
                            .map_err(|error| ("invalid_lut", format!("{} is not a usable .cube LUT: {error}", lut.path))),
                    }
                });
                match read {
                    Ok(cube) => Some(cube.clone()),
                    Err((code, message)) => {
                        let hint = match *code {
                            "lut_unreadable" => "paths are relative to the project file",
                            _ => "use a .cube file with LUT_3D_SIZE (2 to 256) or LUT_1D_SIZE and one line of three numbers per entry",
                        };
                        env.issues.push(
                            Issue::new(code, at, format!("clip {}: {message}", clip.id)).hint(hint),
                        );
                        None
                    }
                }
            });
            for (name, points) in clip.grade.curves.all() {
                let problem = if points.len() == 1 {
                    Some("needs at least two points, or none".to_string())
                } else if points
                    .iter()
                    .flatten()
                    .any(|v| !(v.is_finite() && (0.0..=1.0).contains(v)))
                {
                    Some("points must be between 0 and 1".to_string())
                } else if points.windows(2).any(|pair| pair[1][0] <= pair[0][0]) {
                    Some(
                        "points must be in order of rising input, no two at the same input"
                            .to_string(),
                    )
                } else {
                    None
                };
                if let Some(problem) = problem {
                    env.issues.push(
                        Issue::new(
                            "invalid_value",
                            format!("{path}/grade/curves/{name}"),
                            format!("clip {}: grade curve {name}: {problem}", clip.id),
                        )
                        .hint("a curve is a list of [input, output] points from 0 to 1, like [[0, 0], [0.5, 0.6], [1, 1]]"),
                    );
                }
            }
            env.issues.extend(audio_issues(
                clip.audio.chain(),
                &format!("{path}/audio"),
                &format!("clip {}", clip.id),
                output.sample_rate,
            ));
            for (name, value) in [("fade_in", clip.fade_in), ("fade_out", clip.fade_out)] {
                if !value.is_finite() || value < 0.0 {
                    env.issues.push(Issue::new(
                        "invalid_time",
                        format!("{path}/{name}"),
                        format!("clip {}: {name} is {value}, must be 0 or greater", clip.id),
                    ));
                }
            }
            if clip.duration > 0.0 && clip.fade_in + clip.fade_out > clip.duration + 1e-9 {
                env.issues.push(
                    Issue::new(
                        "invalid_time",
                        format!("{path}/fade_out"),
                        format!("clip {}: fades add up to more than its duration", clip.id),
                    )
                    .hint(format!(
                        "keep fade_in + fade_out at or below {:.3}",
                        clip.duration
                    )),
                );
            }

            let start_frame = Time::from_secs_f64(clip.start).round_to_frame(output.fps);
            let end_frame =
                Time::from_secs_f64(clip.start + clip.duration).round_to_frame(output.fps);
            let frames_of = |seconds: f64| Time::from_secs_f64(seconds).round_to_frame(output.fps);
            let resolved = |source: Source| Clip {
                id: clip.id.clone(),
                start_frame,
                end_frame,
                source,
                crop: clip.crop.clone(),
                fit: clip.fit,
                radius: clip.radius.clone(),
                scale: clip.scale.clone(),
                position: clip.position.clone(),
                opacity: clip.opacity.clone(),
                rotation: clip.rotation.clone(),
                mask: clip.mask.clone(),
                shadow: clip.shadow.clone(),
                grade: clip.grade.clone(),
                lut: lut.clone(),
                effects: clip.effects.clone(),
                chroma_key: clip.chroma_key.clone(),
                blend: clip.blend,
                fade_in: frames_of(clip.fade_in),
                fade_out: frames_of(clip.fade_out),
                gain_db: clip.gain_db.clone(),
                audio: clip.audio.clone(),
                speed: clip.speed.clone(),
                pitch: clip.pitch,
                frames: clip.frames,
                transition: clip.transition.as_ref().map(|style| {
                    let frames = frames_of(style.duration());
                    Entering {
                        style: style.clone(),
                        before: frames / 2,
                        after: frames - frames / 2,
                    }
                }),
                lead_in: 0,
                lead_out: 0,
                note: clip.note.clone(),
            };
            let too_short = |found: &mut Vec<Issue>| {
                found.push(
                    Issue::new(
                        "too_short",
                        format!("{path}/duration"),
                        format!("clip {} is shorter than one output frame", clip.id),
                    )
                    .hint(format!("use a duration of at least {one_frame:.3}")),
                );
            };

            if let Some(crop) = &clip.crop {
                let outside = crop.values().into_iter().find(|crop| {
                    let [x, y, w, h] = *crop;
                    let inside = crop.iter().all(|v| v.is_finite())
                        && x >= 0.0
                        && y >= 0.0
                        && w > 0.0
                        && h > 0.0
                        && x + w <= 1.0 + 1e-9
                        && y + h <= 1.0 + 1e-9;
                    !inside
                });
                if let Some(problem) = crop.problem() {
                    env.issues.push(
                        Issue::new("invalid_animation", format!("{path}/crop"), format!("clip {}: crop {problem}", clip.id))
                            .hint(r#"use [x, y, width, height], or keyframes like [{"t": 0, "v": [0, 0, 1, 1]}, {"t": 1, "v": [0.25, 0.25, 0.5, 0.5]}]"#),
                    );
                } else if let Some(crop) = outside {
                    env.issues.push(
                        Issue::new(
                            "invalid_value",
                            format!("{path}/crop"),
                            format!("clip {}: crop {crop:?} is not inside the picture", clip.id),
                        )
                        .hint("[x, y, width, height] as fractions from 0 to 1, with x + width and y + height at most 1"),
                    );
                }
            }
            if let Some(shadow) = &clip.shadow {
                let offset_ok = shadow
                    .offset
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1.0);
                for (name, ok, range) in [
                    (
                        "opacity",
                        (0.0..=1.0).contains(&shadow.opacity),
                        "between 0 and 1",
                    ),
                    ("offset", offset_ok, "two numbers between -1 and 1"),
                    (
                        "blur",
                        (0.0..=0.5).contains(&shadow.blur),
                        "between 0 and 0.5",
                    ),
                ] {
                    if !ok {
                        env.issues.push(
                            Issue::new(
                                "invalid_value",
                                format!("{path}/shadow/{name}"),
                                format!("clip {}: shadow {name} must be {range}", clip.id),
                            )
                            .hint(r##"for example {"color": "#000000", "opacity": 0.5, "offset": [0, 0.01], "blur": 0.01}"##),
                        );
                    }
                }
            }
            if let Some(mask) = &clip.mask {
                let pairs = |values: Vec<[f64; 2]>, ok: fn(f64) -> bool| {
                    values.iter().flatten().all(|v| v.is_finite() && ok(*v))
                };
                let numbers = |values: Vec<f64>, ok: fn(f64) -> bool| {
                    values.into_iter().all(|v| v.is_finite() && ok(v))
                };
                for (field, problem, in_range, range) in [
                    (
                        "size",
                        mask.size.problem(),
                        pairs(mask.size.values(), |v| v > 0.0 && v <= 4.0),
                        "above 0 and at most 4 on each side",
                    ),
                    (
                        "position",
                        mask.position.problem(),
                        pairs(mask.position.values(), |v| v.abs() <= 4.0),
                        "between -4 and 4",
                    ),
                    (
                        "radius",
                        mask.radius.problem(),
                        numbers(mask.radius.values(), |v| (0.0..=4.0).contains(&v)),
                        "between 0 and 4",
                    ),
                    (
                        "feather",
                        mask.feather.problem(),
                        numbers(mask.feather.values(), |v| (0.0..=1.0).contains(&v)),
                        "between 0 and 1",
                    ),
                ] {
                    if let Some(problem) = problem {
                        env.issues.push(
                            Issue::new(
                                "invalid_animation",
                                format!("{path}/mask/{field}"),
                                format!("clip {}: mask {field} {problem}", clip.id),
                            )
                            .hint(r#"use a value, or keyframes like [{"t": 0, "v": 0}, {"t": 1, "v": 1}]"#),
                        );
                    } else if !in_range {
                        env.issues.push(Issue::new(
                            "invalid_value",
                            format!("{path}/mask/{field}"),
                            format!("clip {}: mask {field} must be {range}", clip.id),
                        ));
                    }
                }
                let mut wrong = |field: &str, message: String, hint: &str| {
                    let issue = Issue::new(
                        "invalid_value",
                        format!("{path}/mask/{field}"),
                        format!("clip {}: {message}", clip.id),
                    );
                    env.issues.push(match hint {
                        "" => issue,
                        hint => issue.hint(hint),
                    });
                };
                match (&mask.path, mask.kind == MaskKind::Path) {
                    (Some(data), true) => {
                        if let Some(problem) = crate::path::problem(data, mask.view) {
                            wrong("path", format!("the mask's path {problem}"), "");
                        }
                    }
                    (None, true) => wrong(
                        "path",
                        "a path mask needs a path".into(),
                        r#"SVG path data: "path": "M 0 0 L 10 0 L 5 8 Z""#,
                    ),
                    (Some(_), false) => wrong(
                        "path",
                        "a path applies only to a path mask".into(),
                        r#"set "kind": "path""#,
                    ),
                    (None, false) => {}
                }
            }

            let adjusting = clip.adjustment.is_some();
            if clip.asset.is_none() && !adjusting {
                // A composition is a picture too, with a pace of its own.
                let drawn = clip.composition.is_none();
                for (name, set) in [
                    ("crop", drawn && clip.crop.is_some()),
                    ("radius", drawn && clip.radius != Animated::Fixed(0.0)),
                    ("speed", clip.speed != Animated::Fixed(1.0)),
                    ("frames", clip.frames != Frames::Nearest),
                ] {
                    if set {
                        env.issues.push(
                            Issue::new(
                                "invalid_value",
                                format!("{path}/{name}"),
                                format!(
                                    "clip {}: {name} applies only to clips that play an asset",
                                    clip.id
                                ),
                            )
                            .hint(match name {
                                "speed" if !drawn => {
                                    "a composition plays at its own pace; change the speed of the clips inside it"
                                }
                                "speed" => {
                                    "text and shapes have no source to play faster or slower"
                                }
                                "frames" if !drawn => {
                                    "a composition plays at its own pace; set frames on the clips inside it"
                                }
                                "frames" => "text and shapes have no source frames to blend",
                                _ => "a shape has its own shape.radius",
                            }),
                        );
                    }
                }
            }

            if clip.composition.is_none() && !clip.params.is_empty() {
                env.issues.push(
                    Issue::new(
                        "invalid_value",
                        format!("{path}/params"),
                        format!(
                            "clip {}: params applies only to clips that play a composition",
                            clip.id
                        ),
                    )
                    .hint("remove params, or set composition to the id of a composition"),
                );
            }
            if adjusting {
                // It changes the canvas where it is: there is no picture
                // of its own to place, turn or key.
                for (name, set) in [
                    ("crop", clip.crop.is_some()),
                    ("radius", clip.radius != Animated::Fixed(0.0)),
                    ("speed", clip.speed != Animated::Fixed(1.0)),
                    ("frames", clip.frames != Frames::Nearest),
                    ("scale", clip.scale != Animated::Fixed(1.0)),
                    ("position", clip.position != Animated::Fixed([0.0, 0.0])),
                    ("rotation", clip.rotation != Animated::Fixed(0.0)),
                    ("shadow", clip.shadow.is_some()),
                    ("chroma_key", clip.chroma_key.is_some()),
                    ("blend", clip.blend != BlendMode::Normal),
                ] {
                    if set {
                        env.issues.push(
                            Issue::new(
                                "invalid_value",
                                format!("{path}/{name}"),
                                format!(
                                    "clip {}: {name} does not apply to an adjustment clip",
                                    clip.id
                                ),
                            )
                            .hint("an adjustment clip changes the whole canvas in place: limit it with mask, mix it with opacity"),
                        );
                    }
                }
            } else if clip.chroma_key.is_some() && (clip.text.is_some() || clip.shape.is_some()) {
                env.issues.push(
                    Issue::new(
                        "invalid_value",
                        format!("{path}/chroma_key"),
                        format!(
                            "clip {}: chroma_key applies only to clips that play an asset or a composition",
                            clip.id
                        ),
                    )
                    .hint("text and shapes have no screen to key out; use mask to cut them"),
                );
            }
            let invalid_clip = || {
                Issue::new(
                    "invalid_clip",
                    path.clone(),
                    format!(
                        "clip {} needs exactly one of asset, text, shape, composition or adjustment",
                        clip.id
                    ),
                )
                .hint(r#"media: "asset": "<asset id>"; text: "text": {"content": "..."}; shape: "shape": {"size": [1, 0.2]}; composition: "composition": "<composition id>"; adjustment: "adjustment": {}"#)
            };
            if let Some(id) = &clip.composition {
                if clip.asset.is_some() || clip.text.is_some() || clip.shape.is_some() || adjusting
                {
                    env.issues.push(invalid_clip());
                    continue;
                }
                let Some(composition) = project.compositions.get(id) else {
                    let known: Vec<&str> =
                        project.compositions.keys().map(String::as_str).collect();
                    env.issues.push(
                        Issue::new(
                            "unknown_composition",
                            format!("{path}/composition"),
                            format!("clip {}: no composition named {id:?}", clip.id),
                        )
                        .hint(format!("known compositions: {}", listed(&known))),
                    );
                    continue;
                };
                // The composition's own values, then the clip's over them.
                let mut values = composition.params.clone();
                for (name, value) in &clip.params {
                    let at = format!("{path}/params/{}", pointer(name));
                    if !composition.params.contains_key(name) {
                        let known: Vec<&str> =
                            composition.params.keys().map(String::as_str).collect();
                        env.issues.push(
                            Issue::new(
                                "unknown_param",
                                at,
                                format!(
                                    "clip {}: composition {id} has no param named {name:?}",
                                    clip.id
                                ),
                            )
                            .hint(format!("its params: {}", listed(&known))),
                        );
                        continue;
                    }
                    // Inside a composition, a value can pass one of its
                    // own params on.
                    match filled(value, params) {
                        Ok(value) => {
                            values.insert(name.clone(), value);
                        }
                        Err(unknown) => env
                            .issues
                            .push(unknown_param(&at, &clip.id, &unknown, params)),
                    }
                }
                // A composition with problems of its own has reported them.
                if env.issues.len() > before || env.broken.contains(id.as_str()) {
                    continue;
                }
                let outside = std::mem::take(&mut env.issues);
                let quiet = std::mem::replace(&mut env.quiet, true);
                let inside = resolve_tracks(env, &composition.tracks, "", Some(&values));
                env.quiet = quiet;
                let found = std::mem::replace(&mut env.issues, outside);
                if let Some(first) = found.first() {
                    env.issues.push(
                        Issue::new(
                            "invalid_value",
                            format!("{path}/params"),
                            format!(
                                "clip {}: composition {id} does not work with these params: {}",
                                clip.id, first.message
                            ),
                        )
                        .hint("the composition is valid with its own params, so one of these values breaks it"),
                    );
                    continue;
                }
                let nested = nested_timeline(output, inside);
                let all = nested.all_clips();
                let has_picture = all.iter().any(|(_, clip)| clip.shows_picture());
                let has_sound = all.iter().any(|(_, clip)| clip.plays_audio());
                let (kind, wanted, present) = match track.kind {
                    TrackKind::Video => ("a video", "shows no picture", has_picture),
                    TrackKind::Audio => ("an audio", "has no sound", has_sound),
                };
                if !present {
                    env.issues.push(
                        Issue::new(
                            "missing_stream",
                            format!("{path}/composition"),
                            format!(
                                "clip {} is on {kind} track but composition {id} {wanted}",
                                clip.id
                            ),
                        )
                        .hint("move the clip to another kind of track"),
                    );
                    continue;
                }
                let first = frames_of(clip.source_in);
                let seconds = |frames: i64| output.fps.frame_time(frames).as_secs_f64();
                if first + (end_frame - start_frame) > nested.frames {
                    let fix = match nested.frames - first {
                        left if left <= 0 => format!("set in below {:.3}", seconds(nested.frames)),
                        left => format!("set duration to at most {:.3}", seconds(left)),
                    };
                    env.issues.push(
                        Issue::new(
                            "source_overrun",
                            format!("{path}/duration"),
                            format!(
                                "clip {} plays composition {id} up to {:.3}s but it lasts {:.3}s",
                                clip.id,
                                clip.source_in + clip.duration,
                                seconds(nested.frames)
                            ),
                        )
                        .hint(fix),
                    );
                    continue;
                }
                if end_frame <= start_frame {
                    too_short(&mut env.issues);
                    continue;
                }
                clips.push((
                    c,
                    resolved(Source::Composition(Nested {
                        id: id.clone(),
                        first,
                        picture: has_picture && track.kind == TrackKind::Video,
                        audio: has_sound && !clip.mute,
                        timeline: Box::new(nested),
                    })),
                ));
                continue;
            }
            if adjusting {
                if clip.asset.is_some() || clip.text.is_some() || clip.shape.is_some() {
                    env.issues.push(invalid_clip());
                    continue;
                }
                if track.kind != TrackKind::Video {
                    env.issues.push(
                        Issue::new(
                            "missing_stream",
                            format!("{path}/adjustment"),
                            format!("clip {} is an adjustment clip on an audio track", clip.id),
                        )
                        .hint("move it to a video track, above the clips it should change"),
                    );
                }
                if env.issues.len() == before {
                    if end_frame <= start_frame {
                        too_short(&mut env.issues);
                    } else {
                        clips.push((c, resolved(Source::Adjustment)));
                    }
                }
                continue;
            }
            // Text inside a composition shows the params of whoever plays it.
            let text = clip.text.clone().map(|mut text| {
                for (name, words) in [
                    ("content", Some(&mut text.content)),
                    ("highlight", text.highlight.as_mut()),
                ] {
                    let Some(words) = words else { continue };
                    match filled(words, params) {
                        Ok(with) => *words = with,
                        Err(unknown) => env.issues.push(unknown_param(
                            &format!("{path}/text/{name}"),
                            &clip.id,
                            &unknown,
                            params,
                        )),
                    }
                }
                for (index, word) in text.words.iter_mut().enumerate() {
                    match filled(&word.text, params) {
                        Ok(with) => word.text = with,
                        Err(unknown) => env.issues.push(unknown_param(
                            &format!("{path}/text/words/{index}/text"),
                            &clip.id,
                            &unknown,
                            params,
                        )),
                    }
                }
                text
            });
            let asset_id = match (&clip.asset, &text, &clip.shape) {
                (Some(asset), None, None) => asset,
                (None, None, Some(shape)) => {
                    if track.kind != TrackKind::Video {
                        env.issues.push(
                            Issue::new(
                                "missing_stream",
                                format!("{path}/shape"),
                                format!("clip {} is a shape on an audio track", clip.id),
                            )
                            .hint("move it to a video track"),
                        );
                    }
                    let mut wrong = |field: &str, message: String, hint: &str| {
                        let issue = Issue::new(
                            "invalid_value",
                            format!("{path}/shape/{field}"),
                            format!("clip {}: {message}", clip.id),
                        );
                        env.issues.push(match hint {
                            "" => issue,
                            hint => issue.hint(hint),
                        });
                    };
                    let stroked = matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow);
                    if stroked {
                        let inside = |point: &[f64; 2]| {
                            point.iter().all(|v| v.is_finite() && v.abs() <= 2.0)
                        };
                        if !(2..=1000).contains(&shape.points.len())
                            || !shape.points.iter().all(inside)
                        {
                            wrong(
                                "points",
                                "a line or an arrow needs 2 to 1000 points, each coordinate between -2 and 2".into(),
                                r#""points": [[-0.5, 0], [0.5, 0]] crosses the middle half of the canvas"#,
                            );
                        }
                        if !(shape.width > 0.0 && shape.width <= 1.0) {
                            wrong(
                                "width",
                                "shape width must be above 0 and at most 1".into(),
                                "",
                            );
                        }
                        if shape.size != [0.0, 0.0] {
                            wrong(
                                "size",
                                "a line or an arrow has no size".into(),
                                "it goes through its points, and shape.width sets its thickness",
                            );
                        }
                    } else {
                        if !shape.size.iter().all(|side| *side > 0.0 && *side <= 4.0) {
                            wrong(
                                "size",
                                format!(
                                    "shape size is {:?}, each side must be above 0 and at most 4",
                                    shape.size
                                ),
                                "",
                            );
                        }
                        if !shape.points.is_empty() {
                            wrong(
                                "points",
                                "points apply only to a line or an arrow".into(),
                                r#"set "kind": "line" or "arrow""#,
                            );
                        }
                    }
                    match (&shape.path, shape.kind == ShapeKind::Path) {
                        (Some(data), true) => {
                            if let Some(problem) = crate::path::problem(data, shape.view) {
                                wrong("path", format!("the path {problem}"), "");
                            }
                        }
                        (None, true) => wrong(
                            "path",
                            "a path shape needs a path".into(),
                            r#"SVG path data: "path": "M 0 0 L 10 0 L 5 8 Z""#,
                        ),
                        (Some(_), false) => wrong(
                            "path",
                            "a path applies only to a path shape".into(),
                            r#"set "kind": "path""#,
                        ),
                        (None, false) => {}
                    }
                    if !(0.0..=4.0).contains(&shape.radius) {
                        wrong("radius", "shape radius must be between 0 and 4".into(), "");
                    }
                    if !(0.0..=1.0).contains(&shape.outline) {
                        wrong(
                            "outline",
                            "shape outline must be between 0 and 1".into(),
                            "",
                        );
                    }
                    let pointed = matches!(shape.kind, ShapeKind::Polygon | ShapeKind::Star);
                    match shape.sides {
                        Some(sides) if pointed && !(3..=100).contains(&sides) => wrong(
                            "sides",
                            format!("shape sides is {sides}, must be between 3 and 100"),
                            "",
                        ),
                        Some(_) if !pointed => wrong(
                            "sides",
                            "sides apply only to a polygon or a star".into(),
                            r#"set "kind": "polygon" or "star""#,
                        ),
                        _ => {}
                    }
                    match shape.inner {
                        Some(inner)
                            if shape.kind == ShapeKind::Star && !(inner > 0.0 && inner < 1.0) =>
                        {
                            wrong(
                                "inner",
                                format!("shape inner is {inner}, must be above 0 and below 1"),
                                "0.4 is a classic star; smaller is spikier",
                            )
                        }
                        Some(_) if shape.kind != ShapeKind::Star => wrong(
                            "inner",
                            "inner applies only to a star".into(),
                            r#"set "kind": "star""#,
                        ),
                        _ => {}
                    }
                    if let Some(gradient) = &shape.gradient {
                        if shape.has_color() {
                            env.issues.push(
                                Issue::new(
                                    "color_and_gradient",
                                    format!("{path}/shape/gradient"),
                                    format!(
                                        "clip {}: a shape has a color or a gradient, not both",
                                        clip.id
                                    ),
                                )
                                .hint(
                                    "remove shape.color, or put the color in the gradient's stops",
                                ),
                            );
                        }
                        env.issues.extend(gradient_issues(
                            gradient,
                            &format!("{path}/shape/gradient"),
                            &format!("clip {}", clip.id),
                            false,
                        ));
                    }
                    if env.issues.len() == before {
                        if end_frame <= start_frame {
                            too_short(&mut env.issues);
                        } else {
                            clips.push((c, resolved(Source::Shape(shape.clone()))));
                        }
                    }
                    continue;
                }
                (None, Some(text), None) => {
                    if track.kind != TrackKind::Video {
                        env.issues.push(
                            Issue::new(
                                "missing_stream",
                                format!("{path}/text"),
                                format!("clip {} is text on an audio track", clip.id),
                            )
                            .hint("move it to a video track"),
                        );
                    }
                    if text.shown().trim().is_empty() {
                        env.issues.push(Issue::new(
                            "invalid_value",
                            format!("{path}/text/content"),
                            format!("clip {}: text is empty", clip.id),
                        ));
                    }
                    words_issues(text, clip, &path, &mut env.issues);
                    for (name, value, limit) in
                        [("size", text.size, 1.0), ("max_width", text.max_width, 4.0)]
                    {
                        if !(value > 0.0 && value <= limit) {
                            env.issues.push(Issue::new(
                                "invalid_value",
                                format!("{path}/text/{name}"),
                                format!("clip {}: text {name} is {value}, must be above 0 and at most {limit}", clip.id),
                            ));
                        }
                    }
                    if let Some(part) = text
                        .highlight
                        .as_ref()
                        .filter(|part| !text.content.contains(part.as_str()))
                    {
                        env.issues.push(
                            Issue::new(
                                "invalid_value",
                                format!("{path}/text/highlight"),
                                format!(
                                    "clip {}: highlight {part:?} is not part of the text",
                                    clip.id
                                ),
                            )
                            .hint("it must match the content exactly, including case and accents"),
                        );
                    }
                    if let Some(height) = text.line_height.filter(|h| !(*h > 0.0 && *h <= 4.0)) {
                        env.issues.push(Issue::new(
                            "invalid_value",
                            format!("{path}/text/line_height"),
                            format!(
                                "clip {}: line_height is {height}, must be above 0 and at most 4",
                                clip.id
                            ),
                        ));
                    }
                    if !(0.0..=0.5).contains(&text.outline) {
                        env.issues.push(Issue::new(
                            "invalid_value",
                            format!("{path}/text/outline"),
                            format!("clip {}: text outline must be between 0 and 0.5", clip.id),
                        ));
                    }
                    if !(0.0..=1.0).contains(&text.background_opacity) {
                        env.issues.push(Issue::new(
                            "invalid_value",
                            format!("{path}/text/background_opacity"),
                            format!(
                                "clip {}: background_opacity must be between 0 and 1",
                                clip.id
                            ),
                        ));
                    }
                    let font = text.font.as_ref().map(|font| base.join(font));
                    if let Some(missing) = font.as_ref().filter(|font| !font.is_file()) {
                        env.issues.push(
                            Issue::new("font_unreadable", format!("{path}/text/font"), format!("clip {}: no font file at {}", clip.id, missing.display()))
                                .hint("paths are relative to the project file; omit font to use a system font"),
                        );
                    }
                    if env.issues.len() == before {
                        if end_frame <= start_frame {
                            too_short(&mut env.issues);
                        } else {
                            // Everything after this reads the words as `content`.
                            let mut text = text.clone();
                            if text.content.is_empty() {
                                text.content = text.shown().into_owned();
                            }
                            clips.push((c, resolved(Source::Text { text, font })));
                        }
                    }
                    continue;
                }
                _ => {
                    env.issues.push(invalid_clip());
                    continue;
                }
            };

            let Some(asset) = project.assets.get(asset_id) else {
                let known: Vec<&str> = project.assets.keys().map(String::as_str).collect();
                env.issues.push(
                    Issue::new(
                        "unknown_asset",
                        format!("{path}/asset"),
                        format!("clip {}: no asset named {asset_id:?}", clip.id),
                    )
                    .hint(format!(
                        "known assets: {}",
                        if known.is_empty() {
                            "none".into()
                        } else {
                            known.join(", ")
                        }
                    )),
                );
                continue;
            };
            let asset_path = base.join(&asset.path);
            let info = env.media.entry(asset_id.as_str()).or_insert_with(|| {
                match (env.probe)(&asset_path) {
                    Ok(info) => Some(info),
                    Err(error) => {
                        env.issues.push(
                            Issue::new(
                                "asset_unreadable",
                                format!("/assets/{asset_id}/path"),
                                format!("cannot read {}: {error}", asset.path),
                            )
                            .hint("paths are relative to the project file"),
                        );
                        None
                    }
                }
            });
            let Some(info) = info else { continue };

            let (wanted, present) = match track.kind {
                TrackKind::Video => ("video", info.video.is_some()),
                TrackKind::Audio => ("audio", info.audio.is_some()),
            };
            if !present {
                env.issues.push(
                    Issue::new(
                        "missing_stream",
                        format!("{path}/asset"),
                        format!(
                            "clip {} is on a {wanted} track but asset {asset_id} has no {wanted}",
                            clip.id
                        ),
                    )
                    .hint(format!(
                        "move the clip to another kind of track or use an asset with {wanted}"
                    )),
                );
            }
            if env.issues.len() > before {
                continue;
            }

            // A still image lasts as long as the clip wants it to.
            let available = info.duration.as_secs_f64();
            let reads_to = clip.source_in + clip.source_seconds(clip.duration);
            let slack =
                clip.source_seconds(clip.duration + one_frame) - clip.source_seconds(clip.duration);
            if !info.still && reads_to > available + slack {
                let left = available - clip.source_in;
                let fix = match clip.speed.fixed() {
                    _ if left <= 0.0 => format!("set in below {available:.3}"),
                    Some(1.0) => format!("set duration to at most {left:.3}"),
                    Some(speed) if speed < 0.0 => format!(
                        "set duration to at most {:.3}, or speed to at least {:.3}",
                        left / -speed,
                        -left / clip.duration
                    ),
                    Some(speed) => format!(
                        "set duration to at most {:.3}, or speed to at most {:.3}",
                        left / speed,
                        left / clip.duration
                    ),
                    None => format!(
                        "set duration to at most {:.3}, or {} the speeds",
                        clip.speed.magnitude().seconds_for(left),
                        match clip.reversed() {
                            true => "slow",
                            false => "lower",
                        }
                    ),
                };
                let pace = match clip.speed.fixed() {
                    Some(1.0) => String::new(),
                    Some(speed) => format!(" at speed {speed}"),
                    None => " along its speed ramp".to_string(),
                };
                // Backwards, the clip starts from the far end of what it reads.
                let reads = match clip.reversed() {
                    true => format!("plays asset {asset_id} backwards from {reads_to:.3}s"),
                    false => format!("reads asset {asset_id} up to {reads_to:.3}s"),
                };
                env.issues.push(
                    Issue::new(
                        "source_overrun",
                        format!("{path}/duration"),
                        format!(
                            "clip {} {reads}{pace} but it lasts {available:.3}s",
                            clip.id,
                        ),
                    )
                    .hint(fix),
                );
                continue;
            }
            if end_frame <= start_frame {
                too_short(&mut env.issues);
                continue;
            }
            clips.push((
                c,
                resolved(Source::Media(Media {
                    asset: asset_id.clone(),
                    path: asset_path,
                    source_in: Time::from_secs_f64(clip.source_in),
                    source_duration: info.duration,
                    picture: info
                        .video
                        .as_ref()
                        .filter(|_| track.kind == TrackKind::Video)
                        .map(|v| (v.width, v.height)),
                    still: info.still,
                    // A freeze frame is silent.
                    audio: info.audio.is_some() && !clip.mute && clip.speed != Animated::Fixed(0.0),
                    has_sound: info.audio.is_some(),
                    transcript: env.transcripts.get(asset_id.as_str()).cloned(),
                })),
            ));
        }

        clips.sort_by_key(|(_, clip)| clip.start_frame);
        for pair in clips.windows(2) {
            let ((_, earlier), (c, later)) = (&pair[0], &pair[1]);
            if later.start_frame < earlier.end_frame {
                let free_at = output.fps.frame_time(earlier.end_frame).as_secs_f64();
                env.issues.push(
                    Issue::new(
                        "overlap",
                        format!("{track_path}/clips/{c}/start"),
                        format!(
                            "clip {} starts before clip {} ends on track {}",
                            later.id, earlier.id, track.id
                        ),
                    )
                    .hint(format!(
                        "start it at {free_at:.3} or later, or move it to another track"
                    )),
                );
            }
        }
        // Only once every clip of the track resolved and none overlap.
        if env.issues.len() == track_start {
            env.issues
                .extend(transition_issues(&track_path, &mut clips, output.fps));
        }
        resolved_tracks.push(Track {
            id: track.id.clone(),
            kind: track.kind,
            clips: clips.into_iter().map(|(_, clip)| clip).collect(),
            duck: None,
            audio: track.audio.clone(),
            note: track.note.clone(),
        });
    }
    resolved_tracks
}

/// Reads the transcript every asset names, used or not, reporting those
/// that cannot be read or are not transcripts.
fn read_transcripts<'p>(
    project: &'p Project,
    base: &Path,
    issues: &mut Vec<Issue>,
) -> BTreeMap<&'p str, Arc<Transcript>> {
    let mut read: BTreeMap<PathBuf, Result<Arc<Transcript>, (&'static str, String)>> =
        BTreeMap::new();
    let mut transcripts = BTreeMap::new();
    for (id, asset) in &project.assets {
        let Some(name) = &asset.transcript else {
            continue;
        };
        let at = format!("/assets/{}/transcript", pointer(id));
        if name.trim().is_empty() {
            issues.push(
                Issue::new("transcript_unreadable", at, format!("asset {id}: transcript path is empty"))
                    .hint("set it to a file `dukcut transcribe` wrote, relative to the project file, or remove it"),
            );
            continue;
        }
        let file = base.join(name);
        let result =
            read.entry(file.clone())
                .or_insert_with(|| match std::fs::read_to_string(&file) {
                    Err(error) => Err((
                        "transcript_unreadable",
                        format!("cannot read {name}: {error}"),
                    )),
                    Ok(text) => Transcript::parse(&text)
                        .map(Arc::new)
                        .map_err(|error| ("invalid_transcript", format!("{name}: {error}"))),
                });
        match result {
            Ok(transcript) => {
                transcripts.insert(id.as_str(), transcript.clone());
            }
            Err((code, message)) => {
                let hint = match *code {
                    "transcript_unreadable" => {
                        "paths are relative to the project file; make one with `dukcut transcribe <media>`"
                    }
                    _ => {
                        "convert it with `dukcut transcribe <media> --import <file>`, which reads whisper.cpp and OpenAI Whisper JSON, .srt and .vtt"
                    }
                };
                issues.push(Issue::new(code, at, format!("asset {id}: {message}")).hint(hint));
            }
        }
    }
    transcripts
}

/// The timeline of a composition: the output's format around its tracks.
fn nested_timeline(output: &project::Output, tracks: Vec<Track>) -> Timeline {
    Timeline {
        width: output.width,
        height: output.height,
        fps: output.fps,
        sample_rate: output.sample_rate,
        background: [0; 3],
        background_gradient: None,
        frames: tracks
            .iter()
            .filter_map(|track| track.clips.last())
            .map(|clip| clip.end_frame)
            .max()
            .unwrap_or(0),
        tracks,
        limiter: None,
        loudness: None,
        compositions: BTreeMap::new(),
        markers: Vec::new(),
        note: None,
        check_ignore: Vec::new(),
        unused_assets: Vec::new(),
    }
}

/// What is wrong with the `words` and `karaoke` of a text clip.
fn words_issues(text: &Text, clip: &project::Clip, path: &str, issues: &mut Vec<Issue>) {
    let id = &clip.id;
    let at = |index: usize, field: &str| match field {
        "" => format!("{path}/text/words/{index}"),
        field => format!("{path}/text/words/{index}/{field}"),
    };
    if text.highlight.is_some() && !text.words.is_empty() {
        issues.push(
            Issue::new(
                "highlight_with_words",
                format!("{path}/text/highlight"),
                format!("clip {id}: highlight and words cannot be used together"),
            )
            .hint(r##"give that word its own color in words instead: {"text": "...", "color": "#ffd400"}"##),
        );
    }
    for (index, word) in text.words.iter().enumerate() {
        if word.text.trim().is_empty() {
            issues.push(Issue::new(
                "invalid_value",
                at(index, "text"),
                format!("clip {id}: word {index} has no text"),
            ));
        }
        if !(0.25..=4.0).contains(&word.size) {
            issues.push(Issue::new(
                "invalid_value",
                at(index, "size"),
                format!(
                    "clip {id}: word {index} size is {}, must be from 0.25 to 4 (a multiple of the text's size)",
                    word.size
                ),
            ));
        }
    }
    if text.words.iter().all(|word| !word.text.trim().is_empty())
        && let Err(index) = text.word_ranges()
    {
        issues.push(
            Issue::new(
                "words_mismatch",
                at(index, "text"),
                format!(
                    "clip {id}: word {index} {:?} is not in the text after the words before it",
                    text.words[index].text.trim()
                ),
            )
            .hint("words must appear in content in order, matched exactly (case, accents and punctuation); or leave content out to show the words themselves"),
        );
    }

    let timed = text.is_timed();
    if timed {
        let mut previous: Option<(usize, f64)> = None;
        for (index, word) in text.words.iter().enumerate() {
            let (Some(start), Some(end)) = (word.start, word.end) else {
                issues.push(
                    Issue::new(
                        "word_times_missing",
                        at(index, ""),
                        format!("clip {id}: word {index} has no start and end, unlike other words of the clip"),
                    )
                    .hint("give every word both start and end, or none of them"),
                );
                previous = None;
                continue;
            };
            if !(start.is_finite() && end.is_finite()) || end < start {
                issues.push(Issue::new(
                    "invalid_value",
                    at(index, "end"),
                    format!(
                        "clip {id}: word {index} must end at or after it starts ({start} to {end})"
                    ),
                ));
                continue;
            }
            if let Some((before, before_end)) = previous
                && start < before_end - 1e-6
            {
                issues.push(
                    Issue::new(
                        "words_out_of_order",
                        at(index, "start"),
                        format!("clip {id}: word {index} starts at {start}, before word {before} ends at {before_end}"),
                    )
                    .hint("words are said one after the other, in the order of the text: sort them and end each one at or before the next starts"),
                );
            }
            // A word that ends a little after the clip (as after a trim) is
            // fine; one that is not in it at all is a mistake.
            if start >= clip.duration || (end <= 0.0 && start < 0.0) {
                issues.push(
                    Issue::new(
                        "word_outside_clip",
                        at(index, ""),
                        format!(
                            "clip {id}: word {index} is said at {start}-{end}s, outside the clip (0-{}s)",
                            clip.duration
                        ),
                    )
                    .hint("word times are seconds from the start of the clip; remove the word or lengthen the clip"),
                );
            }
            previous = Some((index, end));
        }
    } else if text.words.iter().any(|word| word.end.is_some()) {
        let index = text
            .words
            .iter()
            .position(|word| word.end.is_some())
            .unwrap();
        issues.push(
            Issue::new(
                "word_times_missing",
                at(index, "start"),
                format!("clip {id}: word {index} has an end but no start"),
            )
            .hint("give every word both start and end, or none of them"),
        );
    }

    let Some(karaoke) = &text.karaoke else {
        return;
    };
    if !timed {
        issues.push(
            Issue::new(
                "missing_word_times",
                format!("{path}/text/karaoke"),
                format!("clip {id}: karaoke needs words with start and end times"),
            )
            .hint(r#"list the words with when they are said: "words": [{"text": "Hello", "start": 0, "end": 0.4}, ...], as `dukcut subtitles --words` writes them"#),
        );
    }
    for (name, value, range) in [
        ("active_scale", karaoke.active_scale, 0.5..=2.0),
        ("unspoken_opacity", karaoke.unspoken_opacity, 0.0..=1.0),
        ("entrance_duration", karaoke.entrance_duration, 0.001..=2.0),
    ] {
        if !range.contains(&value) {
            issues.push(Issue::new(
                "invalid_value",
                format!("{path}/text/karaoke/{name}"),
                format!(
                    "clip {id}: karaoke {name} is {value}, must be from {} to {}",
                    match name {
                        "entrance_duration" => 0.0,
                        _ => *range.start(),
                    },
                    range.end()
                ),
            ));
        }
    }
}

/// `text` with every `${name}` replaced by its value in `params`, or the
/// first name that has none. Outside a composition nothing is replaced.
fn filled(text: &str, params: Option<&BTreeMap<String, String>>) -> Result<String, String> {
    let Some(params) = params else {
        return Ok(text.to_string());
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("${") {
        let Some(length) = rest[open..].find('}') else {
            break;
        };
        let name = &rest[open + 2..open + length];
        let value = params.get(name).ok_or_else(|| name.to_string())?;
        out.push_str(&rest[..open]);
        out.push_str(value);
        rest = &rest[open + length + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn unknown_param(
    path: &str,
    clip: &str,
    name: &str,
    params: Option<&BTreeMap<String, String>>,
) -> Issue {
    let known: Vec<&str> = params
        .into_iter()
        .flat_map(|params| params.keys().map(String::as_str))
        .collect();
    Issue::new(
        "unknown_param",
        path,
        format!("clip {clip}: ${{{name}}} names no param of its composition"),
    )
    .hint(format!(
        "declare it in the composition's params; it has: {}",
        listed(&known)
    ))
}

/// `a, b, c`, or `none`.
fn listed(names: &[&str]) -> String {
    match names.is_empty() {
        true => "none".into(),
        false => names.join(", "),
    }
}

/// A name as one step of a JSON pointer.
pub(crate) fn pointer(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// Compositions in an order that has each after the ones it plays, and
/// those that play themselves, directly or through others, with the
/// problem that makes.
fn composition_order(project: &Project) -> (Vec<&str>, BTreeSet<&str>, Vec<Issue>) {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Open,
        Done,
    }
    fn visit<'p>(
        project: &'p Project,
        id: &'p str,
        states: &mut BTreeMap<&'p str, State>,
        order: &mut Vec<&'p str>,
        looping: &mut BTreeSet<&'p str>,
        issues: &mut Vec<Issue>,
    ) {
        states.insert(id, State::Open);
        let composition = &project.compositions[id];
        for (t, track) in composition.tracks.iter().enumerate() {
            for (c, clip) in track.clips.iter().enumerate() {
                let Some((played, _)) = clip
                    .composition
                    .as_ref()
                    .and_then(|played| project.compositions.get_key_value(played))
                else {
                    continue;
                };
                match states.get(played.as_str()) {
                    None => visit(project, played, states, order, looping, issues),
                    Some(State::Done) => {}
                    Some(State::Open) => {
                        looping.insert(id);
                        issues.push(
                            Issue::new(
                                "composition_cycle",
                                format!(
                                    "/compositions/{}/tracks/{t}/clips/{c}/composition",
                                    pointer(id)
                                ),
                                format!(
                                    "clip {} plays composition {played}, which plays composition {id} in turn",
                                    clip.id
                                ),
                            )
                            .hint("a composition cannot contain itself; remove this clip or play another composition"),
                        );
                    }
                }
            }
        }
        states.insert(id, State::Done);
        order.push(id);
    }
    let (mut states, mut order, mut looping, mut issues) =
        (BTreeMap::new(), Vec::new(), BTreeSet::new(), Vec::new());
    for id in project.compositions.keys() {
        if !states.contains_key(id.as_str()) {
            visit(
                project,
                id,
                &mut states,
                &mut order,
                &mut looping,
                &mut issues,
            );
        }
    }
    // Whatever plays a composition in a loop never ends either.
    loop {
        let more: Vec<&str> = order
            .iter()
            .copied()
            .filter(|id| !looping.contains(id))
            .filter(|id| {
                project.compositions[*id]
                    .tracks
                    .iter()
                    .flat_map(|track| &track.clips)
                    .filter_map(|clip| clip.composition.as_deref())
                    .any(|played| looping.contains(played))
            })
            .collect();
        if more.is_empty() {
            break;
        }
        looping.extend(more);
    }
    (order, looping, issues)
}

/// The values a color correction setting or effect may take, and how to
/// say so.
/// The values a `grade` or `effects` setting may take: lowest, highest,
/// and how to say it.
pub fn look_range(name: &str) -> (f64, f64, &'static str) {
    match name {
        "brightness" | "temperature" | "tint" => (-1.0, 1.0, "between -1 and 1"),
        "contrast" | "saturation" | "sharpen" => (0.0, 4.0, "between 0 and 4"),
        "gamma" => (0.1, 10.0, "between 0.1 and 10"),
        "blur" => (0.0, 0.5, "between 0 and 0.5"),
        "vignette" => (0.0, 1.0, "between 0 and 1"),
        _ => (f64::NEG_INFINITY, f64::INFINITY, "finite"),
    }
}

/// Problems with the transitions of one track's clips, sorted by start;
/// the clips' lead-ins and lead-outs are set along the way.
fn transition_issues(track_path: &str, clips: &mut [(usize, Clip)], fps: FrameRate) -> Vec<Issue> {
    let mut issues = Vec::new();
    let one_frame = fps.frame_time(1).as_secs_f64();
    let seconds = |frames: i64| fps.frame_time(frames).as_secs_f64();
    for n in 0..clips.len() {
        let (c, clip) = &clips[n];
        let Some(entering) = &clip.transition else {
            continue;
        };
        let path = format!("{track_path}/clips/{c}/transition");
        let duration = entering.style.duration();
        let name = entering.style.name();
        if !(duration.is_finite() && duration > 0.0 && duration <= 60.0) {
            issues.push(Issue::new(
                "invalid_value",
                format!("{path}/duration"),
                format!(
                    "clip {}: transition duration is {duration}, must be above 0 and at most 60",
                    clip.id
                ),
            ));
            continue;
        }
        if entering.frames() == 0 {
            issues.push(
                Issue::new(
                    "too_short",
                    format!("{path}/duration"),
                    format!(
                        "clip {}: the {name} is shorter than one output frame",
                        clip.id
                    ),
                )
                .hint(format!("use a duration of at least {one_frame:.3}")),
            );
            continue;
        }
        let previous = n
            .checked_sub(1)
            .map(|m| &clips[m])
            .filter(|(_, previous)| previous.end_frame == clip.start_frame);
        let Some((p, previous)) = previous else {
            let hint = match n.checked_sub(1).map(|m| &clips[m].1) {
                Some(before) => format!(
                    "start it at {:.3}, where clip {} ends, or remove the transition",
                    seconds(before.end_frame),
                    before.id
                ),
                None => "a transition needs a clip ending where this one starts; remove it, or use fade_in".into(),
            };
            issues.push(
                Issue::new(
                    "transition_without_previous",
                    path,
                    format!(
                        "clip {} has a {name} but no clip on its track ends where it starts",
                        clip.id
                    ),
                )
                .hint(hint),
            );
            continue;
        };
        // An adjustment clip has no picture of its own to move.
        let moving = matches!(
            entering.style,
            Transition::Slide { .. } | Transition::Push { .. }
        );
        if let Some(adjusting) = [previous, clip]
            .into_iter()
            .find(|both| moving && both.is_adjustment())
        {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/kind"),
                    format!(
                        "clip {}: an adjustment clip cannot {name} in or out (clip {})",
                        clip.id, adjusting.id
                    ),
                )
                .hint("use dissolve, dip or wipe, which work on the picture it changes"),
            );
            continue;
        }
        if clip.fade_in > 0 {
            issues.push(
                Issue::new(
                    "transition_and_fade",
                    format!("{track_path}/clips/{c}/fade_in"),
                    format!("clip {} has both a fade_in and a {name}", clip.id),
                )
                .hint("the transition already brings it in: remove fade_in"),
            );
        }
        if previous.fade_out > 0 {
            issues.push(
                Issue::new(
                    "transition_and_fade",
                    format!("{track_path}/clips/{p}/fade_out"),
                    format!(
                        "clip {} fades out into the {name} of clip {}",
                        previous.id, clip.id
                    ),
                )
                .hint("the transition already takes it out: remove its fade_out"),
            );
        }
        // The transition must fit inside both clips and clear the one
        // before, which may itself have come in with a transition.
        let room_before = (previous.start_frame
            + previous.transition.as_ref().map_or(0, |t| t.after))
        .max(previous.start_frame);
        let fits = clip.start_frame - entering.before >= room_before
            && entering.after <= clip.end_frame - clip.start_frame;
        if !fits {
            let most = (2 * (clip.start_frame - room_before) + 1)
                .min(2 * (clip.end_frame - clip.start_frame));
            issues.push(
                Issue::new(
                    "transition_too_long",
                    format!("{path}/duration"),
                    format!(
                        "clip {}: the {duration:.3}s {name} does not fit between clip {} and the clip's own end",
                        clip.id, previous.id
                    ),
                )
                .hint(format!("use a duration of at most {:.3}", seconds(most.max(0)))),
            );
            continue;
        }
        // Each clip plays on into its spare source: the previous one after
        // its end, this one before its start.
        let (have_before, _) = clip.spare(fps);
        let (_, have_after) = previous.spare(fps);
        let frames_of = |spare: Option<f64>| {
            spare.map_or(i64::MAX / 4, |s| ((s + 1e-6) / one_frame).floor() as i64)
        };
        let (spare_in, spare_out) = (frames_of(have_before), frames_of(have_after));
        let most = (2 * spare_in + 1).min(2 * spare_out);
        let shorter = match most > 0 {
            true => format!(", or make the {name} at most {:.3}s", seconds(most)),
            false => String::new(),
        };
        // A clip played backwards goes on into the source above the
        // stretch it plays before its start, and below its in after its end.
        let source_before = match clip.reversed() {
            true => "above the stretch it plays backwards",
            false => "before its in",
        };
        let source_after = match previous.reversed() {
            true => "below its in, as it plays backwards",
            false => "after its end",
        };
        if entering.before > spare_in {
            let missing = seconds(entering.before) - have_before.unwrap_or(0.0);
            issues.push(
                Issue::new(
                    "transition_handles",
                    format!("{path}/duration"),
                    format!(
                        "the {name} into clip {} needs {:.3}s of its source {source_before}, which has {:.3}s",
                        clip.id,
                        seconds(entering.before),
                        have_before.unwrap_or(0.0)
                    ),
                )
                .hint(format!(
                    r#"trim {missing:.3}s off its head, keeping it in place: {{"op": "trim", "clip": "{}", "head": {missing:.3}, "ripple": true}}{shorter}"#,
                    clip.id
                )),
            );
        }
        if entering.after > spare_out {
            let missing = seconds(entering.after) - have_after.unwrap_or(0.0);
            issues.push(
                Issue::new(
                    "transition_handles",
                    format!("{path}/duration"),
                    format!(
                        "the {name} out of clip {} needs {:.3}s of its source {source_after}, which has {:.3}s",
                        previous.id,
                        seconds(entering.after),
                        have_after.unwrap_or(0.0)
                    ),
                )
                .hint(format!(
                    r#"trim {missing:.3}s off its tail: {{"op": "trim", "clip": "{}", "tail": {missing:.3}, "ripple": true}}{shorter}"#,
                    previous.id
                )),
            );
        }
        let (before, after) = (entering.before, entering.after);
        clips[n - 1].1.lead_out = after;
        clips[n].1.lead_in = before;
    }
    issues
}

/// Problems with the limiter, loudness and ducking settings.
/// What is wrong with a gradient found at JSON pointer `path`, said of
/// `who`. `still` when it cannot be animated (the background).
fn gradient_issues(gradient: &project::Gradient, path: &str, who: &str, still: bool) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut wrong = |code: &'static str, at: String, message: String, hint: &str| {
        let issue = Issue::new(code, at, format!("{who}: {message}"));
        issues.push(match hint {
            "" => issue,
            hint => issue.hint(hint),
        });
    };
    let animation = |name: &str, problem: Option<&'static str>, moves: bool| match problem {
        Some(problem) => Some(format!("gradient {name} {problem}")),
        None if still && moves => Some(format!(
            "the background's gradient {name} cannot be animated"
        )),
        None => None,
    };
    if gradient.stops.len() < 2 {
        wrong(
            "invalid_gradient",
            format!("{path}/stops"),
            format!(
                "a gradient needs at least two stops, it has {}",
                gradient.stops.len()
            ),
            r##"two colors: "stops": ["#ff512f", "#dd2476"]"##,
        );
    }
    let mut last = 0.0;
    for (index, stop) in gradient.stops.iter().enumerate() {
        let at = format!("{path}/stops/{index}");
        if let Some(position) = stop.at() {
            if !(0.0..=1.0).contains(&position) {
                wrong(
                    "invalid_gradient",
                    format!("{at}/at"),
                    format!("stop {index} is at {position}, must be between 0 and 1"),
                    "0 is the start of the gradient and 1 its end",
                );
            } else if position < last {
                wrong(
                    "invalid_gradient",
                    format!("{at}/at"),
                    format!("stop {index} is at {position}, before the stop ahead of it at {last}"),
                    "list the stops in order from the start of the gradient to its end",
                );
            } else {
                last = position;
            }
        }
        if let project::GradientStop::At(stop) = stop {
            let color = animation("color", stop.color.problem(), stop.color.fixed().is_none());
            if let Some(message) = color {
                wrong("invalid_animation", format!("{at}/color"), message, "");
            }
            let opacity = animation(
                "opacity",
                stop.opacity.problem(),
                stop.opacity.fixed().is_none(),
            );
            if let Some(message) = opacity {
                wrong("invalid_animation", format!("{at}/opacity"), message, "");
            } else if !stop
                .opacity
                .values()
                .iter()
                .all(|value| (0.0..=1.0).contains(value))
            {
                wrong(
                    "invalid_value",
                    format!("{at}/opacity"),
                    "stop opacity must be between 0 and 1".into(),
                    "",
                );
            }
        }
    }
    let radial = gradient.kind == project::GradientKind::Radial;
    if let Some(message) = animation(
        "angle",
        gradient.angle.problem(),
        gradient.angle.fixed().is_none(),
    ) {
        wrong("invalid_animation", format!("{path}/angle"), message, "");
    } else if !gradient
        .angle
        .values()
        .iter()
        .all(|angle| angle.is_finite())
    {
        wrong(
            "invalid_value",
            format!("{path}/angle"),
            "gradient angle must be finite".into(),
            "",
        );
    } else if radial && gradient.angle != Animated::Fixed(180.0) {
        wrong(
            "invalid_value",
            format!("{path}/angle"),
            "angle applies only to a linear gradient".into(),
            "a radial gradient goes out from its center",
        );
    }
    if !gradient
        .center
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 4.0)
    {
        wrong(
            "invalid_value",
            format!("{path}/center"),
            "gradient center must be between -4 and 4".into(),
            "",
        );
    } else if !radial && gradient.center != [0.5, 0.5] {
        wrong(
            "invalid_value",
            format!("{path}/center"),
            "center applies only to a radial gradient".into(),
            r#"set "kind": "radial""#,
        );
    }
    if let Some(radius) = gradient.radius {
        if !(radius > 0.0 && radius <= 16.0) {
            wrong(
                "invalid_value",
                format!("{path}/radius"),
                "gradient radius must be above 0 and at most 16".into(),
                "",
            );
        } else if !radial {
            wrong(
                "invalid_value",
                format!("{path}/radius"),
                "radius applies only to a radial gradient".into(),
                r#"set "kind": "radial""#,
            );
        }
    }
    issues
}

fn mixing_issues(project: &Project) -> Vec<Issue> {
    let mut issues = Vec::new();
    let range = |path: String, value: f64, (min, max): (f64, f64), what: &str, hint: &str| {
        (!(value.is_finite() && min <= value && value <= max)).then(|| {
            Issue::new(
                "invalid_value",
                path,
                format!("{what} is {value}, must be between {min} and {max}"),
            )
            .hint(hint)
        })
    };
    if let Some(limiter) = &project.output.limiter {
        issues.extend(range(
            "/output/limiter/ceiling_db".into(),
            limiter.ceiling_db,
            (-24.0, 0.0),
            "limiter ceiling_db",
            "a ceiling is at or below full scale; -1 leaves room for encoding",
        ));
        issues.extend(range(
            "/output/limiter/release".into(),
            limiter.release,
            (0.001, 2.0),
            "limiter release",
            "seconds; 0.1 is a good start",
        ));
    }
    if let Some(loudness) = project.output.loudness {
        issues.extend(range(
            "/output/loudness".into(),
            loudness,
            (-70.0, -5.0),
            "loudness",
            "LUFS: -14 suits online video, -23 is EBU R128 broadcast",
        ));
    }
    let known: Vec<&str> = project.tracks.iter().map(|t| t.id.as_str()).collect();
    for (t, track) in project.tracks.iter().enumerate() {
        let Some(duck) = &track.duck else { continue };
        let path = format!("/tracks/{t}/duck");
        if duck.under.is_empty() {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/under"),
                    format!("track {}: duck.under names no track", track.id),
                )
                .hint("list the ids of the tracks it should duck under, e.g. [\"voice\"]"),
            );
        }
        for (i, id) in duck.under.iter().enumerate() {
            if *id == track.id {
                issues.push(
                    Issue::new(
                        "duck_under_itself",
                        format!("{path}/under/{i}"),
                        format!("track {} cannot duck under itself", track.id),
                    )
                    .hint("name the other tracks whose sound should lower this one"),
                );
            } else if !known.contains(&id.as_str()) {
                let others: Vec<&str> = known.iter().copied().filter(|k| *k != track.id).collect();
                issues.push(
                    Issue::new(
                        "unknown_track",
                        format!("{path}/under/{i}"),
                        format!("track {}: duck.under names no track {id:?}", track.id),
                    )
                    .hint(format!(
                        "tracks: {}",
                        if others.is_empty() {
                            "none".into()
                        } else {
                            others.join(", ")
                        }
                    )),
                );
            }
        }
        let what = |name: &str| format!("track {}: duck {name}", track.id);
        if duck.amount_db > 0.0 {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/amount_db"),
                    format!(
                        "{} is {}, must be 0 or below",
                        what("amount_db"),
                        duck.amount_db
                    ),
                )
                .hint(format!("ducking lowers the sound: use {}", -duck.amount_db)),
            );
        } else {
            issues.extend(range(
                format!("{path}/amount_db"),
                duck.amount_db,
                (-60.0, 0.0),
                &what("amount_db"),
                "-12 is a usual amount for music under a voice",
            ));
        }
        issues.extend(range(
            format!("{path}/threshold_db"),
            duck.threshold_db,
            (-90.0, 0.0),
            &what("threshold_db"),
            "dB relative to full scale; -40 catches speech and ignores room noise",
        ));
        for (name, value, max) in [
            ("attack", duck.attack, 5.0),
            ("hold", duck.hold, 10.0),
            ("release", duck.release, 10.0),
        ] {
            issues.extend(range(
                format!("{path}/{name}"),
                value,
                (0.0, max),
                &what(name),
                "seconds",
            ));
        }
    }
    issues
}

/// Problems with the filters, EQ, gate and compressor of a clip or a track,
/// whose `audio` is at JSON pointer `path`. `who` names it, e.g. `clip a`.
fn audio_issues(chain: project::Chain, path: &str, who: &str, rate: u32) -> Vec<Issue> {
    let mut issues = Vec::new();
    let nyquist = rate as f64 / 2.0;
    let mut range = |at: String, value: f64, (min, max): (f64, f64), what: String, hint: &str| {
        if !(value.is_finite() && min <= value && value <= max) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    at,
                    format!("{who}: {what} is {value}, must be between {min} and {max}"),
                )
                .hint(hint),
            );
        }
    };
    // Below Nyquist, with a little room: a filter there does nothing useful.
    let top = (nyquist * 0.98).floor();
    let hz = format!(
        "Hz, above 0 and below half the sample rate ({nyquist} Hz); 80 for rumble, 8000 for hiss"
    );
    for (name, cutoff) in [("highpass", chain.highpass), ("lowpass", chain.lowpass)] {
        if let Some(cutoff) = cutoff {
            range(
                format!("{path}/{name}"),
                cutoff,
                (1.0, top),
                format!("audio {name}"),
                &hz,
            );
        }
    }
    for (n, band) in chain.eq.iter().enumerate() {
        let at = |name: &str| format!("{path}/eq/{n}/{name}");
        range(
            at("freq"),
            band.freq,
            (1.0, top),
            format!("audio eq {n} freq"),
            &hz,
        );
        range(
            at("gain_db"),
            band.gain_db,
            (-24.0, 24.0),
            format!("audio eq {n} gain_db"),
            "dB: positive boosts, negative cuts; a few dB is usually enough",
        );
        range(
            at("q"),
            band.q,
            (0.05, 20.0),
            format!("audio eq {n} q"),
            "0.7 is broad, 1 about an octave and a third, 5 narrow",
        );
    }
    if let Some(gate) = chain.gate {
        let at = |name: &str| format!("{path}/gate/{name}");
        range(
            at("threshold_db"),
            gate.threshold_db,
            (-100.0, 0.0),
            "audio gate threshold_db".into(),
            "dBFS, between the noise floor and the quietest sound to keep; -50 is a start",
        );
        range(
            at("range_db"),
            gate.range_db,
            (-100.0, 0.0),
            "audio gate range_db".into(),
            "how much the gate lowers the sound, negative: -40, or -100 for silence",
        );
        for (name, value, max) in [
            ("attack", gate.attack, 1.0),
            ("hold", gate.hold, 5.0),
            ("release", gate.release, 5.0),
        ] {
            range(
                at(name),
                value,
                (0.0, max),
                format!("audio gate {name}"),
                "seconds",
            );
        }
    }
    if let Some(compressor) = chain.compressor {
        let at = |name: &str| format!("{path}/compressor/{name}");
        range(
            at("threshold_db"),
            compressor.threshold_db,
            (-60.0, 0.0),
            "audio compressor threshold_db".into(),
            "dBFS; -20 suits speech",
        );
        range(
            at("ratio"),
            compressor.ratio,
            (1.0, 20.0),
            "audio compressor ratio".into(),
            "1 changes nothing, 3 suits speech, 10 and above is close to a limiter",
        );
        range(
            at("attack"),
            compressor.attack,
            (0.0, 1.0),
            "audio compressor attack".into(),
            "seconds; 0.01 suits speech",
        );
        range(
            at("release"),
            compressor.release,
            (0.001, 5.0),
            "audio compressor release".into(),
            "seconds; 0.15 suits speech",
        );
        range(
            at("makeup_db"),
            compressor.makeup_db,
            (0.0, 30.0),
            "audio compressor makeup_db".into(),
            "dB added after compressing; or leave it at 0 and set output.loudness",
        );
        range(
            at("knee_db"),
            compressor.knee_db,
            (0.0, 24.0),
            "audio compressor knee_db".into(),
            "dB; 0 is a hard knee, 6 a gentle one",
        );
    }
    if let (Some(high), Some(low)) = (chain.highpass, chain.lowpass)
        && high.is_finite()
        && low.is_finite()
        && high >= low
    {
        issues.push(
            Issue::new(
                "invalid_value",
                format!("{path}/lowpass"),
                format!("{who}: audio lowpass {low} Hz is not above highpass {high} Hz, so nothing would be heard"),
            )
            .hint("keep the band between them: highpass below lowpass, e.g. 80 and 12000"),
        );
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioStreamInfo, VideoStreamInfo};

    fn media(seconds: f64, video: bool, audio: bool) -> MediaInfo {
        MediaInfo {
            duration: Time::from_secs_f64(seconds),
            still: false,
            video: video.then(|| VideoStreamInfo {
                codec: "h264".into(),
                width: 1280,
                height: 720,
                fps: FrameRate::new(30, 1),
                pixel_format: "yuv420p".into(),
                color: Default::default(),
            }),
            audio: audio.then(|| AudioStreamInfo {
                codec: "aac".into(),
                sample_rate: 48_000,
                channels: 2,
            }),
        }
    }

    /// `a.mp4` has 10 s of video and audio, `music.mp3` 60 s of audio only.
    fn check(tracks: &str) -> Result<Timeline, Vec<Issue>> {
        check_with("{}", tracks)
    }

    /// Like [`check`], with `compositions` too.
    fn check_with(compositions: &str, tracks: &str) -> Result<Timeline, Vec<Issue>> {
        let json = format!(
            r#"{{"version": 1,
                "output": {{"width": 1920, "height": 1080, "fps": 30}},
                "assets": {{"a": {{"path": "a.mp4"}}, "music": {{"path": "music.mp3"}}, "gone": {{"path": "gone.mp4"}}}},
                "compositions": {compositions},
                "tracks": {tracks}}}"#
        );
        let project: Project = serde_json::from_str(&json).unwrap();
        resolve(&project, Path::new("/proj"), &mut |path| match path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
        {
            "a.mp4" => Ok(media(10.0, true, true)),
            "music.mp3" => Ok(media(60.0, false, true)),
            _ => Err("No such file or directory".into()),
        })
    }

    fn codes(result: Result<Timeline, Vec<Issue>>) -> Vec<(&'static str, String)> {
        result
            .unwrap_err()
            .into_iter()
            .map(|issue| (issue.code, issue.path))
            .collect()
    }

    #[test]
    fn caption_words_are_checked_against_the_text_and_the_clip() {
        let words = |text: &str| {
            check(&format!(
                r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "t", "start": 0, "duration": 2, "text": {text}}}]}}]"#
            ))
        };
        // Words alone are the text; with content they are found in it.
        let timeline = words(
            r#"{"words": [{"text": "Hello", "start": 0, "end": 0.5}, {"text": "world\n", "start": 0.5, "end": 1.5},
                          {"text": "again", "start": 1.5, "end": 2.2}], "karaoke": {}}"#,
        )
        .unwrap();
        let Source::Text { text, .. } = &timeline.tracks[0].clips[0].source else {
            panic!("not text");
        };
        assert_eq!(text.content, "Hello world\nagain");
        assert!(
            words(
                r##"{"content": "Hi, you there", "words": [{"text": "you", "color": "#ff0000"}]}"##
            )
            .is_ok()
        );

        let found = |text: &str| codes(words(text));
        let at = |field: &str| format!("/tracks/0/clips/0/text/{field}");
        assert_eq!(
            found(r#"{"content": "one two", "words": [{"text": "two"}, {"text": "one"}]}"#),
            [("words_mismatch", at("words/1/text"))]
        );
        assert_eq!(
            found(
                r#"{"words": [{"text": "a", "start": 0, "end": 0.5}, {"text": "b", "start": 0.4, "end": 1}]}"#
            ),
            [("words_out_of_order", at("words/1/start"))]
        );
        assert_eq!(
            found(r#"{"words": [{"text": "a", "start": 0, "end": 0.5}, {"text": "b"}]}"#),
            [("word_times_missing", at("words/1"))]
        );
        assert_eq!(
            found(r#"{"words": [{"text": "a", "start": 0.5, "end": 0.4}]}"#),
            [("invalid_value", at("words/0/end"))]
        );
        assert_eq!(
            found(
                r#"{"words": [{"text": "a", "start": 0, "end": 1}, {"text": "b", "start": 2, "end": 3}]}"#
            ),
            [("word_outside_clip", at("words/1"))]
        );
        assert_eq!(
            found(
                r#"{"words": [{"text": "a"}], "karaoke": {"active_scale": 3, "unspoken_opacity": -1}}"#
            ),
            [
                ("missing_word_times", at("karaoke")),
                ("invalid_value", at("karaoke/active_scale")),
                ("invalid_value", at("karaoke/unspoken_opacity"))
            ]
        );
        assert_eq!(
            found(r#"{"content": "a b", "highlight": "a", "words": [{"text": "b", "size": 9}]}"#),
            [
                ("highlight_with_words", at("highlight")),
                ("invalid_value", at("words/0/size"))
            ]
        );
        assert_eq!(
            found(r#"{"words": []}"#),
            [("invalid_value", at("content"))]
        );
        let bad: Result<crate::project::Text, _> =
            serde_json::from_str(r#"{"words": [{"text": "a", "color": "red"}]}"#);
        assert!(bad.unwrap_err().to_string().contains("#rrggbb"));
    }

    #[test]
    fn params_fill_the_words_of_a_caption() {
        let timeline = check_with(
            r#"{"caption": {"params": {"who": "you"}, "tracks": [{"id": "ct", "kind": "video", "clips": [
                {"id": "line", "start": 0, "duration": 2, "text": {"content": "hello ${who}",
                 "words": [{"text": "hello", "start": 0, "end": 0.5}, {"text": "${who}", "start": 0.5, "end": 1}],
                 "karaoke": {}}}]}]}}"#,
            r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "c", "composition": "caption", "params": {"who": "Ana"}, "start": 0, "duration": 2}]}]"#,
        )
        .unwrap();
        let Source::Composition(nested) = &timeline.tracks[0].clips[0].source else {
            panic!("not a composition");
        };
        let Source::Text { text, .. } = &nested.timeline.tracks[0].clips[0].source else {
            panic!("not text");
        };
        assert_eq!(
            (text.content.as_str(), text.words[1].text.as_str()),
            ("hello Ana", "Ana")
        );
        // Its words change what is on screen between the clip's edges.
        let mut changes = timeline.caption_changes();
        changes.sort_unstable();
        assert_eq!(changes, [0, 15, 30]);
    }

    /// A lower third: a band and a name over it for 4 s, with a sting.
    const LOWER_THIRD: &str = r##"{"lower": {"params": {"name": "Name", "role": ""}, "tracks": [
        {"id": "lt_band", "kind": "video", "clips": [
            {"id": "band", "shape": {"size": [1, 0.2], "color": "#102030"}, "start": 0, "duration": 4}]},
        {"id": "lt_words", "kind": "video", "clips": [
            {"id": "name", "text": {"content": "${name}\n${role}", "highlight": "${name}"}, "start": 0.5, "duration": 3.5}]},
        {"id": "lt_sound", "kind": "audio", "clips": [
            {"id": "sting", "asset": "music", "start": 0, "duration": 1}]}]}}"##;

    #[test]
    fn a_clip_plays_a_composition_with_its_own_params() {
        let timeline = check_with(
            LOWER_THIRD,
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "asset": "a", "start": 0, "duration": 10}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "ana", "composition": "lower", "params": {"name": "Ana"}, "start": 1, "duration": 4},
                    {"id": "luis", "composition": "lower", "params": {"name": "Luis", "role": "CTO"},
                     "start": 6, "in": 1, "duration": 2, "mute": true}]},
                {"id": "a1", "kind": "audio", "clips": [
                    {"id": "only_sound", "composition": "lower", "start": 0, "duration": 1}]}]"#,
        )
        .unwrap();
        assert_eq!(timeline.frames, 300);
        let words = |clip: &Clip| {
            let Source::Composition(nested) = &clip.source else {
                panic!("{} plays no composition", clip.id);
            };
            let Source::Text { text, .. } = &nested.timeline.tracks[1].clips[0].source else {
                panic!("not text");
            };
            (text.content.clone(), text.highlight.clone().unwrap())
        };
        let (ana, luis) = (&timeline.tracks[1].clips[0], &timeline.tracks[1].clips[1]);
        assert_eq!(words(ana), ("Ana\n".to_string(), "Ana".to_string()));
        assert_eq!(words(luis), ("Luis\nCTO".to_string(), "Luis".to_string()));
        assert!(ana.shows_picture() && ana.plays_audio());
        assert!(luis.shows_picture() && !luis.plays_audio(), "muted");
        let sound = &timeline.tracks[2].clips[0];
        assert!(!sound.shows_picture() && sound.plays_audio());

        // Frame 190 is 10 frames into luis, which starts 1 s into the
        // composition: frame 40 of it.
        let (nested, inside) = luis.nested(190).unwrap();
        assert_eq!(
            (nested.id.as_str(), inside, nested.timeline.frames),
            ("lower", 40, 120)
        );
        // It has a second of the composition before its in and one after
        // its end to play in a transition.
        assert_eq!(luis.spare(timeline.fps), (Some(1.0), Some(1.0)));
        assert_eq!(ana.spare(timeline.fps), (Some(0.0), Some(0.0)));

        // What is on screen changes where the clips inside begin and end,
        // seen from the timeline: name comes in half a second into ana.
        let mut edges = timeline.edges(true);
        edges.sort_unstable();
        edges.dedup();
        assert_eq!(edges, [0, 30, 45, 150, 180, 240, 300]);
        // The composition itself is kept as it plays with its own params.
        assert_eq!(timeline.compositions["lower"].frames, 120);
        assert_eq!(timeline.all_clips().len(), 4 + 3 * 3);
    }

    #[test]
    fn compositions_are_validated_where_they_are_defined_and_where_they_are_played() {
        let found = codes(check_with(
            r#"{"empty": {},
                "loop": {"tracks": [{"id": "l", "kind": "video", "clips": [
                    {"id": "again", "composition": "outer", "start": 0, "duration": 1}]}]},
                "outer": {"tracks": [{"id": "o", "kind": "video", "clips": [
                    {"id": "inner", "composition": "loop", "start": 0, "duration": 1}]}]},
                "words": {"params": {"title": "Title"}, "tracks": [{"id": "w", "kind": "video", "duck": {"under": ["v"]}, "clips": [
                    {"id": "typo", "text": {"content": "${titel}"}, "start": 0, "duration": 2},
                    {"id": "c1", "text": {"content": "${title}"}, "start": 2, "duration": 2}]}]},
                "card": {"params": {"title": "Title"}, "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "line", "text": {"content": "${title}"}, "start": 0, "duration": 2}]}]}}"#,
            r#"[{"id": "v", "kind": "video", "clips": [
                    {"id": "c1", "composition": "nope", "start": 0, "duration": 1},
                    {"id": "c2", "composition": "card", "start": 1, "duration": 3},
                    {"id": "c3", "composition": "card", "start": 4, "duration": 1, "speed": 2, "params": {"titel": "x"}},
                    {"id": "c4", "composition": "card", "start": 5, "duration": 1, "params": {"title": " "}},
                    {"id": "c5", "composition": "card", "asset": "a", "start": 6, "duration": 1},
                    {"id": "c6", "asset": "a", "start": 7, "duration": 1, "params": {"title": "x"}},
                    {"id": "c7", "composition": "outer", "start": 8, "duration": 1},
                    {"id": "c8", "composition": "card", "start": 9, "duration": 1, "crop": [0, 0, 0.5, 1], "radius": 0.1}]},
                {"id": "a", "kind": "audio", "clips": [
                    {"id": "c9", "composition": "card", "start": 0, "duration": 1}]}]"#,
        ));
        let at = |path: &str| path.to_string();
        assert_eq!(
            found,
            [
                (
                    "composition_cycle",
                    at("/compositions/outer/tracks/0/clips/0/composition")
                ),
                ("empty_composition", at("/compositions/empty/tracks")),
                (
                    "unknown_param",
                    at("/compositions/words/tracks/0/clips/0/text/content")
                ),
                ("invalid_value", at("/compositions/words/tracks/0/duck")),
                ("duplicate_id", at("/tracks/0/id")),
                ("duplicate_id", at("/tracks/0/clips/0/id")),
                ("unknown_composition", at("/tracks/0/clips/0/composition")),
                ("source_overrun", at("/tracks/0/clips/1/duration")),
                ("invalid_value", at("/tracks/0/clips/2/speed")),
                ("unknown_param", at("/tracks/0/clips/2/params/titel")),
                ("invalid_value", at("/tracks/0/clips/3/params")),
                ("invalid_clip", at("/tracks/0/clips/4")),
                ("invalid_value", at("/tracks/0/clips/5/params")),
                ("missing_stream", at("/tracks/1/clips/0/composition")),
            ]
        );
    }

    #[test]
    fn a_composition_can_play_another_and_pass_its_params_on() {
        let timeline = check_with(
            r#"{"line": {"params": {"words": "?"}, "tracks": [{"id": "l", "kind": "video", "clips": [
                    {"id": "t", "text": {"content": "<${words}>"}, "start": 0, "duration": 2}]}]},
                "card": {"params": {"title": "Title"}, "tracks": [{"id": "k", "kind": "video", "clips": [
                    {"id": "top", "composition": "line", "params": {"words": "${title}!"}, "start": 1, "duration": 2}]}]}}"#,
            r#"[{"id": "v", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "params": {"title": "Hola"}, "start": 0, "duration": 3}]}]"#,
        )
        .unwrap();
        let clips = timeline.all_clips();
        let ids: Vec<&str> = clips.iter().map(|(_, clip)| clip.id.as_str()).collect();
        assert_eq!(ids, ["c", "top", "t"]);
        let Source::Text { text, .. } = &clips[2].1.source else {
            panic!("not text");
        };
        assert_eq!(text.content, "<Hola!>");
        let mut edges = timeline.edges(true);
        edges.sort_unstable();
        edges.dedup();
        assert_eq!(edges, [0, 30, 90]);
    }

    #[test]
    fn resolves_clips_to_frames() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c2", "asset": "a", "start": 2.5, "in": 4, "duration": 3},
                    {"id": "c1", "asset": "a", "start": 0, "in": 1, "duration": 2.5, "mute": true}]},
                {"id": "a1", "kind": "audio", "clips": [
                    {"id": "m", "asset": "music", "start": 0, "duration": 5.5, "gain_db": -6}]}]"#,
        )
        .unwrap();

        assert_eq!(timeline.frames, 165);
        let video = &timeline.tracks[0];
        assert_eq!(
            video
                .clips
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            ["c1", "c2"],
            "sorted by start"
        );
        assert_eq!(
            (video.clips[1].start_frame, video.clips[1].end_frame),
            (75, 165)
        );
        let shown = video.clips[1].media().unwrap();
        assert_eq!(shown.path, Path::new("/proj/a.mp4"));
        assert_eq!(shown.picture, Some((1280, 720)));
        assert!(!video.clips[0].plays_audio() && video.clips[1].plays_audio());
        assert_eq!(video.clip_at(74).unwrap().1.id, "c1");
        assert_eq!(video.clip_at(75).unwrap().1.id, "c2");
        assert!(video.clip_at(165).is_none());

        let music = &timeline.tracks[1].clips[0];
        assert!(!music.shows_picture());
        assert!((music.gain_at(0.0, timeline.fps) - 0.501).abs() < 0.001);
    }

    #[test]
    fn reports_every_problem_with_its_location() {
        let found = codes(check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "asset": "a", "start": 0, "duration": 4},
                    {"id": "c2", "asset": "a", "start": 3, "duration": 2},
                    {"id": "c3", "asset": "a", "start": 6, "in": 8, "duration": 5},
                    {"id": "c4", "asset": "nope", "start": 20, "duration": 1},
                    {"id": "c5", "asset": "music", "start": 30, "duration": 1},
                    {"id": "c1", "asset": "gone", "start": 40, "duration": -1, "opacity": 2}]}]"#,
        ));
        assert_eq!(
            found,
            [
                ("source_overrun", "/tracks/0/clips/2/duration".to_string()),
                ("unknown_asset", "/tracks/0/clips/3/asset".to_string()),
                ("missing_stream", "/tracks/0/clips/4/asset".to_string()),
                ("duplicate_id", "/tracks/0/clips/5/id".to_string()),
                ("invalid_time", "/tracks/0/clips/5/duration".to_string()),
                ("invalid_value", "/tracks/0/clips/5/opacity".to_string()),
                ("asset_unreadable", "/assets/gone/path".to_string()),
                ("overlap", "/tracks/0/clips/1/start".to_string()),
            ]
        );
    }

    #[test]
    fn lines_paths_and_masks_resolve_and_are_validated() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "line", "shape": {"kind": "line", "points": [[-0.5, 0], [0.5, 0]]}, "start": 0, "duration": 1},
                    {"id": "arrow", "shape": {"kind": "arrow", "points": [[0, 0], [0.5, 0.5], [1, 0]], "width": 0.02, "outline": 0.002}, "start": 1, "duration": 1},
                    {"id": "path", "shape": {"kind": "path", "size": [0.2, 0.2], "path": "M0 0h10v10z", "view": [0, 0, 24, 24], "fill_rule": "evenodd"}, "start": 2, "duration": 1},
                    {"id": "cut", "asset": "a", "start": 3, "duration": 1, "mask": {"kind": "ellipse", "size": [0.5, 1], "feather": 0.1}},
                    {"id": "hole", "shape": {"size": [1, 1]}, "start": 4, "duration": 1, "mask": {"kind": "path", "path": "M0 0h10v10z", "invert": true}},
                    {"id": "opening", "asset": "a", "start": 5, "duration": 1,
                     "mask": {"kind": "ellipse", "size": [{"t": 0, "v": [0.1, 0.1]}, {"t": 1, "v": [1, 1]}], "position": [{"t": 0, "v": [0, 0]}, {"t": 1, "v": [0.5, 0]}]}}]}]"#,
        )
        .unwrap();
        let clips = &timeline.tracks[0].clips;
        assert!(clips.iter().all(Clip::shows_picture));
        assert!(clips[3].mask.is_some() && clips[4].mask.as_ref().unwrap().invert);
        assert!(clips[3].is_steady() && !clips[5].is_steady());

        let found = codes(check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "dot", "shape": {"kind": "line", "points": [[0, 0]]}, "start": 0, "duration": 1},
                    {"id": "far", "shape": {"kind": "arrow", "points": [[0, 0], [3, 0]], "width": 0, "size": [1, 1]}, "start": 1, "duration": 1},
                    {"id": "box", "shape": {"size": [1, 1], "points": [[0, 0], [1, 1]], "path": "M0 0h1v1z"}, "start": 2, "duration": 1},
                    {"id": "none", "shape": {"kind": "path", "size": [1, 1]}, "start": 3, "duration": 1},
                    {"id": "bad", "shape": {"kind": "path", "size": [1, 1], "path": "M0 0 L 5"}, "start": 4, "duration": 1},
                    {"id": "unsized", "shape": {"kind": "path", "path": "M0 0h1v1z"}, "start": 5, "duration": 1},
                    {"id": "masks", "asset": "a", "start": 6, "duration": 1,
                     "mask": {"size": [0, 1], "position": [9, 0], "radius": -1, "feather": 2, "path": "M0 0h1v1z"}},
                    {"id": "empty", "asset": "a", "start": 7, "duration": 1, "mask": {"kind": "path"}},
                    {"id": "keys", "asset": "a", "start": 9, "duration": 1,
                     "mask": {"size": [{"t": 0, "v": [1, 1]}, {"t": 1, "v": [0, 0]}], "feather": []}},
                    {"id": "flat", "asset": "a", "start": 8, "duration": 1, "mask": {"kind": "path", "path": "M0 0h5"}}]}]"#,
        ));
        let at = |pointer: &str| ("invalid_value", format!("/tracks/0/clips/{pointer}"));
        assert_eq!(
            found,
            [
                at("0/shape/points"),
                at("1/shape/points"),
                at("1/shape/width"),
                at("1/shape/size"),
                at("2/shape/points"),
                at("2/shape/path"),
                at("3/shape/path"),
                at("4/shape/path"),
                at("5/shape/size"),
                at("6/mask/size"),
                at("6/mask/position"),
                at("6/mask/radius"),
                at("6/mask/feather"),
                at("6/mask/path"),
                at("7/mask/path"),
                at("8/mask/size"),
                ("invalid_animation", "/tracks/0/clips/8/mask/feather".into()),
                at("9/mask/path"),
            ]
        );
    }

    #[test]
    fn gradients_polygons_and_stars_resolve_and_are_validated() {
        let timeline = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "two", "shape": {"size": [1, 1], "gradient": {"stops": ["#ff512f", "#dd2476"]}}, "start": 0, "duration": 1},
                    {"id": "round", "shape": {"kind": "ellipse", "size": [0.2, 0.2],
                     "gradient": {"kind": "radial", "center": [0.3, 0.3], "radius": 0.8,
                                  "stops": ["#ffffff", {"color": "#000000", "opacity": 0}]}}, "start": 1, "duration": 1},
                    {"id": "turning", "shape": {"kind": "star", "size": [0.2, 0.2], "sides": 7, "inner": 0.3, "radius": 0.01,
                     "gradient": {"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 360}], "stops": ["#ff0000", "#00ff00", "#0000ff"]}}, "start": 2, "duration": 1},
                    {"id": "hex", "shape": {"kind": "polygon", "size": [0.2, 0.2]}, "start": 3, "duration": 1}]}]"##,
        )
        .unwrap();
        let clips = &timeline.tracks[0].clips;
        assert!(clips[0].is_steady() && clips[1].is_steady() && clips[3].is_steady());
        assert!(!clips[2].is_steady(), "a turning gradient moves");
        let Source::Shape(shape) = &clips[2].source else {
            panic!()
        };
        assert_eq!(
            shape.gradient.as_ref().unwrap().positions(),
            [0.0, 0.5, 1.0]
        );

        let found = codes(check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "one", "shape": {"size": [1, 1], "gradient": {"stops": ["#ff0000"]}}, "start": 0, "duration": 1},
                    {"id": "order", "shape": {"size": [1, 1], "gradient": {"stops": [{"at": 0.6, "color": "#ff0000"}, {"at": 0.4, "color": "#00ff00"}]}}, "start": 1, "duration": 1},
                    {"id": "outside", "shape": {"size": [1, 1], "gradient": {"stops": ["#ff0000", {"at": 1.5, "color": "#00ff00", "opacity": 2}]}}, "start": 2, "duration": 1},
                    {"id": "both", "shape": {"size": [1, 1], "color": "#ff0000", "gradient": {"stops": ["#ff0000", "#00ff00"]}}, "start": 3, "duration": 1},
                    {"id": "mixed", "shape": {"size": [1, 1], "gradient": {"angle": 90, "center": [0, 0], "radius": 1, "stops": ["#ff0000", "#00ff00"]}}, "start": 4, "duration": 1},
                    {"id": "sides", "shape": {"kind": "polygon", "size": [1, 1], "sides": 2}, "start": 5, "duration": 1},
                    {"id": "inner", "shape": {"kind": "star", "size": [1, 1], "inner": 1.2, "sides": 101}, "start": 6, "duration": 1},
                    {"id": "misplaced", "shape": {"size": [1, 1], "sides": 5, "inner": 0.5}, "start": 7, "duration": 1},
                    {"id": "keys", "shape": {"size": [1, 1], "gradient": {"angle": [], "stops": ["#ff0000", {"color": []}]}}, "start": 8, "duration": 1}]}]"##,
        ));
        let at = |code: &'static str, pointer: &str| (code, format!("/tracks/0/clips/{pointer}"));
        assert_eq!(
            found,
            [
                at("invalid_gradient", "0/shape/gradient/stops"),
                at("invalid_gradient", "1/shape/gradient/stops/1/at"),
                at("invalid_gradient", "2/shape/gradient/stops/1/at"),
                at("invalid_value", "2/shape/gradient/stops/1/opacity"),
                at("color_and_gradient", "3/shape/gradient"),
                at("invalid_value", "4/shape/gradient/center"),
                at("invalid_value", "4/shape/gradient/radius"),
                at("invalid_value", "5/shape/sides"),
                at("invalid_value", "6/shape/sides"),
                at("invalid_value", "6/shape/inner"),
                at("invalid_value", "7/shape/sides"),
                at("invalid_value", "7/shape/inner"),
                at("invalid_animation", "8/shape/gradient/stops/1/color"),
                at("invalid_animation", "8/shape/gradient/angle"),
            ]
        );

        // The background takes a gradient, which cannot move.
        let background = |gradient: &str| {
            let json = format!(
                r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": {gradient}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "c", "shape": {{"size": [0.5, 0.5]}}, "start": 0, "duration": 1}}]}}]}}"##
            );
            let project: Project = serde_json::from_str(&json).unwrap();
            resolve(&project, Path::new("/proj"), &mut |_| unreachable!())
        };
        let timeline = background(r##"{"angle": 45, "stops": ["#000000", "#ffffff"]}"##).unwrap();
        assert!(timeline.background_gradient.is_some());
        assert_eq!(
            background(r##""#102030""##).unwrap().background,
            [0x10, 0x20, 0x30]
        );
        assert_eq!(
            codes(background(
                r##"{"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 90}], "stops": ["#000000"]}"##
            )),
            [
                ("invalid_gradient", "/output/background/stops".to_string()),
                ("invalid_animation", "/output/background/angle".to_string()),
            ]
        );
    }

    #[test]
    fn text_fades_and_animation_resolve_and_are_validated() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "title", "text": {"content": "Hello"}, "start": 0, "duration": 2, "fade_in": 0.5, "fade_out": 1,
                     "opacity": [{"t": 0, "v": 0.5, "ease": "hold"}, {"t": 2, "v": 1}],
                     "position": [{"t": 0, "v": [0, 0]}, {"t": 1, "v": [1, 0.5]}]}]}]"#,
        )
        .unwrap();
        let title = &timeline.tracks[0].clips[0];
        assert!(title.shows_picture() && !title.plays_audio() && !title.is_steady());
        assert_eq!((title.fade_in, title.fade_out), (15, 30));
        assert_eq!(title.position.at(0.5), Some([0.5, 0.25]));
        // Mid-clip no fade is active and the held opacity key applies.
        assert_eq!(title.opacity_at(20, timeline.fps), 0.5);
        // The first frame of the fade-in is sampled at its middle.
        assert!((title.opacity_at(0, timeline.fps) - 0.5 * 0.5 / 15.0).abs() < 1e-9);
        assert_eq!(title.fade(59.5), 0.5 / 30.0);

        let found = codes(check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "both", "asset": "a", "text": {"content": "x"}, "start": 0, "duration": 1},
                    {"id": "keys", "asset": "a", "start": 1, "duration": 1, "opacity": [{"t": 1, "v": 1}, {"t": 0, "v": 2}], "scale": []},
                    {"id": "fades", "asset": "a", "start": 2, "duration": 1, "fade_in": 0.8, "fade_out": 0.8},
                    {"id": "blank", "text": {"content": " ", "size": 0}, "start": 3, "duration": 1}]},
                {"id": "m", "kind": "audio", "clips": [{"id": "words", "text": {"content": "x"}, "start": 0, "duration": 1}]}]"#,
        ));
        assert_eq!(
            found,
            [
                ("invalid_clip", "/tracks/0/clips/0".to_string()),
                ("invalid_animation", "/tracks/0/clips/1/opacity".to_string()),
                ("invalid_animation", "/tracks/0/clips/1/scale".to_string()),
                ("invalid_time", "/tracks/0/clips/2/fade_out".to_string()),
                (
                    "invalid_value",
                    "/tracks/0/clips/3/text/content".to_string()
                ),
                ("invalid_value", "/tracks/0/clips/3/text/size".to_string()),
                ("missing_stream", "/tracks/1/clips/0/text".to_string()),
            ]
        );
    }

    #[test]
    fn rotation_shadow_and_outline_are_validated() {
        let timeline = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "tilted", "asset": "a", "start": 0, "duration": 1, "rotation": -8,
                     "shadow": {"color": "#102030", "blur": 0}},
                    {"id": "spin", "shape": {"size": [0.2, 0.2], "outline": 0.01}, "start": 1, "duration": 1,
                     "rotation": [{"t": 0, "v": 0}, {"t": 1, "v": 360}]}]}]"##,
        )
        .unwrap();
        let (tilted, spin) = (&timeline.tracks[0].clips[0], &timeline.tracks[0].clips[1]);
        assert_eq!(tilted.rotation, Animated::Fixed(-8.0));
        let shadow = tilted.shadow.as_ref().unwrap();
        assert_eq!(
            (shadow.opacity, shadow.offset, shadow.blur),
            (0.5, [0.0, 0.01], 0.0),
            "defaults fill in what is left out"
        );
        assert!(tilted.is_steady() && !spin.is_steady());
        assert_eq!(spin.rotation.at(0.5), Some(180.0));

        let found = codes(check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "keys", "asset": "a", "start": 0, "duration": 1, "rotation": [{"t": 1, "v": 0}, {"t": 0, "v": 9}]},
                    {"id": "dark", "asset": "a", "start": 1, "duration": 1, "shadow": {"opacity": 2, "offset": [0, 3], "blur": -1}},
                    {"id": "line", "shape": {"size": [0.5, 0.5], "outline": 1.5}, "start": 2, "duration": 1}]}]"#,
        ));
        assert_eq!(
            found,
            [
                (
                    "invalid_animation",
                    "/tracks/0/clips/0/rotation".to_string()
                ),
                (
                    "invalid_value",
                    "/tracks/0/clips/1/shadow/opacity".to_string()
                ),
                (
                    "invalid_value",
                    "/tracks/0/clips/1/shadow/offset".to_string()
                ),
                ("invalid_value", "/tracks/0/clips/1/shadow/blur".to_string()),
                (
                    "invalid_value",
                    "/tracks/0/clips/2/shape/outline".to_string()
                ),
            ]
        );
        assert!(
            serde_json::from_str::<Project>(
                r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "shadow": {"spread": 1}}]}]}"#
            )
            .is_err(),
            "unknown shadow fields are rejected"
        );
    }

    #[test]
    fn grade_and_effects_resolve_and_are_validated() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "graded", "asset": "a", "start": 0, "duration": 1,
                     "grade": {"saturation": 0, "temperature": 0.3}, "effects": {"blur": 0.02}},
                    {"id": "fading", "shape": {"size": [1, 1]}, "start": 1, "duration": 1,
                     "grade": {"saturation": [{"t": 0, "v": 1}, {"t": 1, "v": 0}]}}]}]"#,
        )
        .unwrap();
        let (graded, fading) = (&timeline.tracks[0].clips[0], &timeline.tracks[0].clips[1]);
        assert_eq!(graded.grade.saturation, Animated::Fixed(0.0));
        assert_eq!(
            graded.grade.contrast,
            Animated::Fixed(1.0),
            "defaults fill in"
        );
        assert!(!graded.grade.is_neutral() && !graded.effects.is_neutral());
        assert!(graded.is_steady() && !fading.is_steady());
        assert_eq!(fading.grade.saturation.at(0.25), Some(0.75));

        let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "asset": "a", "start": 0, "duration": 1,
                     "grade": {"gamma": 0, "saturation": 5, "hue": 400},
                     "effects": {"vignette": -1, "blur": [{"t": 1, "v": 0}, {"t": 0, "v": 0.1}]}}]}]"#,
        )
        .unwrap_err();
        let found: Vec<(&str, &str)> = issues
            .iter()
            .map(|issue| (issue.code, issue.path.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("invalid_value", "/tracks/0/clips/0/grade/gamma"),
                ("invalid_value", "/tracks/0/clips/0/grade/saturation"),
                ("invalid_value", "/tracks/0/clips/0/effects/vignette"),
                ("invalid_animation", "/tracks/0/clips/0/effects/blur"),
            ],
            "any number of degrees turns the hue"
        );
        assert_eq!(
            issues[1].message,
            "clip c: grade saturation must be between 0 and 4"
        );
        assert!(
            serde_json::from_str::<Project>(
                r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "grade": {"exposure": 1}}]}]}"#
            )
            .is_err(),
            "unknown grade fields are rejected"
        );
    }

    #[test]
    fn luts_are_read_at_resolve_and_curves_are_validated() {
        let dir = std::env::temp_dir().join(format!("dukcut-core-lut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.cube");
        std::fs::write(&good, "LUT_1D_SIZE 2\n1 1 1\n0 0 0\n").unwrap();
        let bad = dir.join("bad.cube");
        std::fs::write(&bad, "LUT_3D_SIZE 2\n0 0 0\n").unwrap();
        let clip = |id: &str, start: u32, grade: &str| {
            format!(
                r#"{{"id": "{id}", "shape": {{"size": [1, 1]}}, "start": {start}, "duration": 1, "grade": {grade}}}"#
            )
        };
        let tracks = |clips: &[String]| {
            format!(
                r#"[{{"id": "v", "kind": "video", "clips": [{}]}}]"#,
                clips.join(",")
            )
        };
        let timeline = check(&tracks(&[
            clip("a", 0, &format!(r#"{{"lut": {{"path": {:?}, "intensity": [{{"t": 0, "v": 0}}, {{"t": 1, "v": 1}}]}}}}"#, good)),
            clip("b", 1, &format!(r#"{{"lut": {{"path": {:?}, "intensity": 0}}, "curves": {{"master": [[0, 0], [1, 1]]}}}}"#, good)),
            clip("c", 2, r#"{"curves": {"r": [[0, 0.1], [0.5, 0.7], [1, 1]]}}"#),
        ]))
        .unwrap();
        let clips = &timeline.tracks[0].clips;
        let cube = clips[0].lut.as_ref().unwrap();
        assert!(!cube.three_d && cube.size == 2);
        assert!(
            Arc::ptr_eq(cube, clips[1].lut.as_ref().unwrap()),
            "read once"
        );
        assert!(!clips[0].grade.is_neutral() && !clips[0].grade.is_fixed());
        assert!(!clips[0].is_steady());
        assert!(
            clips[1].grade.is_neutral(),
            "intensity 0 and identity curves"
        );
        assert!(!clips[2].grade.is_neutral() && clips[2].is_steady());

        let issues = check(&tracks(&[
            clip("a", 0, r#"{"lut": {"path": "missing.cube"}}"#),
            clip("b", 1, &format!(r#"{{"lut": {{"path": {:?}, "intensity": 2}}}}"#, bad)),
            clip("c", 2, r#"{"curves": {"master": [[0, 0]], "r": [[0.5, 0], [0.2, 1]], "g": [[0, 0], [1, 1.5]]}}"#),
        ]))
        .unwrap_err();
        let found: Vec<(&str, &str)> = issues
            .iter()
            .map(|issue| (issue.code, issue.path.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("lut_unreadable", "/tracks/0/clips/0/grade/lut/path"),
                ("invalid_value", "/tracks/0/clips/1/grade/lut/intensity"),
                ("invalid_lut", "/tracks/0/clips/1/grade/lut/path"),
                ("invalid_value", "/tracks/0/clips/2/grade/curves/master"),
                ("invalid_value", "/tracks/0/clips/2/grade/curves/r"),
                ("invalid_value", "/tracks/0/clips/2/grade/curves/g"),
            ]
        );
        // Range checks read like every other grade value's; the rest say how to fix them.
        assert!(
            issues[1]
                .message
                .contains("grade lut intensity must be between 0 and 1")
        );
        assert!(
            issues
                .iter()
                .enumerate()
                .all(|(n, issue)| n == 1 || issue.hint.is_some())
        );
        assert!(
            issues[2].message.contains("has 1 entries"),
            "{}",
            issues[2].message
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn blends_keys_and_adjustments_resolve_and_are_validated() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "shot", "asset": "a", "start": 0, "duration": 2,
                     "chroma_key": {"tolerance": [{"t": 0, "v": 0.1}, {"t": 2, "v": 0.3}]}}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "glow", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "blend": "screen"},
                    {"id": "look", "adjustment": {}, "start": 1, "duration": 1, "grade": {"contrast": 1.2},
                     "mask": {"kind": "ellipse"}, "opacity": 0.5,
                     "transition": {"kind": "dissolve", "duration": 0.5}}]}]"#,
        )
        .unwrap();
        let (shot, glow, look) = (
            &timeline.tracks[0].clips[0],
            &timeline.tracks[1].clips[0],
            &timeline.tracks[1].clips[1],
        );
        let key = shot.chroma_key.as_ref().unwrap();
        assert_eq!(
            key.color,
            project::Color([0x00, 0xb1, 0x40]),
            "defaults fill in"
        );
        assert_eq!(key.spill, Animated::Fixed(0.5));
        assert!(!shot.is_steady(), "an animated key changes the picture");
        assert_eq!(glow.blend, BlendMode::Screen);
        assert!(glow.uses_backdrop() && !shot.uses_backdrop());
        assert!(look.is_adjustment() && look.uses_backdrop());
        assert!(!look.shows_picture() && look.changes_picture() && !look.plays_audio());
        assert_eq!(look.spare(timeline.fps), (None, None), "it never runs out");
        // It counts where the picture changes, though it shows none.
        assert!(timeline.edges(true).contains(&60));

        let issues = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "duration": 1,
                     "chroma_key": {"color": "#808080", "softness": 2, "spill": [{"t": 1, "v": 0}, {"t": 0, "v": 1}]}},
                    {"id": "b", "text": {"content": "Hi"}, "start": 1, "duration": 1, "chroma_key": {}},
                    {"id": "c", "adjustment": {}, "asset": "a", "start": 2, "duration": 1},
                    {"id": "d", "adjustment": {}, "start": 3, "duration": 1, "scale": 0.5, "crop": [0, 0, 0.5, 0.5],
                     "blend": "multiply", "shadow": {}},
                    {"id": "e", "shape": {"size": [1, 1]}, "start": 4, "duration": 1},
                    {"id": "f", "adjustment": {}, "start": 5, "duration": 1,
                     "transition": {"kind": "slide", "duration": 0.5}}]},
                {"id": "m", "kind": "audio", "clips": [
                    {"id": "g", "adjustment": {}, "start": 0, "duration": 1},
                    {"id": "h", "asset": "music", "start": 1, "duration": 1, "blend": "screen", "chroma_key": {}}]}]"##,
        )
        .unwrap_err();
        let found: Vec<(&str, &str)> = issues
            .iter()
            .map(|issue| (issue.code, issue.path.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("invalid_value", "/tracks/0/clips/0/chroma_key/softness"),
                ("invalid_animation", "/tracks/0/clips/0/chroma_key/spill"),
                ("invalid_value", "/tracks/0/clips/0/chroma_key/color"),
                ("invalid_value", "/tracks/0/clips/1/chroma_key"),
                ("invalid_clip", "/tracks/0/clips/2"),
                ("invalid_value", "/tracks/0/clips/3/crop"),
                ("invalid_value", "/tracks/0/clips/3/scale"),
                ("invalid_value", "/tracks/0/clips/3/shadow"),
                ("invalid_value", "/tracks/0/clips/3/blend"),
                ("missing_stream", "/tracks/1/clips/0/adjustment"),
            ],
            "like other picture settings, blend and chroma_key are ignored on an audio track"
        );
        assert!(issues.iter().skip(2).all(|issue| issue.hint.is_some()));
        assert_eq!(
            issues[3].message,
            "clip b: chroma_key applies only to clips that play an asset or a composition"
        );
        // Once the rest is fixed, the slide is what is wrong.
        let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "e", "shape": {"size": [1, 1]}, "start": 0, "duration": 1},
                    {"id": "f", "adjustment": {}, "start": 1, "duration": 1,
                     "transition": {"kind": "slide", "duration": 0.5}}]}]"#,
        )
        .unwrap_err();
        assert_eq!(
            (issues[0].code, issues[0].path.as_str()),
            ("invalid_value", "/tracks/0/clips/1/transition/kind")
        );
        assert!(
            serde_json::from_str::<Project>(
                r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "blend": "burn"}]}]}"#
            )
            .is_err(),
            "unknown blend modes are rejected"
        );
    }

    #[test]
    fn transcripts_are_read_at_resolve_for_every_asset_that_names_one() {
        let dir =
            std::env::temp_dir().join(format!("dukcut-core-transcript-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("good.json"),
            r#"{"version": 1, "segments": [{"start": 0, "end": 1, "text": "Hi", "words": [{"text": "Hi", "start": 0.1, "end": 0.4}]}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("bad.json"),
            r#"{"version": 1, "segments": [{"start": 2, "end": 1, "text": ""}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("other.json"), r#"{"text": "hello"}"#).unwrap();
        let project = |assets: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{{assets}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 1}}]}}]}}"#
            );
            let project: Project = serde_json::from_str(&json).unwrap();
            resolve(&project, &dir, &mut |_| Ok(media(10.0, true, true)))
        };
        let timeline = project(r#""a": {"path": "a.mp4", "transcript": "good.json"}"#).unwrap();
        let transcript = timeline.tracks[0].clips[0]
            .media()
            .unwrap()
            .transcript
            .as_ref()
            .unwrap();
        assert_eq!(transcript.words().next().unwrap().text, "Hi");

        let issues = project(
            r#""a": {"path": "a.mp4"}, "gone": {"path": "x.mp4", "transcript": "missing.json"},
               "bad": {"path": "x.mp4", "transcript": "bad.json"}, "other": {"path": "x.mp4", "transcript": "other.json"},
               "empty": {"path": "x.mp4", "transcript": " "}"#,
        )
        .unwrap_err();
        let found: Vec<(&str, &str)> = issues
            .iter()
            .map(|issue| (issue.code, issue.path.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("invalid_transcript", "/assets/bad/transcript"),
                ("transcript_unreadable", "/assets/empty/transcript"),
                ("transcript_unreadable", "/assets/gone/transcript"),
                ("invalid_transcript", "/assets/other/transcript"),
            ]
        );
        assert!(
            issues[0]
                .message
                .contains("segments/0: ends at 1 before it starts at 2")
        );
        assert!(issues[3].hint.as_deref().unwrap().contains("--import"));
    }

    #[test]
    fn hints_say_how_to_fix_an_overrun() {
        let issues = check(r#"[{"id": "v1", "kind": "video", "clips": [{"id": "c1", "asset": "a", "start": 0, "in": 8, "duration": 5}]}]"#)
            .unwrap_err();
        assert_eq!(
            issues[0].message,
            "clip c1 reads asset a up to 13.000s but it lasts 10.000s"
        );
        assert_eq!(
            issues[0].hint.as_deref(),
            Some("set duration to at most 2.000")
        );
    }

    #[test]
    fn speed_scales_the_source_a_clip_reads() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "fast", "asset": "a", "start": 0, "in": 1, "duration": 4, "speed": 2},
                    {"id": "slow", "asset": "a", "start": 4, "in": 1, "duration": 2, "speed": 0.5, "pitch": "shift"},
                    {"id": "odd", "asset": "a", "start": 6, "in": 0, "duration": 2, "speed": 1.5},
                    {"id": "hold", "asset": "a", "start": 8, "in": 9.5, "duration": 30, "speed": 0}]}]"#,
        )
        .unwrap();
        let fps = timeline.fps;
        let [fast, slow, odd, hold] = &timeline.tracks[0].clips[..] else {
            panic!()
        };
        // Output frame n shows source time in + n / fps × speed.
        assert_eq!(fast.source_time(0, fps), Time::from_secs_f64(1.0));
        assert_eq!(fast.source_time(15, fps), Time::from_secs_f64(2.0));
        assert_eq!(slow.source_time(120 + 3, fps), Time::from_secs_f64(1.05));
        assert_eq!(slow.pitch, Pitch::Shift);
        assert_eq!(
            odd.source_time(180 + 3, fps),
            fps.frame_time(4) + Time(fps.frame_time(1).0 / 2)
        );
        assert_eq!(hold.source_time(500, fps), Time::from_secs_f64(9.5));
        assert!(
            fast.plays_audio() && !hold.plays_audio(),
            "a freeze frame is silent"
        );
        assert!(hold.is_frozen() && fast.is_sped() && !fast.is_frozen());

        let found = codes(check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "over", "asset": "a", "start": 0, "in": 2, "duration": 5, "speed": 2},
                    {"id": "neg", "asset": "a", "start": 5, "duration": 1, "speed": -0.05},
                    {"id": "tiny", "asset": "a", "start": 6, "duration": 1, "speed": 0.05},
                    {"id": "words", "text": {"content": "x"}, "start": 7, "duration": 1, "speed": 2},
                    {"id": "ok", "asset": "a", "start": 8, "in": 2, "duration": 4, "speed": 2}]}]"#,
        ));
        assert_eq!(
            found,
            [
                ("source_overrun", "/tracks/0/clips/0/duration".to_string()),
                ("invalid_value", "/tracks/0/clips/1/speed".to_string()),
                ("invalid_value", "/tracks/0/clips/2/speed".to_string()),
                ("invalid_value", "/tracks/0/clips/3/speed".to_string()),
            ]
        );
        let issues = check(r#"[{"id": "v1", "kind": "video", "clips": [{"id": "c1", "asset": "a", "start": 0, "in": 2, "duration": 5, "speed": 2}]}]"#)
            .unwrap_err();
        assert_eq!(
            issues[0].message,
            "clip c1 reads asset a up to 12.000s at speed 2 but it lasts 10.000s"
        );
        assert_eq!(
            issues[0].hint.as_deref(),
            Some("set duration to at most 4.000, or speed to at most 1.600")
        );
    }

    #[test]
    fn a_reversed_clip_plays_the_same_stretch_of_source_from_its_end() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "back", "asset": "a", "start": 0, "in": 1, "duration": 2, "speed": -1},
                    {"id": "fast", "asset": "a", "start": 2, "in": 1, "duration": 2, "speed": -2},
                    {"id": "ramp", "asset": "a", "start": 4, "in": 1, "duration": 2,
                     "speed": [{"t": 0, "v": -1}, {"t": 2, "v": -3}]}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "ahead", "asset": "a", "start": 0, "in": 1, "duration": 2, "speed": 1},
                    {"id": "fast_ahead", "asset": "a", "start": 2, "in": 1, "duration": 2, "speed": 2}]}]"#,
        )
        .unwrap();
        let fps = timeline.fps;
        let [back, fast, ramp] = &timeline.tracks[0].clips[..] else {
            panic!()
        };
        let [ahead, fast_ahead] = &timeline.tracks[1].clips[..] else {
            panic!()
        };
        assert!(back.reversed() && fast.reversed() && ramp.reversed() && !ahead.reversed());
        // Flipping the sign shows the same frames in reverse order.
        for n in 0..60 {
            assert_eq!(back.source_time(n, fps), ahead.source_time(59 - n, fps));
            assert_eq!(
                fast.source_time(60 + n, fps),
                fast_ahead.source_time(60 + 59 - n, fps)
            );
        }
        // 1 to 3 s from 3 s down: the last frame shows the one at `in`.
        assert_eq!(back.source_time(0, fps), fps.frame_time(89));
        assert_eq!(back.source_time(59, fps), Time::from_secs_f64(1.0));
        assert_eq!(fast.source_time(60, fps), fps.frame_time(148));
        // The ramp plays 1 + 2 = 4 s of source in 2 s: 1 to 5 s, from the top.
        assert_eq!(
            ramp.source_span(Time::from_secs_f64(2.0)),
            Time::from_secs_f64(4.0)
        );
        assert_eq!(
            ramp.source_position(Time::ZERO, fps),
            Time::from_secs_f64(5.0)
        );
        // After 1 s it has played 1.5 s; frame n shows where it is at its end.
        assert_eq!(
            ramp.source_position(Time::from_secs_f64(1.0), fps),
            Time::from_secs_f64(3.5)
        );
        assert_eq!(ramp.source_time(120 + 29, fps), Time::from_secs_f64(3.5));
        assert_eq!(ramp.source_time(120 + 59, fps), Time::from_secs_f64(1.0));
        // Before its start it plays on above its stretch, after its end
        // below `in`: 5 s above and 1 s below at speed 2, 2.5 s and 0.5 s.
        assert_eq!(back.source_time(-1, fps), fps.frame_time(90));
        assert_eq!(fast.spare(fps), (Some(2.5), Some(0.5)));
        assert_eq!(back.spare(fps), (Some(7.0), Some(1.0)));
        assert_eq!(ahead.spare(fps), (Some(1.0), Some(7.0)));
        // The ramp starts at 1× and ends at 3×.
        let (start, end) = ramp.spare(fps);
        assert!((start.unwrap() - 5.0).abs() < 1e-6 && (end.unwrap() - 1.0 / 3.0).abs() < 1e-6);

        // `describe` names the stretch, the way it plays it and its handles.
        let text = crate::describe::clip(&timeline, "fast").unwrap();
        assert!(
            text.contains(
                "source    a 1.000-5.000 of 10.000s, played backwards from 5.000 to 1.000\n\
                 handles   5.000s after it at the clip's start, 1.000s before it at its end; \
                 at speed -2 that is 2.500s and 0.500s of timeline\n"
            ),
            "{text}"
        );
        let overview = crate::describe::overview(&timeline, None);
        assert!(
            overview.contains("back  0.000-2.000  a 3.000-1.000 reversed speed -1"),
            "{overview}"
        );

        // Backwards, too, it cannot read past the asset's end.
        let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "asset": "a", "start": 0, "in": 2, "duration": 5, "speed": -2}]}]"#,
        )
        .unwrap_err();
        assert_eq!(issues[0].code, "source_overrun");
        assert_eq!(
            issues[0].message,
            "clip c1 plays asset a backwards from 12.000s at speed -2 but it lasts 10.000s"
        );
        assert_eq!(
            issues[0].hint.as_deref(),
            Some("set duration to at most 4.000, or speed to at least -1.600")
        );
        // Speeds between -0.1 and 0.1, and ramps that change direction.
        let found = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "slow", "asset": "a", "start": 0, "duration": 1, "speed": -0.05},
                    {"id": "turn", "asset": "a", "start": 1, "duration": 1,
                     "speed": [{"t": 0, "v": 1}, {"t": 1, "v": -1}]},
                    {"id": "ok", "asset": "a", "start": 2, "in": 5, "duration": 1,
                     "speed": [{"t": 0, "v": -0.1}, {"t": 1, "v": -10}]}]}]"#,
        )
        .unwrap_err();
        let found: Vec<_> = found
            .iter()
            .map(|issue| (issue.path.as_str(), issue.message.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "/tracks/0/clips/0/speed",
                    "clip slow: speed is -0.05, must be 0 (a freeze frame), between 0.1 and 10, or between -10 and -0.1 (backwards)"
                ),
                (
                    "/tracks/0/clips/1/speed",
                    "clip turn: a speed ramp cannot change direction: its keyframes must all be between 0.1 and 10 or all between -10 and -0.1"
                )
            ]
        );
        // A composition still plays at its own pace, either way.
        let found = codes(check_with(
            r#"{"card": {"tracks": [{"id": "inner", "kind": "video", "clips": [
                    {"id": "x", "asset": "a", "start": 0, "duration": 2}]}]}}"#,
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "start": 0, "duration": 2, "speed": -1}]}]"#,
        ));
        assert_eq!(
            found,
            [("invalid_value", "/tracks/0/clips/0/speed".to_string())]
        );
    }

    #[test]
    fn describe_lists_keys_and_their_eases() {
        let timeline = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "card", "shape": {"size": [0.2, 0.2], "color": [{"t": 0, "v": "#ff0000", "ease": "hold"}, {"t": 1, "v": "#00ff00"}]},
                     "start": 0, "duration": 2,
                     "position": [{"t": 0, "v": [-1.2, 0], "ease": "out_back"}, {"t": 0.8, "v": [0, 0], "ease": [0.2, 0.8, 0.2, 1]}, {"t": 1.5, "v": [0.1, 0]}],
                     "scale": [{"t": 0, "v": 0.01, "ease": {"kind": "spring"}}, {"t": 0.6, "v": 1, "ease": {"kind": "steps", "count": 3}}],
                     "opacity": [{"t": 0, "v": 0}, {"t": 0.3, "v": 1}]}]}]"##,
        )
        .unwrap();
        let text = crate::describe::clip(&timeline, "card").unwrap();
        let keys: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("keys"))
            .collect();
        assert_eq!(
            keys,
            [
                "keys      scale 0s 0.01 spring(0.3), 0.6s 1",
                "keys      position 0s -1.2,0 out_back, 0.8s 0,0 bezier(0.2,0.8,0.2,1), 1.5s 0.1,0",
                "keys      opacity 0s 0, 0.3s 1",
                "keys      color 0s #ff0000 hold, 1s #00ff00",
            ],
            "{text}"
        );
    }

    #[test]
    fn speed_ramps_take_only_eases_that_stay_between_their_keys() {
        let ramp = |ease: &str| {
            check(&format!(
                r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "r", "asset": "a", "start": 0, "duration": 2,
                     "speed": [{{"t": 0, "v": 0.2, "ease": {ease}}}, {{"t": 2, "v": 2}}]}}]}}]"#
            ))
        };
        for fine in [
            r#""out_bounce""#,
            r#""in_out_expo""#,
            "[0.2, 0.8, 0.2, 1]",
            r#"{"kind": "spring", "bounce": 0}"#,
            r#"{"kind": "steps", "count": 3}"#,
        ] {
            assert!(ramp(fine).is_ok(), "{fine}");
        }
        for overshooting in [
            r#""out_back""#,
            r#""in_elastic""#,
            "[0.3, -0.5, 0.7, 1]",
            r#"{"kind": "spring"}"#,
        ] {
            let issues = ramp(overshooting).unwrap_err();
            assert_eq!(issues.len(), 1, "{overshooting}");
            assert_eq!(issues[0].code, "invalid_value");
            assert_eq!(issues[0].path, "/tracks/0/clips/0/speed");
            assert!(
                issues[0]
                    .message
                    .contains("must stay between its keyframes")
            );
            assert!(issues[0].hint.as_deref().unwrap().contains("in_out_cubic"));
        }
        // Elsewhere they overshoot freely, and a bad ease says what is wrong.
        let found = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "s", "asset": "a", "start": 0, "duration": 2,
                     "opacity": [{"t": 0, "v": 0, "ease": "out_elastic"}, {"t": 1, "v": 1}],
                     "scale": [{"t": 0, "v": 0.1, "ease": [1.5, 0, 0.5, 1]}, {"t": 1, "v": 1}]}]}]"#,
        )
        .unwrap_err();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].code, "invalid_animation");
        assert_eq!(found[0].path, "/tracks/0/clips/0/scale");
        assert!(
            found[0].message.contains("x1 or x2 is outside 0 to 1"),
            "{}",
            found[0].message
        );
    }

    #[test]
    fn a_frame_spans_the_source_up_to_the_next_one_whichever_way_the_clip_plays() {
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "plain", "asset": "a", "start": 0, "in": 1, "duration": 1, "frames": "blend"},
                    {"id": "slow", "asset": "a", "start": 1, "in": 1, "duration": 1, "speed": 0.25, "frames": "blend"},
                    {"id": "back", "asset": "a", "start": 2, "in": 1, "duration": 1, "speed": -2, "frames": "blend"},
                    {"id": "ramp", "asset": "a", "start": 3, "in": 1, "duration": 2, "frames": "blend",
                     "speed": [{"t": 0, "v": 1}, {"t": 2, "v": 3}]},
                    {"id": "hold", "asset": "a", "start": 5, "in": 1, "duration": 1, "speed": 0, "frames": "blend"},
                    {"id": "near", "asset": "a", "start": 6, "in": 1, "duration": 1}]}]"#,
        )
        .unwrap();
        let fps = timeline.fps;
        let [plain, slow, back, ramp, hold, near] = &timeline.tracks[0].clips[..] else {
            panic!()
        };
        let frame = fps.frame_time(1);
        // At speed 1 a frame spans one frame of source from what it shows.
        assert_eq!(
            plain.source_frame_span(3, fps),
            (plain.source_time(3, fps), plain.source_time(4, fps))
        );
        assert_eq!(
            plain.source_frame_span(3, fps).1 - plain.source_frame_span(3, fps).0,
            frame
        );
        // A quarter of one at 0.25.
        let (from, to) = slow.source_frame_span(60 + 5, fps);
        assert_eq!(from, slow.source_time(60 + 5, fps));
        assert_eq!(to - from, Time(frame.0 / 4));
        // Backwards, it starts at what the frame shows and reaches up to
        // what the frame before it shows: two frames of source at -2.
        let (from, to) = back.source_frame_span(120 + 7, fps);
        assert_eq!(from, back.source_time(120 + 7, fps));
        assert_eq!(to, back.source_time(120 + 6, fps));
        assert_eq!(to - from, Time(frame.0 * 2));
        // Along a ramp, the speeds added up over the frame: nearly 3 by
        // its last frame.
        let (from, to) = ramp.source_frame_span(180 + 59, fps);
        assert_eq!(
            (from, to),
            (ramp.source_time(239, fps), ramp.source_time(240, fps))
        );
        assert!(to - from > Time(frame.0 * 29 / 10) && to - from <= Time(frame.0 * 3));
        // A freeze frame spans nothing, and blends nothing.
        let (from, to) = hold.source_frame_span(300 + 9, fps);
        assert_eq!(from, to);
        assert!(!hold.blends_frames() && !near.blends_frames());
        assert!(plain.blends_frames() && slow.blends_frames() && back.blends_frames());
        assert_eq!(near.frames, Frames::Nearest);

        // Only clips that play an asset have source frames to blend.
        let found = codes(check_with(
            r#"{"card": {"tracks": [{"id": "inner", "kind": "video", "clips": [
                    {"id": "x", "asset": "a", "start": 0, "duration": 2}]}]}}"#,
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "start": 0, "duration": 2, "frames": "blend"},
                    {"id": "t", "text": {"content": "x"}, "start": 2, "duration": 1, "frames": "blend"},
                    {"id": "n", "asset": "a", "start": 3, "duration": 1, "frames": "nearest"}]},
                {"id": "fx", "kind": "video", "clips": [
                    {"id": "adj", "adjustment": {}, "start": 0, "duration": 1, "frames": "blend"}]}]"#,
        ));
        assert_eq!(
            found,
            [
                ("invalid_value", "/tracks/0/clips/0/frames".to_string()),
                ("invalid_value", "/tracks/0/clips/1/frames".to_string()),
                ("invalid_value", "/tracks/1/clips/0/frames".to_string()),
            ]
        );
        let bad: Result<crate::Project, _> = crate::Project::parse(
            r#"{"version": 1, "output": {"width": 64, "height": 64, "fps": 30}, "assets": {},
                "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "c", "text": {"content": "x"}, "start": 0, "duration": 1, "frames": "smooth"}]}]}"#,
        );
        assert!(bad.is_err(), "an unknown way of making frames is rejected");

        // `describe` shows it.
        let overview = crate::describe::overview(&timeline, None);
        assert!(
            overview.contains("slow  1.000-2.000  a 1.000-1.250 speed 0.25 frames blend"),
            "{overview}"
        );
    }

    #[test]
    fn a_transition_needs_source_on_the_side_a_reversed_clip_plays_into() {
        // 0.4 s is 12 frames: 6 each side of the cut.
        let messages = |b: &str, c: &str| -> Vec<String> {
            check(&format!(
                r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2}},
                    {{"id": "b", "asset": "a", "start": 2, "duration": 2, "speed": -1, {b},
                      "transition": {{"kind": "dissolve", "duration": 0.4}}}},
                    {{"id": "c", "asset": "a", "start": 4, "in": 5, "duration": 1, {c}
                      "transition": {{"kind": "dissolve", "duration": 0.4}}}}]}}]"#
            ))
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|issue| issue.message)
            .collect()
        };
        // 3 to 5 s backwards: 5 s above it and 3 s below.
        assert!(messages(r#""in": 3"#, "").is_empty());
        // Ending at 10 s, it has nothing above to come in with; starting
        // at 0 s, nothing below to go out with.
        assert_eq!(
            messages(r#""in": 8"#, ""),
            [
                "the dissolve into clip b needs 0.200s of its source above the stretch it plays backwards, which has 0.000s"
            ]
        );
        assert_eq!(
            messages(r#""in": 0"#, ""),
            [
                "the dissolve out of clip b needs 0.200s of its source below its in, as it plays backwards, which has 0.000s"
            ]
        );
    }

    #[test]
    fn a_transition_is_centred_on_the_cut_and_plays_both_clips() {
        // 0.5 s is 15 frames: 7 before the cut, 8 after.
        let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2},
                    {"id": "b", "asset": "a", "start": 2, "in": 5, "duration": 2, "transition": {"kind": "dissolve", "duration": 0.5}},
                    {"id": "c", "text": {"content": "x"}, "start": 4, "duration": 1, "transition": {"kind": "wipe", "duration": 0.2, "direction": "up"}}]}]"#,
        )
        .unwrap();
        let track = &timeline.tracks[0];
        let [a, b, c] = &track.clips[..] else {
            panic!()
        };
        let entering = b.transition.as_ref().unwrap();
        assert_eq!((entering.before, entering.after), (7, 8));
        assert_eq!(
            (a.shown(), b.shown(), c.shown()),
            (0..68, 53..123, 117..150)
        );
        assert!(matches!(track.playing(52), Some(Playing::Clip(0, _))));
        let Some(Playing::Transition { from, to, step, .. }) = track.playing(53) else {
            panic!()
        };
        assert_eq!((from.1.id.as_str(), to.1.id.as_str(), step), ("a", "b", 0));
        let Some(Playing::Transition { step, .. }) = track.playing(67) else {
            panic!()
        };
        assert_eq!(step, 14);
        assert!(matches!(track.playing(68), Some(Playing::Clip(1, _))));
        assert_eq!(
            entering.progress(7),
            0.5,
            "the middle frame of an odd length"
        );
        // The outgoing clip plays on past its end, the incoming one starts early.
        assert_eq!(
            a.source_time(66, timeline.fps),
            Time::from_secs_f64(1.0) + timeline.fps.frame_time(66)
        );
        assert_eq!(
            b.source_time(53, timeline.fps),
            Time::from_secs_f64(5.0) - timeline.fps.frame_time(7)
        );
    }

    #[test]
    fn transitions_are_validated_with_what_to_do_about_them() {
        let found = codes(check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 0.1, "duration": 2},
                    {"id": "b", "asset": "a", "start": 2, "in": 0.1, "duration": 2, "fade_in": 0.2, "transition": {"kind": "dissolve", "duration": 1}},
                    {"id": "c", "asset": "a", "start": 4.5, "in": 3, "duration": 1, "transition": {"kind": "dip", "duration": 0.5}},
                    {"id": "d", "asset": "a", "start": 5.5, "in": 3, "duration": 0.2, "transition": {"kind": "push", "duration": 1}},
                    {"id": "e", "asset": "a", "start": 5.7, "in": 3, "duration": 1, "transition": {"kind": "slide", "duration": 0}}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "f", "asset": "a", "start": 0, "in": 6, "duration": 3, "fade_out": 1},
                    {"id": "g", "shape": {"size": [1, 1]}, "start": 3, "duration": 1, "transition": {"kind": "dissolve", "duration": 0.4}}]}]"#,
        ));
        assert_eq!(
            found,
            [
                (
                    "transition_and_fade",
                    "/tracks/0/clips/1/fade_in".to_string()
                ),
                (
                    "transition_handles",
                    "/tracks/0/clips/1/transition/duration".to_string()
                ),
                (
                    "transition_without_previous",
                    "/tracks/0/clips/2/transition".to_string()
                ),
                (
                    "transition_too_long",
                    "/tracks/0/clips/3/transition/duration".to_string()
                ),
                (
                    "invalid_value",
                    "/tracks/0/clips/4/transition/duration".to_string()
                ),
                (
                    "transition_and_fade",
                    "/tracks/1/clips/0/fade_out".to_string()
                ),
            ]
        );

        // Missing spare source is measured, with the edit that makes room.
        let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 8, "duration": 1.8},
                    {"id": "b", "asset": "a", "start": 1.8, "in": 0.2, "duration": 2, "transition": {"kind": "dissolve", "duration": 1}}]}]"#,
        )
        .unwrap_err();
        assert_eq!(
            issues[0].message,
            "the dissolve into clip b needs 0.500s of its source before its in, which has 0.200s"
        );
        assert_eq!(
            issues[0].hint.as_deref(),
            Some(
                r#"trim 0.300s off its head, keeping it in place: {"op": "trim", "clip": "b", "head": 0.300, "ripple": true}, or make the dissolve at most 0.400s"#
            )
        );
        assert_eq!(
            issues[1].message,
            "the dissolve out of clip a needs 0.500s of its source after its end, which has 0.200s"
        );
        // At speed 2 the same source lasts half as long on the timeline.
        let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "duration": 1},
                    {"id": "b", "asset": "a", "start": 1, "in": 0.6, "duration": 1, "speed": 2, "transition": {"kind": "dissolve", "duration": 1}}]}]"#,
        )
        .unwrap_err();
        assert_eq!(
            issues
                .iter()
                .map(|i| i.message.as_str())
                .collect::<Vec<_>>(),
            ["the dissolve into clip b needs 0.500s of its source before its in, which has 0.300s"]
        );
        // A freeze frame, a still, text and shapes never run out.
        check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 9.9, "duration": 1, "speed": 0},
                    {"id": "b", "shape": {"size": [1, 1]}, "start": 1, "duration": 1, "transition": {"kind": "dissolve", "duration": 1}}]}]"#,
        )
        .unwrap();
    }

    /// Like `check`, with extra output fields.
    fn check_output(output: &str, tracks: &str) -> Result<Timeline, Vec<Issue>> {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 1920, "height": 1080, "fps": 30{output}}},
                "assets": {{"music": {{"path": "music.mp3"}}}}, "tracks": {tracks}}}"#
        );
        let project: Project = serde_json::from_str(&json).unwrap();
        resolve(&project, Path::new("/proj"), &mut |_| {
            Ok(media(60.0, false, true))
        })
    }

    #[test]
    fn ducking_limiter_and_loudness_resolve_and_are_validated() {
        let song = r#"[{"id": "song", "asset": "music", "start": 0, "duration": 5}]"#;
        let timeline = check_output(
            r#", "loudness": -14"#,
            &format!(
                r#"[{{"id": "voice", "kind": "audio", "clips": []}},
                    {{"id": "m", "kind": "audio", "duck": {{"under": ["voice"], "amount_db": -9}}, "clips": {song}}}]"#
            ),
        )
        .unwrap();
        assert_eq!(timeline.loudness, Some(-14.0));
        assert_eq!(
            timeline.limiter,
            Some(project::Limiter::default()),
            "a loudness target brings the limiter with it"
        );
        let duck = timeline.tracks[1].duck.as_ref().unwrap();
        assert_eq!(
            (
                duck.under.as_slice(),
                duck.amount_db,
                duck.attack,
                duck.hold,
                duck.release
            ),
            (&[0][..], -9.0, 0.1, 0.25, 0.5)
        );
        assert!(timeline.tracks[0].duck.is_none());
        assert_eq!(
            check_output(
                "",
                &format!(r#"[{{"id": "m", "kind": "audio", "clips": {song}}}]"#)
            )
            .unwrap()
            .limiter,
            None
        );

        let issues = check_output(
            r#", "loudness": 3, "limiter": {"ceiling_db": 0.5, "release": 0}"#,
            &format!(
                r#"[{{"id": "m", "kind": "audio", "duck": {{"under": ["m", "nope"], "amount_db": 6, "attack": -1, "threshold_db": 5}}, "clips": {song}}},
                    {{"id": "n", "kind": "audio", "duck": {{"under": []}}, "clips": []}}]"#
            ),
        )
        .unwrap_err();
        let found: Vec<(&str, &str)> = issues
            .iter()
            .map(|issue| (issue.code, issue.path.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("invalid_value", "/output/limiter/ceiling_db"),
                ("invalid_value", "/output/limiter/release"),
                ("invalid_value", "/output/loudness"),
                ("duck_under_itself", "/tracks/0/duck/under/0"),
                ("unknown_track", "/tracks/0/duck/under/1"),
                ("invalid_value", "/tracks/0/duck/amount_db"),
                ("invalid_value", "/tracks/0/duck/threshold_db"),
                ("invalid_value", "/tracks/0/duck/attack"),
                ("invalid_value", "/tracks/1/duck/under"),
            ]
        );
        assert_eq!(issues[4].hint.as_deref(), Some("tracks: n"));
        assert_eq!(
            issues[5].hint.as_deref(),
            Some("ducking lowers the sound: use -6")
        );
    }

    #[test]
    fn sound_processing_resolves_and_is_validated() {
        let timeline = check_output(
            r#", "sample_rate": 44100"#,
            r#"[{"id": "m", "kind": "audio", "audio": {"highpass": 80, "compressor": {}},
                 "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 5,
                            "audio": {"channels": "left", "gate": {}, "eq": [{"freq": 3000, "gain_db": 2}],
                                      "pan": [{"t": 0, "v": -1}, {"t": 5, "v": 1}]}}]}]"#,
        )
        .unwrap();
        let (track, clip) = (&timeline.tracks[0], &timeline.tracks[0].clips[0]);
        assert_eq!(track.audio.highpass, Some(80.0));
        assert_eq!(track.audio.compressor, Some(project::Compressor::default()));
        assert_eq!(clip.audio.channels, project::Channels::Left);
        assert_eq!(clip.audio.gate, Some(project::Gate::default()));
        assert_eq!(clip.audio.eq[0].kind, project::EqKind::Peak);
        assert_eq!(clip.pan_at(75.0, timeline.fps), 0.0);
        assert!(!clip.is_steady(), "an animated pan");
        let text = crate::describe::overview(&timeline, None);
        assert!(
            text.contains("m audio highpass 80Hz compressor -20dB 3:1\n")
                && text.contains("channels left eq 1 band gate -50dB pan animated"),
            "{text}"
        );

        let issues = check_output(
            r#", "sample_rate": 44100"#,
            r#"[{"id": "m", "kind": "audio", "audio": {"highpass": 5000, "lowpass": 4000, "gate": {"range_db": 10}},
                 "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 5,
                            "audio": {"pan": 2, "lowpass": 30000,
                                      "eq": [{"kind": "high_shelf", "freq": 0, "gain_db": 40, "q": 0}],
                                      "gate": {"hold": -1},
                                      "compressor": {"ratio": 0.5, "threshold_db": 3, "release": 0, "knee_db": 30, "makeup_db": -1}}}]}]"#,
        )
        .unwrap_err();
        let found: Vec<(&str, &str)> = issues
            .iter()
            .map(|issue| (issue.code, issue.path.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("invalid_value", "/tracks/0/audio/gate/range_db"),
                ("invalid_value", "/tracks/0/audio/lowpass"),
                ("invalid_value", "/tracks/0/clips/0/audio/pan"),
                ("invalid_value", "/tracks/0/clips/0/audio/lowpass"),
                ("invalid_value", "/tracks/0/clips/0/audio/eq/0/freq"),
                ("invalid_value", "/tracks/0/clips/0/audio/eq/0/gain_db"),
                ("invalid_value", "/tracks/0/clips/0/audio/eq/0/q"),
                ("invalid_value", "/tracks/0/clips/0/audio/gate/hold"),
                (
                    "invalid_value",
                    "/tracks/0/clips/0/audio/compressor/threshold_db"
                ),
                ("invalid_value", "/tracks/0/clips/0/audio/compressor/ratio"),
                (
                    "invalid_value",
                    "/tracks/0/clips/0/audio/compressor/release"
                ),
                (
                    "invalid_value",
                    "/tracks/0/clips/0/audio/compressor/makeup_db"
                ),
                (
                    "invalid_value",
                    "/tracks/0/clips/0/audio/compressor/knee_db"
                ),
            ]
        );
        let lowpass = &issues[3];
        assert!(
            lowpass.message.contains("must be between 1 and 21609")
                && lowpass
                    .hint
                    .as_deref()
                    .is_some_and(|h| h.contains("22050 Hz")),
            "{lowpass:?}"
        );
        assert!(
            issues[1].message.contains("not above highpass"),
            "{:?}",
            issues[1]
        );
        // Unknown fields are typos, not settings.
        let json = r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
            "tracks": [{"id": "m", "kind": "audio", "audio": {"pan": 1}, "clips": []}]}"#;
        assert!(Project::parse(json).is_err(), "pan is for clips");
    }

    #[test]
    fn rejects_an_empty_project_and_unknown_fields() {
        assert_eq!(
            codes(check("[]")),
            [("empty_timeline", "/tracks".to_string())]
        );
        let error = serde_json::from_str::<Project>(
            r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30, "frames": 3}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("unknown field `frames`"), "{error}");
    }
}
