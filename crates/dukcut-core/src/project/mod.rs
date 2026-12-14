//! The project file: a declarative timeline that agents read and edit.
//!
//! Times are decimal seconds. Unknown fields are rejected so that a typo is an
//! error instead of a silently ignored setting.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::FrameRate;

mod animation;
mod audio;
mod camera;
pub use camera::{CameraPath, CameraPose, Focus, Orbit};
mod check;
mod clip;
mod color;
mod look;
mod material;
pub use material::{
    Atmosphere, Environment, Indirect, Lighting, MAX_NODES, Material, PointLight, ShaderNode,
};
mod matte;
mod motion_blur;
mod number;
mod parts;
mod reveal;
mod scene;
pub use scene::{
    Action, Cloth, Collider, Deform, DistanceRange, Dynamics, Emitter, Fog, Follow, ForceField,
    Geometry, Instance, Lod, Mesh, Object3d, Pin, Scene, Spring,
};
mod shake;
mod shape;
mod text;
mod texture;
mod transition;
mod variant;
mod visualizer;

pub use animation::{Animated, Blend, Curve, Ease, Key, Scale, Shaped};
pub use audio::{
    AudioLayout, Chain, ChannelName, Channels, ClipAudio, Compressor, Delay, Denoise, Duck, EqBand,
    EqKind, FadeCurve, Gate, Limiter, Reverb, SourceChannel, TrackAudio,
};
pub use check::{CheckRule, CheckSettings, check_ignore_entry};
pub use clip::{Adjustment, Camera, Clip, Fit, Frames, Pitch, Plane, Shadow};
pub use color::{Background, Color, ColorStop, Gradient, GradientKind, GradientStop, Transparent};
pub use look::{
    BlendMode, ChromaKey, Curves, DirectionalBlur, Effects, Glow, Grade, Lut, Posterize, RgbSplit,
    SpinBlur, ZoomBlur, is_identity_curve,
};
pub use matte::{LumaKeep, LumaKey, Matte, MatteFrom};
pub use motion_blur::{MotionBlur, SHUTTER_RANGE};
pub use number::{Form, Number, PLACEHOLDER, Round, Sign};
pub use reveal::{
    Motion, Moves, Order, Phase, Preset, Reveal, TextAnimate, TextWave, Unit, UnitPose,
};
pub use shake::{Jolt, Shake, shake_range};
pub use shape::{FillRule, Mask, MaskKind, Shape, ShapeKind};
pub use text::{
    Align, Digits, Entrance, Karaoke, ShadowSetting, Text, TextRepr, TextShadow, TextStyle, Word,
    joined,
};
pub use texture::{Displace, Glitch, Grain, MOST_DISPLACE_SPEED, MOST_HOLD};
pub use transition::{
    Direction, MOST_SPIN, TRANSITION_SHUTTER, TRANSITION_SHUTTER_RANGE, Transition,
    WIPE_SOFTNESS_RANGE, Zoom,
};
pub use variant::{MIDDLE as FOCUS_MIDDLE, Variant, VariantFit};
pub use visualizer::{ANALYSIS_RATE, Layout, Listen, Visualizer, VisualizerKind};

pub const VERSION: u32 = 1;

/// A dukcut project: a timeline of clips rendered to one video file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Format version. Always 1.
    pub version: u32,
    pub output: Output,
    /// Media files by id. Paths are relative to the project file.
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
    /// Reusable blocks by id: timelines of their own that clips play as
    /// one unit with `composition`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub compositions: BTreeMap<String, Composition>,
    /// Looks for text clips by id, each defined once and used by any text
    /// clip (those of compositions included) with `text.style`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub styles: BTreeMap<String, TextStyle>,
    /// Font folders and files, relative to the project file, where a font
    /// named by family (`"font": "Inter Bold"`) is looked for first, after
    /// the `fonts` folder beside the project file and before the installed
    /// fonts: `["../../media/fonts"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<String>,
    /// Bottom to top: later video tracks draw over earlier ones.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Named moments and stretches of the timeline, with notes: stable names
    /// to refer to them by (`@id`) and intent to remember. They follow cuts
    /// and ripple edits; they change nothing that is rendered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Free text about the whole project, for whoever works on it next.
    /// Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How `dukcut check` treats this project: findings that were looked
    /// at and accepted. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckSettings>,
    /// The project at other sizes, by name: `{"vertical": {"width": 1080,
    /// "height": 1920}}` makes a 9:16 copy of a 16:9 video to render with
    /// `--variant vertical`, without a second project file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variants: BTreeMap<String, Variant>,
    /// Tags written into the rendered file (its title, artist and so on),
    /// as players and sites show them. Nothing is written that is not set
    /// here. It changes no picture and no sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Metadata>,
}

