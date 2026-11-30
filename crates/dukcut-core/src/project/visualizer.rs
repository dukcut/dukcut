//! A clip that draws the sound: a waveform, spectrum bars or a level.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, Color, Gradient, is_default, is_white, white};

/// Pictures that follow the sound: a waveform, spectrum bars or one level.
/// It is drawn like a shape, `size` centered on the clip's `position`, and
/// never changes the sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Visualizer {
    /// What is drawn: `bars` (the default), the spectrum in bands from
    /// `low` to `high`; `waveform`, how loud the sound is along a stretch
    /// of time; `level`, how loud it is now, one value.
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: VisualizerKind,
    /// Whose sound it shows: `{"track": "voice"}`, one track of the same
    /// timeline, or `{"clip": "interview"}`, one clip as it plays on its
    /// track. The whole mix when omitted. Always as heard, with volume,
    /// fades, filters and ducking, before the project's `loudness` and
    /// `limiter`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Listen>,
    /// Width and height as fractions of the canvas width and height,
    /// centered on the clip's `position`.
    #[serde(default = "default_size", skip_serializing_if = "is_default_size")]
    pub size: [f64; 2],
    /// How the bars stand: `bottom`, on the bottom edge (the default of
    /// `bars`); `center`, both ways from the middle line (the default of
    /// `waveform`); `radial`, outward around a circle (the default of
    /// `level`, which draws a disc that grows from `inner`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// How many bars a `bars` or `waveform` has, 1 to 512: 32 for `bars`,
    /// 64 for `waveform`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// The part of each bar's room left empty between bars, from 0 to 0.9:
    /// 0.3 by default, 0 for `level`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f64>,
    /// Gives the bars round ends. On by default.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub round: bool,
    /// Can be animated.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: Animated<Color>,
    /// Fills the bars with a gradient over the whole box instead of
    /// `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    /// The lowest and highest frequency `bars` show, in Hz; the bands
    /// between are spaced evenly in pitch (log-spaced).
    #[serde(default = "default_low", skip_serializing_if = "is_default_low")]
    pub low: f64,
    #[serde(default = "default_high", skip_serializing_if = "is_default_high")]
    pub high: f64,
    /// The quietest sound that shows, in dB below a full-scale sine:
    /// `bars` and `level` are empty there and full at 0 dB.
    #[serde(
        default = "default_floor_db",
        skip_serializing_if = "is_default_floor_db"
    )]
    pub floor_db: f64,
    /// Makes the sound look louder (or quieter) by this many dB, before
    /// `floor_db`; a `waveform` is multiplied by it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    /// Seconds `bars` and `level` take to rise to a louder sound and to
    /// fall back from it, so they do not flicker.
    #[serde(default = "default_attack", skip_serializing_if = "is_default_attack")]
    pub attack: f64,
    #[serde(
        default = "default_release",
        skip_serializing_if = "is_default_release"
    )]
    pub release: f64,
    /// A `waveform` that scrolls: the last this many seconds, the newest
    /// at the right. Without it the waveform is the whole clip's, fixed,
    /// and fills with `played_color` as it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// The color of what a whole-clip `waveform` has already played;
    /// `color` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_color: Option<Color>,
    /// How opaque the part of a whole-clip `waveform` still to play is,
    /// from 0 to 1.
    #[serde(
        default = "default_unplayed_opacity",
        skip_serializing_if = "is_default_unplayed_opacity"
    )]
    pub unplayed_opacity: f64,
    /// Where a `radial` layout starts, as a fraction of its radius: the
    /// bars stand on a circle this large, and a `level` disc is never
    /// smaller. 0.5 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<f64>,
}

/// What a visualizer draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum VisualizerKind {
    /// The spectrum: one bar per band of frequencies.
    #[default]
    Bars,
    /// How loud the sound is along a stretch of time: the loudest sample
    /// of each bar's share of it.
    Waveform,
    /// How loud the sound is now: one value.
    Level,
}

impl VisualizerKind {
    pub fn name(self) -> &'static str {
        match self {
            VisualizerKind::Bars => "bars",
            VisualizerKind::Waveform => "waveform",
            VisualizerKind::Level => "level",
        }
    }
}

