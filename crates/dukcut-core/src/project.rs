//! The project file: a declarative timeline that agents read and edit.
//!
//! Times are decimal seconds. Unknown fields are rejected so that a typo is an
//! error instead of a silently ignored setting.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::FrameRate;

pub const VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub output: Output,
    /// Media files by id. Paths are relative to the project file.
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
    /// Bottom to top: later video tracks draw over earlier ones.
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub width: u32,
    pub height: u32,
    /// A number (`30`, `29.97`) or an exact fraction (`"30000/1001"`).
    pub fps: FrameRate,
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    /// `"#rrggbb"`, shown wherever no clip covers the canvas.
    #[serde(default)]
    pub background: Color,
}

fn default_sample_rate() -> u32 {
    48_000
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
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

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub path: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub clips: Vec<Clip>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Clips show their picture and play their own audio (unless muted).
    Video,
    /// Clips only contribute sound.
    Audio,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: String,
    pub asset: String,
    /// Where the clip begins on the timeline.
    pub start: f64,
    /// Offset into the asset where playback begins.
    #[serde(rename = "in", default)]
    pub source_in: f64,
    pub duration: f64,
    #[serde(default)]
    pub fit: Fit,
    /// Size multiplier applied after `fit`.
    #[serde(default = "one")]
    pub scale: f64,
    /// Center offset from the canvas center: `[1, 1]` is the bottom-right corner.
    #[serde(default)]
    pub position: [f64; 2],
    #[serde(default = "one")]
    pub opacity: f64,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub mute: bool,
}

fn one() -> f64 {
    1.0
}

/// How a picture is sized onto the canvas before `scale` applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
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