/// What the rendered file says about itself. Each field is written as the
/// container tag of the same name (`comment` as `comment`, and in MP4 also
/// read as its description by most players).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// As it should read, e.g. `"2026"` or `"2026-11-29"`; written as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<String>,
}

impl Metadata {
    /// The tags to write, by FFmpeg's names, in a fixed order; empty
    /// values left out.
    pub fn tags(&self) -> Vec<(&'static str, String)> {
        [
            ("title", &self.title),
            ("artist", &self.artist),
            ("comment", &self.comment),
            ("date", &self.date),
            ("copyright", &self.copyright),
        ]
        .into_iter()
        .filter_map(|(name, value)| {
            let value = value.as_deref()?.trim();
            (!value.is_empty()).then(|| (name, value.to_string()))
        })
        .collect()
    }
}

/// A named moment (`duration` 0) or stretch of a timeline, with an
/// optional note. On a clip, `at` and `duration` are seconds of the clip's
/// source, like its `in`, so the marker stays on the same moment of the
/// recording as the clip is moved, trimmed or split.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    /// Unique among all markers of the project, those of its compositions
    /// and clips included. Letters, digits and `_`: `@id` refers to it.
    pub id: String,
    /// Seconds on the timeline it belongs to; on a clip, seconds of the
    /// clip's asset or composition (the same seconds as its `in`). Kept as
    /// written, used like the same number of seconds wherever it is used.
    pub at: f64,
    /// Seconds from `at` that the marker spans; 0 (the default) marks a
    /// single moment.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub duration: f64,
    /// Free text: why it is marked, what to do there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The title of a chapter of the rendered file that starts here and
    /// runs to the next chapter or the end. Only markers with one become
    /// chapters; nothing else of a marker reaches the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<String>,
}

impl Marker {
    pub fn end(&self) -> f64 {
        self.at + self.duration
    }
}

