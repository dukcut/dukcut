//! The project file: a declarative timeline that agents read and edit.
//!
//! Times are decimal seconds. Unknown fields are rejected so that a typo is an
//! error instead of a silently ignored setting.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::FrameRate;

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
    /// Bottom to top: later video tracks draw over earlier ones.
    #[serde(default)]
    pub tracks: Vec<Track>,
}

impl Project {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// The canonical text of the project file.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("projects always serialize") + "\n"
    }

    pub fn clips(&self) -> impl Iterator<Item = (&Track, &Clip)> {
        self.tracks
            .iter()
            .flat_map(|track| track.clips.iter().map(move |clip| (track, clip)))
    }

    pub fn clip_mut(&mut self, id: &str) -> Option<&mut Clip> {
        self.tracks
            .iter_mut()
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
    /// `"#rrggbb"`, shown wherever no clip covers the canvas.
    #[serde(default, skip_serializing_if = "is_default")]
    pub background: Color,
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

/// An opaque color written as `"#rrggbb"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub [u8; 3]);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let hex = text
            .strip_prefix('#')
            .filter(|h| h.len() == 6 && h.is_ascii());
        let channel = |i: usize| hex.and_then(|h| u8::from_str_radix(&h[i..i + 2], 16).ok());
        match (channel(0), channel(2), channel(4)) {
            (Some(r), Some(g), Some(b)) => Ok(Color([r, g, b])),
            _ => Err(format!("invalid color {text:?}, expected \"#rrggbb\"")),
        }
    }
}

impl From<Color> for String {
    fn from(Color([r, g, b]): Color) -> String {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

impl JsonSchema for Color {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Color".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "string", "pattern": "^#[0-9a-fA-F]{6}$", "description": "An opaque color written as \"#rrggbb\"."})
    }
}

/// A media file the project uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    /// Relative to the project file.
    pub path: String,
}

/// A lane of clips that never overlap each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Track {
    /// Unique among tracks.
    pub id: String,
    pub kind: TrackKind,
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

/// A stretch of an asset placed on the timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// Unique among all clips. Stays the same across edits.
    #[serde(default)]
    pub id: String,
    /// Id of the asset to play.
    pub asset: String,
    /// Where the clip begins on the timeline, in seconds.
    pub start: f64,
    /// Offset into the asset where playback begins, in seconds.
    #[serde(rename = "in", default, skip_serializing_if = "is_zero")]
    pub source_in: f64,
    /// How long the clip plays, in seconds.
    pub duration: f64,
    /// How the picture is sized onto the canvas before `scale` applies.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: Fit,
    /// Size multiplier applied after `fit`.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale: f64,
    /// Center offset from the canvas center: `[1, 1]` is the bottom-right corner.
    #[serde(default, skip_serializing_if = "is_default")]
    pub position: [f64; 2],
    /// From 0 (invisible) to 1 (opaque).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// Volume change in decibels.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    /// Silences the clip's own audio.
    #[serde(default, skip_serializing_if = "is_default")]
    pub mute: bool,
}

impl Clip {
    /// Where the clip ends on the timeline.
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

/// How a picture is sized onto the canvas before `scale` applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Largest size that fits entirely, keeping aspect ratio.
    #[default]
    Contain,
    /// Smallest size that covers the canvas, keeping aspect ratio.
    Cover,
    /// Exactly the canvas size, ignoring aspect ratio.
    Stretch,
}
