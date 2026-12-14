//! Turns a [`Project`](crate::project::Project) into a validated,
//! frame-aligned [`Timeline`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::Serialize;

use crate::caption::{Timing, WordsAt};
use crate::cube::Cube;
use crate::transcript::Transcript;

use crate::project::{
    self, Animated, BlendMode, ChromaKey, ClipAudio, Effects, Frames, Grade, LumaKey, Mask,
    MatteFrom, MotionBlur, Pitch, Shadow, Shake, Shape, Text, TrackAudio, Transition,
};
use crate::{Fit, FrameRate, Time, TrackKind};

mod crossing;
mod resolve;
pub mod rig;
#[cfg(test)]
mod tests;
mod validate;
pub mod variant;

pub use crossing::{AudioCut, crossfade_curve};
pub use resolve::resolve;
pub use validate::look_range;

/// A name as one step of a JSON pointer.
pub(crate) fn pointer(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// A problem in a project, addressed so an agent can fix it without guessing.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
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
#[derive(Clone)]
pub struct Timeline {
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub sample_rate: u32,
    /// R'G'B'.
    pub background: [u8; 3],
    /// A gradient shown instead of `background`.
    pub background_gradient: Option<project::Gradient>,
    /// The background is transparent: where nothing covers the canvas,
    /// outputs that hold transparency show nothing, others show
    /// `background` (black).
    pub transparent: bool,
    /// Total length in output frames.
    pub frames: i64,
    pub tracks: Vec<Track>,
    /// The limiter on the final mix; set whenever `loudness` is.
    pub limiter: Option<project::Limiter>,
    /// Integrated loudness to normalize the mix to, in LUFS.
    pub loudness: Option<f64>,
    /// How many channels the sound is delivered in. Always stereo on the
    /// timeline of a composition, whose sound plays in the project's mix.
    pub channels: project::AudioLayout,
    /// The project's compositions by id, each as it plays with its own
    /// params. Empty on the timeline of a composition.
    pub compositions: BTreeMap<String, Timeline>,
    /// Where the markers are on this timeline, in time order. They play no
    /// part in what is rendered.
    pub markers: Vec<crate::marker::Placed>,
    /// The project's (or composition's) note. No part in what is rendered.
    pub note: Option<String>,
    /// The project's `metadata`, written as tags of the rendered file; no
    /// part in its pictures or sound. `None` on the timeline of a
    /// composition.
    pub metadata: Option<project::Metadata>,
    /// The project's `check.ignore`. No part in what is rendered.
    pub check_ignore: Vec<String>,
    /// Ids of the project's assets that no clip plays, in id order. Empty
    /// on the timeline of a composition.
    pub unused_assets: Vec<String>,
    /// Ids of the project's styles that no text clip uses, in id order.
    /// Empty on the timeline of a composition.
    pub unused_styles: Vec<String>,
}

// Written out rather than derived so that the parts added later show only
// when they are set: the sound key is made of this text, and a project
// that does not use them keeps its key.
impl std::fmt::Debug for Timeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Timeline");
        out.field("width", &self.width)
            .field("height", &self.height)
            .field("fps", &self.fps)
            .field("sample_rate", &self.sample_rate)
            .field("background", &self.background)
            .field("background_gradient", &self.background_gradient)
            .field("transparent", &self.transparent)
            .field("frames", &self.frames)
            .field("tracks", &self.tracks)
            .field("limiter", &self.limiter)
            .field("loudness", &self.loudness);
        if self.channels != project::AudioLayout::Stereo {
            out.field("channels", &self.channels);
        }
        out.field("compositions", &self.compositions)
            .field("markers", &self.markers)
            .field("note", &self.note)
            .field("metadata", &self.metadata)
            .field("check_ignore", &self.check_ignore)
            .field("unused_assets", &self.unused_assets)
            .field("unused_styles", &self.unused_styles)
            .finish()
    }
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
                let inner_edges = nested.timeline.edges(pictures);
                if nested.looped && nested.timeline.frames > 0 {
                    let period = nested.timeline.frames;
                    let first_pass =
                        (shown.start - clip.start_frame + nested.first).div_euclid(period);
                    let last_pass =
                        (shown.end - 1 - clip.start_frame + nested.first).div_euclid(period);
                    for pass in first_pass..=last_pass {
                        let offset = clip.start_frame - nested.first + pass * period;
                        edges.extend(
                            inner_edges
                                .iter()
                                .map(|edge| edge + offset)
                                .filter(|edge| shown.contains(edge)),
                        );
                    }
                } else {
                    let offset = clip.start_frame - nested.first;
                    edges.extend(
                        inner_edges
                            .into_iter()
                            .map(|edge| edge + offset)
                            .filter(|edge| shown.contains(edge)),
                    );
                }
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
                    let inner = nested.timeline.caption_changes();
                    if nested.looped && nested.timeline.frames > 0 {
                        let period = nested.timeline.frames;
                        let first_pass =
                            (shown.start - clip.start_frame + nested.first).div_euclid(period);
                        let last_pass =
                            (shown.end - 1 - clip.start_frame + nested.first).div_euclid(period);
                        for pass in first_pass..=last_pass {
                            let offset = clip.start_frame - nested.first + pass * period;
                            frames.extend(
                                inner
                                    .iter()
                                    .map(|frame| frame + offset)
                                    .filter(|frame| shown.contains(frame)),
                            );
                        }
                    } else {
                        let offset = clip.start_frame - nested.first;
                        frames.extend(
                            inner
                                .into_iter()
                                .map(|frame| frame + offset)
                                .filter(|frame| shown.contains(frame)),
                        );
                    }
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
    /// Some clip's `matte`: its clips are drawn only as that matte, never
    /// by themselves. Their sound plays as usual.
    pub matte: bool,
}