/// A block of clips with a timeline of its own, starting at 0 and as long
/// as its last clip: a lower third, an intro, a group of clips to move
/// together. It has the size of the output and is transparent wherever
/// its clips draw nothing. A clip plays it with `composition`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    /// Words that change from one use to the next, by name, each with the
    /// value it has when a clip does not set it. Text inside the
    /// composition shows a parameter with `${name}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// Bottom to top, like the project's own tracks. They cannot duck.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Markers of the composition's own timeline, in its seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Free text about the composition. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Project {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Like [`Self::parse`], with what is wrong as an `invalid_json`
    /// issue: the JSON pointer of the value that does not fit, and a hint
    /// for the usual mistakes.
    pub fn read_json(json: &str) -> Result<Self, crate::Issue> {
        let mut deserializer = serde_json::Deserializer::from_str(json);
        let error = match serde_path_to_error::deserialize(&mut deserializer) {
            Ok(project) => {
                // Anything after the project, as `parse` refuses.
                return deserializer
                    .end()
                    .map(|()| project)
                    .map_err(|error| crate::Issue::new("invalid_json", "", error.to_string()));
            }
            Err(error) => error,
        };
        let mut path = String::new();
        // The last field named on the way, for messages.
        let mut field = None;
        for segment in error.path().iter() {
            match segment {
                serde_path_to_error::Segment::Seq { index } => path.push_str(&format!("/{index}")),
                serde_path_to_error::Segment::Map { key }
                | serde_path_to_error::Segment::Enum { variant: key } => {
                    path.push('/');
                    path.push_str(&key.replace('~', "~0").replace('/', "~1"));
                    field = Some(key.as_str());
                }
                serde_path_to_error::Segment::Unknown => {}
            }
        }
        // serde's words for a value that fits no form of an `Animated`.
        let unfit = "data did not match any variant of untagged enum Animated";
        let message = error.inner().to_string();
        let animated = message.contains(unfit);
        let message = message.replace(unfit, "neither a value of this setting nor keyframes");
        let issue = crate::Issue::new("invalid_json", path.clone(), message.clone());
        let named = field.map_or("this field".to_string(), |field| format!("`{field}`"));
        let keyframes = r#"[{"t": 0, "v": …}, {"t": 1, "v": …}]"#;
        let hint = if animated {
            Some(format!(
                "{named} takes one value, or keyframes {keyframes} whose `v` are such values"
            ))
        } else if message.starts_with("invalid type: map")
            || message.starts_with("invalid type: sequence")
        {
            Some(format!(
                "if these are keyframes, {named} cannot be animated: give it one value (docs/animation.md lists the settings that can)"
            ))
        } else {
            None
        };
        Err(match hint {
            Some(hint) => issue.hint(hint),
            None => issue,
        })
    }

    /// The canonical text of the project file.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("projects always serialize") + "\n"
    }

    /// The project's own tracks, then those of every composition.
    pub fn all_tracks(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().chain(
            self.compositions
                .values()
                .flat_map(|composition| &composition.tracks),
        )
    }

    /// Like [`Self::all_tracks`], in the same order.
    pub fn all_tracks_mut(&mut self) -> impl Iterator<Item = &mut Track> {
        self.tracks.iter_mut().chain(
            self.compositions
                .values_mut()
                .flat_map(|composition| &mut composition.tracks),
        )
    }

    /// Every clip, those inside compositions included.
    pub fn clips(&self) -> impl Iterator<Item = (&Track, &Clip)> {
        self.all_tracks()
            .flat_map(|track| track.clips.iter().map(move |clip| (track, clip)))
    }

    pub fn clip_mut(&mut self, id: &str) -> Option<&mut Clip> {
        self.all_tracks_mut()
            .flat_map(|track| &mut track.clips)
            .find(|clip| clip.id == id)
    }
}

/// The rendered video's format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Output {
    /// Even number of pixels.
    pub width: u32,
    /// Even number of pixels.
    pub height: u32,
    /// A number (`30`, `29.97`) or an exact fraction (`"30000/1001"`).
    pub fps: FrameRate,
    /// Audio sample rate in Hz.
    #[serde(
        default = "default_sample_rate",
        skip_serializing_if = "is_default_sample_rate"
    )]
    pub sample_rate: u32,
    /// `"#rrggbb"` or a gradient, shown wherever no clip covers the canvas.
    #[serde(default, skip_serializing_if = "is_default")]
    pub background: Background,
    /// A look-ahead peak limiter on the final mix, so the sound never goes
    /// above its ceiling. Off when omitted, unless `loudness` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limiter: Option<Limiter>,
    /// Integrated loudness to bring the whole mix to, in LUFS (ITU-R
    /// BS.1770): `-14` suits most online video, `-23` is EBU R128 broadcast.
    /// One gain applies to the whole programme, and the limiter follows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<f64>,
    /// How many channels the sound is delivered in: `stereo` (the default)
    /// or `mono`, the two sides of the mix summed into one channel at
    /// half their sum, before `loudness` and the limiter.
    #[serde(default, skip_serializing_if = "is_default")]
    pub channels: AudioLayout,
    /// Motion blur for every clip on a video track that has none of its
    /// own: `{}` blurs what moves at the film standard's half-frame
    /// shutter, in footage too. A clip's own `motion_blur` takes its place,
    /// and `{"shutter": 0}` turns it off there. Off when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<MotionBlur>,
}