/// How a visualizer's bars stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Up from the bottom edge.
    Bottom,
    /// Up and down from the middle line, mirrored.
    Center,
    /// Outward around a circle.
    Radial,
}

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::Bottom => "bottom",
            Layout::Center => "center",
            Layout::Radial => "radial",
        }
    }
}

/// Whose sound a visualizer shows: exactly one of `track` and `clip`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// Id of a track of the same timeline: its sound alone, ducked as it
    /// is heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    /// Id of a clip of the same timeline: its sound alone as it plays on
    /// its track, with its volume and fades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
}

/// Analysis values per second: the sound is measured every 10 ms.
pub const ANALYSIS_RATE: u32 = 100;
/// How many time constants of `attack` or `release` a value looks back
/// over: by then what came before has faded below a thousandth.
const SETTLE: f64 = 7.0;

impl Visualizer {
    pub fn count(&self) -> u32 {
        match self.kind {
            VisualizerKind::Level => 1,
            VisualizerKind::Bars => self.count.unwrap_or(32),
            VisualizerKind::Waveform => self.count.unwrap_or(64),
        }
    }

    pub fn gap(&self) -> f64 {
        self.gap.unwrap_or(match self.kind {
            VisualizerKind::Level => 0.0,
            _ => 0.3,
        })
    }

    pub fn layout(&self) -> Layout {
        self.layout.unwrap_or(match self.kind {
            VisualizerKind::Bars => Layout::Bottom,
            VisualizerKind::Waveform => Layout::Center,
            VisualizerKind::Level => Layout::Radial,
        })
    }

    pub fn inner(&self) -> f64 {
        self.inner.unwrap_or(0.5)
    }

    /// Whether its color or gradient stays as it is for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.color.fixed().is_some() && self.gradient.as_ref().is_none_or(Gradient::is_fixed)
    }

    /// Whether `color` was set to something other than its default.
    pub fn has_color(&self) -> bool {
        !is_white(&self.color)
    }

    /// Whether it smooths its values with `attack` and `release`.
    pub fn smooths(&self) -> bool {
        self.kind != VisualizerKind::Waveform
    }

    /// How many analysis values before a frame's own the value drawn on
    /// it depends on, for `attack` and `release` to settle: the same on
    /// every frame, so a frame looks the same whatever is rendered with it.
    pub fn look_back(&self) -> i64 {
        match self.smooths() {
            true => (SETTLE * self.attack.max(self.release) * ANALYSIS_RATE as f64).ceil() as i64,
            false => 0,
        }
    }

    /// Seconds of sound around a frame that its picture depends on, before
    /// it and after it; `None` for a whole-clip waveform, which depends on
    /// all the sound of its clip.
    pub fn hears_around(&self) -> Option<(f64, f64)> {
        let step = 1.0 / ANALYSIS_RATE as f64;
        match (self.kind, self.seconds) {
            (VisualizerKind::Waveform, None) => None,
            (VisualizerKind::Waveform, Some(seconds)) => Some((seconds + step, seconds)),
            _ => Some((self.look_back() as f64 * step + 0.05, 0.05)),
        }
    }
}

fn default_size() -> [f64; 2] {
    [0.8, 0.25]
}

fn is_default_size(size: &[f64; 2]) -> bool {
    *size == default_size()
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn default_low() -> f64 {
    50.0
}

fn is_default_low(value: &f64) -> bool {
    *value == default_low()
}

fn default_high() -> f64 {
    12_000.0
}

fn is_default_high(value: &f64) -> bool {
    *value == default_high()
}

fn default_floor_db() -> f64 {
    -60.0
}

fn is_default_floor_db(value: &f64) -> bool {
    *value == default_floor_db()
}

fn default_attack() -> f64 {
    0.03
}

fn is_default_attack(value: &f64) -> bool {
    *value == default_attack()
}

fn default_release() -> f64 {
    0.3
}

fn is_default_release(value: &f64) -> bool {
    *value == default_release()
}

fn default_unplayed_opacity() -> f64 {
    0.4
}

fn is_default_unplayed_opacity(value: &f64) -> bool {
    *value == default_unplayed_opacity()
}