/// A clip's track matte, with the track as an index into its timeline's
/// tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct Matte {
    pub track: usize,
    /// Id of that track.
    pub track_id: String,
    pub from: MatteFrom,
    pub invert: bool,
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
    pub scale: Animated<crate::project::Scale>,
    pub position: Animated<[f64; 2]>,
    /// Pivot point for `scale` and `rotation`, relative to the picture's
    /// center (`[-1, -1]` top-left, `[0, 0]` center, `[1, 1]` bottom-right).
    pub anchor: Animated<[f64; 2]>,
    pub opacity: Animated<f64>,
    /// Degrees clockwise about the picture's center.
    pub rotation: Animated<f64>,
    pub plane: Option<Box<crate::project::Plane>>,
    /// How its picture jitters; `None` when it never moves it.
    pub shake: Option<Shake>,
    /// How what moves during a frame is blurred: the clip's own or the
    /// project's. `None` on an audio track and where it never blurs.
    pub motion_blur: Option<MotionBlur>,
    /// The shape the picture is cut to.
    pub mask: Option<Mask>,
    pub shadow: Option<Shadow>,
    pub grade: Grade,
    /// The LUT `grade.lut` names, read from its file.
    pub lut: Option<Arc<Cube>>,
    pub effects: Effects,
    /// Makes a color of the picture transparent, before anything else.
    pub chroma_key: Option<ChromaKey>,
    /// Makes the dark or bright parts of the picture transparent, after
    /// the chroma key.
    pub luma_key: Option<LumaKey>,
    /// Shows the picture only where another track's picture says.
    pub matte: Option<Matte>,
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

/// Where a clip's picture is at one moment: its `scale`, `position`,
/// `anchor` and `rotation` there, with its shake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Horizontal and vertical size multipliers after `fit`; negative values
    /// flip across that axis.
    pub scale: [f64; 2],
    /// Center offset from the canvas center: `[1, 1]` is the bottom-right
    /// corner.
    pub position: [f64; 2],
    /// Pivot point relative to the picture's center (`[-1..1]` each axis).
    pub anchor: [f64; 2],
    /// Degrees clockwise.
    pub rotation: f64,
}

/// What a clip plays.
// Text is the largest by far, as it was before its words had fonts; a
// timeline holds few clips, so boxing it would buy little.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Source {
    Media(Media),
    Text {
        text: Text,
        /// The font to use; a system font when `None`.
        font: Option<Font>,
        /// The font of each of the text's `words`, by index: `None` for a
        /// word drawn with the text's font. Empty when none has its own.
        word_fonts: Vec<Option<Font>>,
    },
    Shape(Shape),
    Scene(Box<SceneSource>),
    /// Pictures of a sound: a waveform, bars or a level.
    Visualizer(Visualizer),
    Composition(Nested),
    /// Nothing of its own: the clip's grade and effects change what is
    /// drawn beneath it.
    Adjustment,
}