fn default_sample_rate() -> u32 {
    48_000
}

fn is_default_sample_rate(rate: &u32) -> bool {
    *rate == default_sample_rate()
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A media file the project uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    /// Draw only this element of an SVG, in the original document coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg_layer: Option<String>,
    /// Relative to the project file. A numbered image sequence is a path
    /// whose file name holds `%d`, or `%04d` for numbers padded to 4
    /// digits: `frames/shot_%04d.png` plays `shot_0001.png`,
    /// `shot_0002.png`, ... as video, from the lowest number present.
    /// May be left out when `url` is given, until `dukcut fetch` downloads
    /// the file and writes where it put it here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// Where the file comes from: an `https://` (or `http://`) address that
    /// `dukcut fetch` downloads into the project's media folder. Rendering
    /// never reaches the network: until it is fetched, the asset has no
    /// file and the project does not validate (`asset_not_fetched`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The SHA-256 of the file `url` gives, as 64 hex digits. `dukcut
    /// fetch` refuses a download that does not match, and prints the hash
    /// of what it got so it can be pinned here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// What the file was when it was last seen, written by `dukcut fetch`
    /// and `dukcut relink --remember`: how `dukcut relink` recognizes it
    /// after it moved or was renamed. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<Fingerprint>,
    /// Frames per second of an image sequence: a number (`24`, `29.97`)
    /// or an exact fraction (`"30000/1001"`). The project's `fps` when
    /// omitted. Only for a sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<FrameRate>,
    /// A transcript of what is said in it (a file `dukcut transcribe`
    /// writes), relative to the project file. Read by `dukcut words` and
    /// `dukcut subtitles`; it changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
}

/// What a media file was when it was last seen: enough to recognize it
/// under another name or in another folder without reading it whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    /// Size in bytes.
    pub size: u64,
    /// SHA-256 of its first and last megabyte (of all of it when it is
    /// smaller than two), as 64 hex digits.
    pub ends: String,
    /// Its length in milliseconds, when it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Its streams, e.g. `video 1920x1080, audio 2ch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streams: Option<String>,
}

/// A lane of clips that never overlap each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Track {
    /// Unique among tracks.
    pub id: String,
    pub kind: TrackKind,
    /// Lowers this track's sound while other tracks have sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<Duck>,
    /// Sound processing of the track's summed sound: filters, EQ, a noise
    /// gate and a compressor, after each clip's own `audio` and before
    /// ducking. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "is_default")]
    pub audio: TrackAudio,
    /// Free text about the track. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The language of the captions on this track, e.g. `es`: what
    /// `dukcut subtitles --export` writes in a cue file and names in its
    /// answer. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default)]
    pub clips: Vec<Clip>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Clips show their picture and play their own audio (unless muted).
    Video,
    /// Clips only contribute sound.
    Audio,
}

fn fixed_one() -> Animated<f64> {
    Animated::Fixed(1.0)
}

fn fixed_scale_one() -> Animated<Scale> {
    Animated::Fixed(Scale::Uniform(1.0))
}

fn fixed_zero() -> Animated<f64> {
    Animated::Fixed(0.0)
}

fn fixed_origin() -> Animated<[f64; 2]> {
    Animated::Fixed([0.0, 0.0])
}

fn is_fixed_one(value: &Animated<f64>) -> bool {
    *value == fixed_one()
}

fn is_fixed_scale_one(value: &Animated<Scale>) -> bool {
    value.fixed().is_some_and(Scale::is_one)
}

fn is_fixed_zero(value: &Animated<f64>) -> bool {
    *value == fixed_zero()
}

fn is_fixed_origin(value: &Animated<[f64; 2]>) -> bool {
    *value == fixed_origin()
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn black() -> Color {
    Color([0, 0, 0])
}

fn is_black(color: &Color) -> bool {
    *color == black()
}

fn white() -> Animated<Color> {
    Animated::Fixed(Color([255, 255, 255]))
}

fn is_white(color: &Animated<Color>) -> bool {
    *color == white()
}