/// Loaded once by the engine. The key includes file contents, never the
/// location of a clip in the timeline or a dump of its texture pixels.
#[derive(Clone)]
pub struct SceneSource {
    pub environment: Option<Arc<EnvironmentMap>>,
    pub scene: Box<project::Scene>,
    pub resources: Vec<SceneResource>,
    pub path: String,
}
impl std::fmt::Debug for SceneSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("scene-v6")
            .field(&self.scene)
            .field(&self.environment.as_ref().map(|e| e.digest))
            .field(&self.resources.iter().map(|r| r.digest).collect::<Vec<_>>())
            .finish()
    }
}
#[derive(Clone, Default)]
pub struct SceneResource {
    pub parts: Vec<ScenePart>,
    pub digest: u64,
    pub paths: Vec<PathBuf>,
}
#[derive(Clone, Default)]
pub struct ScenePart {
    pub mesh: Option<Arc<project::Mesh>>,
    pub rig: Option<Arc<rig::Rig>>,
    pub texture: Option<Arc<Texture>>,
    pub pbr: Option<project::Material>,
    pub normal_map: Option<Arc<Texture>>,
    pub metallic_roughness: Option<Arc<Texture>>,
    pub double_sided: bool,
    pub tint: Option<[f32; 4]>,
}
pub struct EnvironmentMap {
    pub path: PathBuf,
    pub digest: u64,
    pub levels: Vec<RadianceLevel>,
}

pub struct RadianceLevel {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<[f32; 3]>,
}

pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<[u8; 4]>,
}

/// A visualizer clip's settings and the sound it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Visualizer {
    pub look: project::Visualizer,
    pub hears: Hears,
}

/// Whose sound a visualizer shows, by index into its timeline's tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hears {
    /// The whole mix.
    Mix,
    /// One track's sound.
    Track(usize),
    /// One clip's sound: its track and its index on it.
    Clip(usize, usize),
}

/// Points each visualizer among `tracks` again at the track or clip its
/// `source` names, after tracks or clips moved.
pub(crate) fn relink_visualizers(tracks: &mut [Track]) {
    let found: Vec<(usize, usize, Hears)> = tracks
        .iter()
        .enumerate()
        .flat_map(|(t, track)| {
            track
                .clips
                .iter()
                .enumerate()
                .map(move |(c, clip)| (t, c, clip))
        })
        .filter_map(|(t, c, clip)| {
            let Source::Visualizer(visualizer) = &clip.source else {
                return None;
            };
            let listen = visualizer.look.source.as_ref();
            let hears = match (
                listen.and_then(|l| l.track.as_ref()),
                listen.and_then(|l| l.clip.as_ref()),
            ) {
                (Some(id), _) => Hears::Track(tracks.iter().position(|track| &track.id == id)?),
                (None, Some(id)) => tracks.iter().enumerate().find_map(|(index, track)| {
                    let at = track.clips.iter().position(|clip| &clip.id == id)?;
                    Some(Hears::Clip(index, at))
                })?,
                (None, None) => Hears::Mix,
            };
            Some((t, c, hears))
        })
        .collect();
    for (t, c, hears) in found {
        if let Source::Visualizer(visualizer) = &mut tracks[t].clips[c].source {
            visualizer.hears = hears;
        }
    }
}

/// The font of a text, as its `font` names it.
#[derive(Clone, Debug, PartialEq)]
pub enum Font {
    /// A font file, the first face in it.
    File(PathBuf),
    /// A family, weight and style by name (`"Inter Bold"`), looked for in
    /// `dirs` (the project's fonts) before the installed fonts.
    Named {
        query: String,
        dirs: Vec<PathBuf>,
        /// The file and the index of the face in it that the name finds,
        /// once looked for (by the engine, when the project is loaded);
        /// `None` until then, or when no font has that name.
        found: Option<(PathBuf, u32)>,
    },
}

impl Font {
    /// The file and face to draw with; `None` for the default font.
    pub fn face(&self) -> Option<(&Path, u32)> {
        match self {
            Font::File(path) => Some((path, 0)),
            Font::Named { found, .. } => {
                found.as_ref().map(|(path, index)| (path.as_path(), *index))
            }
        }
    }
}

/// Whether a text's `font` names a file rather than a family: it ends in a
/// font file's extension, has a path separator, or is the name of a file
/// that exists relative to `base`.
pub fn font_is_path(font: &str, base: &Path) -> bool {
    let lower = font.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc", ".otc"]
        .iter()
        .any(|ext| lower.ends_with(ext))
        || font.contains('/')
        || font.contains('\\')
        || base.join(font).is_file()
}

/// Where fonts named by family are looked for before the installed ones:
/// the `fonts` folder beside the project file, then the project's `fonts`.
pub fn font_dirs(project: &project::Project, base: &Path) -> Vec<PathBuf> {
    std::iter::once(base.join("fonts"))
        .chain(project.fonts.iter().map(|dir| base.join(dir)))
        .collect()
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
    /// Whether the composition repeats from frame 0 when it reaches its end.
    pub looped: bool,
    /// The whole project fitted into a variant's canvas: drawn at the
    /// size of its own timeline, then fitted like a picture of that size,
    /// rather than at the size of the canvas it is drawn on.
    pub fitted: bool,
    /// For a variant: whether its project is drawn on a canvas as much
    /// larger as the fit shows it, as other compositions are, so that its
    /// text and shapes stay sharp, rather than at its own size and then
    /// enlarged, which is several times faster. Asked for with
    /// `DUKCUT_SHARP_VARIANTS=1` (see `dukcut_engine::resolve_variant`).
    pub sharp: bool,
}

impl Nested {
    /// The frame of this composition shown when its outer clip (starting at
    /// `start_frame`) is at `frame`. Wraps seamlessly when `looped` is set.
    pub fn frame_at(&self, frame: i64, start_frame: i64) -> i64 {
        let inside = frame - start_frame + self.first;
        match self.looped && self.timeline.frames > 0 {
            true => inside.rem_euclid(self.timeline.frames),
            false => inside,
        }
    }
}

#[derive(Clone)]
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
    /// How the source's pictures are turned to be shown upright, as its
    /// file asks: degrees clockwise, and whether they are mirrored first.
    /// `picture` is the size after it.
    pub turned: (u32, bool),
    /// The file asks for a turn dukcut does not do, so the pictures are
    /// drawn as stored.
    pub rotation_ignored: bool,
    /// The source's frames come at irregular times (a variable frame
    /// rate); each is shown from its own time.
    pub variable_frame_rate: bool,
    /// The source's pictures have transparency that is drawn.
    pub alpha: bool,
    /// The source has transparency this build cannot decode, so its
    /// pictures are drawn opaque.
    pub alpha_undecodable: bool,
    /// The clip plays its source over and over (`loop`): source times
    /// wrap around `source_duration`.
    pub looped: bool,
    /// The frame rate an image sequence is read at; `None` for a file.
    pub rate: Option<FrameRate>,
    /// Whether the clip contributes sound.
    pub audio: bool,
    /// Whether the asset has sound at all.
    pub has_sound: bool,
    /// The audio stream played, by its number among the asset's from 1
    /// (the clip's `audio.stream`); its main one when `None`.
    pub stream: Option<u32>,
    /// The channels of that stream played on the left and on the right,
    /// from 0, when the clip's `audio.channels` picks them; all of them,
    /// mixed to stereo, when `None`.
    pub pick: Option<[usize; 2]>,
    /// What the stream played holds. It plays no part in the sound beyond
    /// what the file itself holds.
    pub sound: Option<SoundShape>,
    /// What is said in the asset, when it names a transcript. It plays no
    /// part in what is rendered.
    pub transcript: Option<Arc<Transcript>>,
    /// The asset's `fingerprint` (its size and the hash of its ends), when
    /// it has one: the piece cache then knows the file by it rather than
    /// by its path, so a file that moved is not drawn again. Not part of
    /// what this shows as text, so the sound key does not hold it.
    pub fingerprint: Option<String>,
}

/// What the audio stream a clip plays holds, as probed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundShape {
    pub channels: u32,
    /// FFmpeg's name of its layout; `None` when the file names none.
    pub layout: Option<String>,
    /// How many audio streams the asset has.
    pub streams: usize,
}

// Written out rather than derived so that the parts added later show only
// when they are set: the sound key is made of this text, and a project
// that does not use them keeps its key.
impl std::fmt::Debug for Media {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Media");
        out.field("asset", &self.asset)
            .field("path", &self.path)
            .field("source_in", &self.source_in)
            .field("source_duration", &self.source_duration)
            .field("picture", &self.picture)
            .field("still", &self.still)
            .field("turned", &self.turned)
            .field("rotation_ignored", &self.rotation_ignored)
            .field("variable_frame_rate", &self.variable_frame_rate)
            .field("alpha", &self.alpha)
            .field("alpha_undecodable", &self.alpha_undecodable)
            .field("looped", &self.looped)
            .field("rate", &self.rate)
            .field("audio", &self.audio)
            .field("has_sound", &self.has_sound)
            .field("transcript", &self.transcript);
        if let Some(stream) = &self.stream {
            out.field("stream", stream);
        }
        if let Some(pick) = &self.pick {
            out.field("pick", pick);
        }
        out.finish()
    }
}

impl Clip {
    pub fn media(&self) -> Option<&Media> {
        match &self.source {
            Source::Media(media) => Some(media),
            Source::Text { .. }
            | Source::Scene(_)
            | Source::Shape(_)
            | Source::Visualizer(_)
            | Source::Composition(_)
            | Source::Adjustment => None,
        }
    }

    /// The composition the clip plays, and the frame of it that output
    /// frame `frame` shows.
    pub fn nested(&self, frame: i64) -> Option<(&Nested, i64)> {
        match &self.source {
            Source::Composition(nested) => Some((nested, nested.frame_at(frame, self.start_frame))),
            _ => None,
        }
    }

    /// Whether the clip draws something on the canvas. An adjustment
    /// clip draws nothing of its own; see [`Clip::changes_picture`].
    pub fn shows_picture(&self) -> bool {
        match &self.source {
            Source::Media(media) => media.picture.is_some(),
            Source::Composition(nested) => nested.picture,
            Source::Text { .. } | Source::Scene(_) | Source::Shape(_) | Source::Visualizer(_) => {
                true
            }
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

    /// Whether the clip is an adjustment clip that scales, moves or turns
    /// what is beneath it at some point.
    pub fn moves_beneath(&self) -> bool {
        self.is_adjustment()
            && (!self
                .scale
                .fixed()
                .is_some_and(crate::project::Scale::is_one)
                || self.position != Animated::Fixed([0.0, 0.0])
                || self.rotation != Animated::Fixed(0.0)
                || self.shake.is_some())
    }

    /// Whether the clip's picture can be somewhere else from one moment
    /// to the next: its `scale`, `position`, `anchor` or `rotation` is
    /// animated, or it shakes.
    pub fn moves(&self) -> bool {
        self.scale.fixed().is_none()
            || self.position.fixed().is_none()
            || self.anchor.fixed().is_none()
            || self.rotation.fixed().is_none()
            || self.shake.is_some()
    }

    /// Whether motion blur can blur the motion the clip gives its picture
    /// (an adjustment clip, what is beneath it).
    pub fn blurs_motion(&self) -> bool {
        self.motion_blur.is_some()
            && (self.moves() || self.plane.as_ref().is_some_and(|p| !p.is_fixed()))
            && self.changes_picture()
    }

    /// Whether motion blur can blur the motion inside the clip's footage:
    /// it plays moving video, not held on one frame, with `footage` on.
    pub fn blurs_footage(&self) -> bool {
        self.motion_blur.as_ref().is_some_and(|blur| blur.footage)
            && !self.is_frozen()
            && self
                .media()
                .is_some_and(|media| !media.still && media.picture.is_some())
    }

    /// Where the clip's picture is `seconds` after its start, on a canvas
    /// of `size`: at any moment, between frames too. A shake adds to
    /// `position` and `rotation` and multiplies `scale`.
    pub fn pose_at(&self, seconds: f64, size: (u32, u32)) -> Pose {
        let mut pose = Pose {
            scale: self.scale.scale_at(seconds),
            position: self.position.at(seconds).unwrap_or([0.0, 0.0]),
            anchor: self.anchor.at(seconds).unwrap_or([0.0, 0.0]),
            rotation: self.rotation.at(seconds).unwrap_or(0.0),
        };
        let Some(jolt) = self.shake.as_ref().map(|shake| shake.at(seconds)) else {
            return pose;
        };
        if jolt != crate::project::Jolt::NONE {
            // Position units are half the canvas each way; the jolt's are
            // the canvas height.
            let (width, height) = (size.0 as f64, size.1 as f64);
            pose.position[0] += 2.0 * jolt.offset[0] * height / width;
            pose.position[1] += 2.0 * jolt.offset[1];
            pose.rotation += jolt.rotation;
            pose.scale[0] *= jolt.scale;
            pose.scale[1] *= jolt.scale;
        }
        pose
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
            Source::Text { .. }
            | Source::Scene(_)
            | Source::Shape(_)
            | Source::Visualizer(_)
            | Source::Adjustment => false,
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
    /// A loop wraps around the end of its source back to its start.
    pub fn source_position(&self, elapsed: Time, fps: FrameRate) -> Time {
        self.wrapped(self.played_position(elapsed, fps))
    }

    /// `position` in the source of a loop, which repeats it from its
    /// start; `position` itself otherwise.
    fn wrapped(&self, position: Time) -> Time {
        match self.media() {
            Some(media) if media.looped && media.source_duration > Time::ZERO => {
                Time(position.0.rem_euclid(media.source_duration.0))
            }
            _ => position,
        }
    }

    /// [`Self::source_position`] before a loop wraps it.
    fn played_position(&self, elapsed: Time, fps: FrameRate) -> Time {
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
            self.played_position(elapsed(frame), fps),
            self.played_position(elapsed(frame + 1), fps),
        );
        // A loop's stretch keeps its length across the seam, past the end
        // of the source, where its last frame holds.
        let low = a.min(b);
        let start = self.wrapped(low);
        (start, start + (a.max(b) - low))
    }

    /// Whether the clip mixes source frames into its pictures: it plays
    /// moving video with `frames` set to `blend` or `flow` and is no
    /// freeze frame.
    pub fn blends_frames(&self) -> bool {
        self.frames != Frames::Nearest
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
            if nested.looped {
                return (None, None);
            }
            let seconds = |frames: i64| fps.frame_time(frames.max(0)).as_secs_f64();
            let out = nested.first + self.end_frame - self.start_frame;
            return (
                Some(seconds(nested.first)),
                Some(seconds(nested.timeline.frames - out)),
            );
        }
        match self.media() {
            Some(media) if media.looped => (None, None),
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
        self.level_at(position, fps) * self.fade(position)
    }

    /// Linear audio gain at `position` frames from the clip's start from
    /// its `gain_db` alone, without its fades.
    pub fn level_at(&self, position: f64, fps: FrameRate) -> f64 {
        let seconds = position * fps.den as f64 / fps.num as f64;
        10f64.powf(self.gain_db.at(seconds).unwrap_or(0.0) / 20.0)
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

    /// Where the `animate` of its text is at `frame`: its entrance timed
    /// from the clip's first frame, its exit up to its last, so that an
    /// exit written like the entrance shows the same frames backward.
    /// [`Phase::Rest`] for any other clip.
    pub fn text_phase(&self, frame: i64, fps: FrameRate) -> crate::project::Phase {
        match &self.source {
            Source::Text { text, .. } => match text.animation() {
                Some(animate) => animate.phase(
                    self.local_seconds(frame, fps),
                    self.local_seconds(self.start_frame + self.end_frame - 1 - frame, fps),
                ),
                None => crate::project::Phase::Rest,
            },
            _ => crate::project::Phase::Rest,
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
            && self.anchor.fixed().is_some()
            && self.opacity.fixed().is_some()
            && self.plane.as_ref().is_none_or(|p| p.is_fixed())
            && self.rotation.fixed().is_some()
            && self.shake.is_none()
            && self.shutter_is_fixed()
            && self.gain_db.fixed().is_some()
            && self.audio.pan.fixed().is_some()
            && self.speed.fixed().is_some()
            && self.looks_fixed()
            && self.grade.is_fixed()
            && self.effects.is_fixed()
    }

    /// Whether the shutter of its motion blur, if any, stays as it is.
    pub fn shutter_is_fixed(&self) -> bool {
        (self.motion_blur.as_ref()).is_none_or(|blur| blur.shutter.fixed().is_some())
    }

    /// Whether crop, corners, mask, chroma key and color stay as they are
    /// for the whole clip. Never for a visualizer, which follows the sound.
    pub fn looks_fixed(&self) -> bool {
        self.radius.fixed().is_some()
            && self.crop.as_ref().is_none_or(|crop| crop.fixed().is_some())
            && self.mask.as_ref().is_none_or(Mask::is_fixed)
            && self.chroma_key.as_ref().is_none_or(ChromaKey::is_fixed)
            && self.luma_key.as_ref().is_none_or(LumaKey::is_fixed)
            && match &self.source {
                Source::Media(_) | Source::Composition(_) | Source::Adjustment => true,
                Source::Text { text, .. } => text.color.fixed().is_some(),
                Source::Scene(_) => false,
                Source::Shape(shape) => shape.is_fixed(),
                // It follows the sound.
                Source::Visualizer(_) => false,
            }
    }
}
