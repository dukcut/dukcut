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
    /// Reusable blocks by id: timelines of their own that clips play as
    /// one unit with `composition`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub compositions: BTreeMap<String, Composition>,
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
}

/// Settings of `dukcut check` for one project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckSettings {
    /// Findings not to report: a code (`"jump_cut"`) for all of them, or a
    /// code and the id of a clip or track (`"upscaled:logo"`) for those
    /// about it (a clip that plays a composition covers its clips).
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// Every code `dukcut check` reports, so that settings and flags naming
/// one can be checked.
pub const CHECK_CODES: &[&str] = &[
    // Picture.
    "gap",
    "black",
    "short_clip",
    "upscaled",
    "jump_cut",
    "repeated_frames",
    "nothing_beneath",
    // Text.
    "text_clipped",
    "text_near_edge",
    "unsafe_area",
    "text_too_small",
    "text_too_brief",
    "low_contrast_text",
    // Sound.
    "clipping",
    "silence",
    "stretched_audio",
    "loudness",
    "abrupt_audio",
    "audio_cut_mid_word",
    "music_over_voice",
    "mono_side",
    "offbeat_cut",
    // Project.
    "unused_asset",
    "unused_composition",
    "marker_past_end",
    "hidden_marker",
];

/// A `check.ignore` entry split into its code and the id it is limited
/// to, or the problem with it.
pub fn check_ignore_entry(entry: &str) -> Result<(&str, Option<&str>), String> {
    let (code, id) = match entry.split_once(':') {
        Some((code, id)) => (code, Some(id)),
        None => (entry, None),
    };
    if !CHECK_CODES.contains(&code) {
        return Err(format!("{code:?} is not a check code"));
    }
    if id.is_some_and(str::is_empty) {
        return Err("the id after : is empty".into());
    }
    Ok((code, id))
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
}

/// Keeps the final mix at or below a ceiling without audible clipping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Limiter {
    /// Highest sample level allowed, in dB relative to full scale. 0 or below.
    #[serde(
        default = "default_ceiling_db",
        skip_serializing_if = "is_default_ceiling_db"
    )]
    pub ceiling_db: f64,
    /// Seconds the gain takes to recover after a peak.
    #[serde(
        default = "default_limiter_release",
        skip_serializing_if = "is_default_limiter_release"
    )]
    pub release: f64,
}

impl Default for Limiter {
    fn default() -> Self {
        Limiter {
            ceiling_db: default_ceiling_db(),
            release: default_limiter_release(),
        }
    }
}

fn default_ceiling_db() -> f64 {
    -1.0
}

fn is_default_ceiling_db(value: &f64) -> bool {
    *value == default_ceiling_db()
}

fn default_limiter_release() -> f64 {
    0.1
}

fn is_default_limiter_release(value: &f64) -> bool {
    *value == default_limiter_release()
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

/// What the output shows where no clip covers the canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Background {
    /// One color.
    Color(Color),
    /// A gradient across the whole canvas. It cannot be animated; stops
    /// that are not opaque are drawn over black.
    Gradient(Gradient),
}

impl Default for Background {
    fn default() -> Self {
        Background::Color(Color::default())
    }
}

/// A fill that goes from one color to the next: `{"stops": ["#ff512f",
/// "#dd2476"]}` runs from top to bottom. Positions are fractions of the box
/// of what it fills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: GradientKind,
    /// Direction of a `linear` gradient in degrees, as in CSS: the way it
    /// goes, clockwise from up. `180` (the default) runs from top to
    /// bottom, `90` from left to right, `0` from bottom to top. Can be
    /// animated.
    #[serde(
        default = "default_gradient_angle",
        skip_serializing_if = "is_default_gradient_angle"
    )]
    pub angle: Animated<f64>,
    /// Center of a `radial` gradient as fractions of the box: `[0, 0]` is
    /// its top-left corner, `[0.5, 0.5]` (the default) its middle.
    #[serde(
        default = "default_gradient_center",
        skip_serializing_if = "is_default_gradient_center"
    )]
    pub center: [f64; 2],
    /// Distance from `center` at which a `radial` gradient reaches its last
    /// stop, as a fraction of the box (stretched with it, so the circle is
    /// an ellipse in a box that is not square): `0.5` reaches the middle of
    /// the sides from the middle. The farthest corner when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// Two or more colors, from the start of the gradient to its end:
    /// `"#rrggbb"`, or `{"at": 0.5, "color": "#rrggbb", "opacity": 0.8}`.
    /// Stops without `at` are spread evenly between their neighbours, the
    /// first at 0 and the last at 1.
    pub stops: Vec<GradientStop>,
}

impl Gradient {
    /// Whether it stays as it is for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.angle.fixed().is_some() && self.stops.iter().all(GradientStop::is_fixed)
    }

    /// Where each stop lies, from 0 to 1, missing ones filled in as in CSS:
    /// the first at 0, the last at 1, others evenly between their
    /// neighbours.
    pub fn positions(&self) -> Vec<f64> {
        let mut at: Vec<Option<f64>> = self.stops.iter().map(GradientStop::at).collect();
        if let Some(first) = at.first_mut() {
            first.get_or_insert(0.0);
        }
        if let Some(last) = at.last_mut() {
            last.get_or_insert(1.0);
        }
        let mut out: Vec<f64> = Vec::with_capacity(at.len());
        for index in 0..at.len() {
            let value = match at[index] {
                Some(value) => value,
                None => {
                    // Between the one before and the next one that says.
                    let from = out[index - 1];
                    let (ahead, to) = (index + 1..at.len())
                        .find_map(|next| at[next].map(|to| (next - index + 1, to)))
                        .unwrap_or((1, from));
                    from + (to - from) / ahead as f64
                }
            };
            out.push(value);
        }
        out
    }

    fn shift(&mut self, seconds: f64) {
        self.angle.shift(seconds);
        for stop in &mut self.stops {
            if let GradientStop::At(stop) = stop {
                stop.color.shift(seconds);
                stop.opacity.shift(seconds);
            }
        }
    }
}

fn default_gradient_angle() -> Animated<f64> {
    Animated::Fixed(180.0)
}

fn is_default_gradient_angle(angle: &Animated<f64>) -> bool {
    *angle == default_gradient_angle()
}

fn default_gradient_center() -> [f64; 2] {
    [0.5, 0.5]
}

fn is_default_gradient_center(center: &[f64; 2]) -> bool {
    *center == default_gradient_center()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GradientKind {
    /// Along a straight line, in the direction of `angle`.
    #[default]
    Linear,
    /// Outwards from `center`.
    Radial,
}

/// One color of a gradient: `"#rrggbb"`, or an object with its place and
/// opacity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GradientStop {
    /// Opaque, spread evenly with the other stops that have no `at`.
    Color(Color),
    At(ColorStop),
}

impl GradientStop {
    /// Where it lies, if it says.
    pub fn at(&self) -> Option<f64> {
        match self {
            GradientStop::Color(_) => None,
            GradientStop::At(stop) => stop.at,
        }
    }

    /// Its color `seconds` into the clip.
    pub fn color_at(&self, seconds: f64) -> Color {
        match self {
            GradientStop::Color(color) => *color,
            GradientStop::At(stop) => stop.color.at(seconds).unwrap_or_default(),
        }
    }

    /// Its opacity `seconds` into the clip.
    pub fn opacity_at(&self, seconds: f64) -> f64 {
        match self {
            GradientStop::Color(_) => 1.0,
            GradientStop::At(stop) => stop.opacity.at(seconds).unwrap_or(1.0).clamp(0.0, 1.0),
        }
    }

    pub fn is_fixed(&self) -> bool {
        match self {
            GradientStop::Color(_) => true,
            GradientStop::At(stop) => {
                stop.color.fixed().is_some() && stop.opacity.fixed().is_some()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColorStop {
    /// Where the stop lies along the gradient, from 0 to 1. Spread evenly
    /// between its neighbours when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// `"#rrggbb"`. Can be animated.
    pub color: Animated<Color>,
    /// From 0 (clear) to 1 (opaque, the default). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub opacity: Animated<f64>,
}

/// A media file the project uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    /// Relative to the project file.
    pub path: String,
    /// A transcript of what is said in it (a file `dukcut transcribe`
    /// writes), relative to the project file. Read by `dukcut words` and
    /// `dukcut subtitles`; it changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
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
    #[serde(default)]
    pub clips: Vec<Clip>,
}

/// Which channels of its source a clip plays, on which side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Channels {
    /// Left on the left, right on the right, as recorded.
    #[default]
    Stereo,
    /// The left channel on both sides: a microphone recorded on the left
    /// channel only.
    Left,
    /// The right channel on both sides.
    Right,
    /// The average of both channels on both sides.
    Mono,
    /// Left and right swapped.
    Swap,
}

impl Channels {
    /// `stereo`, `left`, ….
    pub fn name(self) -> &'static str {
        match self {
            Channels::Stereo => "stereo",
            Channels::Left => "left",
            Channels::Right => "right",
            Channels::Mono => "mono",
            Channels::Swap => "swap",
        }
    }
}

/// Sound processing of one clip. Each part is off when omitted; it applies
/// to the clip's sound after `speed` and `pitch`, in this order: `channels`,
/// `highpass`, `lowpass`, `eq`, `gate`, `compressor`, then the clip's
/// `gain_db`, fades and transition, then `pan`. Only `pan` can be animated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipAudio {
    /// Which channels of the source play: `stereo` (as recorded), `left`
    /// or `right` (that channel on both sides), `mono` (the average of
    /// both) or `swap`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub channels: Channels,
    /// Cuts what lies below this frequency, in Hz: rumble, handling noise,
    /// wind. A 12 dB per octave Butterworth filter: −3 dB at the cutoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highpass: Option<f64>,
    /// Cuts what lies above this frequency, in Hz: hiss. A 12 dB per octave
    /// Butterworth filter: −3 dB at the cutoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowpass: Option<f64>,
    /// Bands of a parametric equalizer, applied one after the other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eq: Vec<EqBand>,
    /// A noise gate: lowers the sound while it is quieter than a threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<Gate>,
    /// Evens out the level: lowers what is louder than a threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compressor: Option<Compressor>,
    /// Stereo balance from −1 (left only) through 0 (as it is) to 1 (right
    /// only). The side panned away from is lowered, to silence at ±1; the
    /// other stays as it is. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub pan: Animated<f64>,
}

impl Default for ClipAudio {
    fn default() -> Self {
        ClipAudio {
            channels: Channels::Stereo,
            highpass: None,
            lowpass: None,
            eq: Vec::new(),
            gate: None,
            compressor: None,
            pan: fixed_zero(),
        }
    }
}

impl ClipAudio {
    /// The filters, gate and compressor: the part with memory.
    pub fn chain(&self) -> Chain<'_> {
        Chain {
            highpass: self.highpass,
            lowpass: self.lowpass,
            eq: &self.eq,
            gate: self.gate.as_ref(),
            compressor: self.compressor.as_ref(),
        }
    }

    /// Whether it never changes the sound.
    pub fn is_neutral(&self) -> bool {
        self.channels == Channels::Stereo
            && self.chain().is_empty()
            && self.pan.values().iter().all(|pan| *pan == 0.0)
    }
}

/// Sound processing of a track's summed sound, in this order: `highpass`,
/// `lowpass`, `eq`, `gate`, `compressor`. Each part is off when omitted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackAudio {
    /// Cuts what lies below this frequency, in Hz. 12 dB per octave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highpass: Option<f64>,
    /// Cuts what lies above this frequency, in Hz. 12 dB per octave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowpass: Option<f64>,
    /// Bands of a parametric equalizer, applied one after the other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eq: Vec<EqBand>,
    /// A noise gate on the track's sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<Gate>,
    /// A compressor on the track's sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compressor: Option<Compressor>,
}

impl TrackAudio {
    pub fn chain(&self) -> Chain<'_> {
        Chain {
            highpass: self.highpass,
            lowpass: self.lowpass,
            eq: &self.eq,
            gate: self.gate.as_ref(),
            compressor: self.compressor.as_ref(),
        }
    }
}

/// The filters, EQ, gate and compressor of a clip or a track, in the order
/// they apply.
#[derive(Clone, Copy, Debug)]
pub struct Chain<'a> {
    pub highpass: Option<f64>,
    pub lowpass: Option<f64>,
    pub eq: &'a [EqBand],
    pub gate: Option<&'a Gate>,
    pub compressor: Option<&'a Compressor>,
}

impl Chain<'_> {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        self.highpass.is_none()
            && self.lowpass.is_none()
            && self.eq.is_empty()
            && self.gate.is_none()
            && self.compressor.is_none()
    }
}

/// One band of a parametric equalizer: a standard biquad filter (RBJ
/// Audio EQ Cookbook).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EqBand {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: EqKind,
    /// Center frequency of a peak, corner frequency of a shelf, in Hz.
    pub freq: f64,
    /// Boost (positive) or cut (negative) in dB, from −24 to 24.
    pub gain_db: f64,
    /// How narrow a peak is, or how steep a shelf: `1` is about an octave
    /// and a third wide for a peak, `0.707` (the default) a shelf without
    /// overshoot. From 0.05 to 20.
    #[serde(default = "default_q", skip_serializing_if = "is_default_q")]
    pub q: f64,
}

fn default_q() -> f64 {
    std::f64::consts::FRAC_1_SQRT_2
}

fn is_default_q(q: &f64) -> bool {
    *q == default_q()
}

/// The shape of an EQ band.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EqKind {
    /// Boosts or cuts around `freq`.
    #[default]
    Peak,
    /// Boosts or cuts everything below `freq`.
    LowShelf,
    /// Boosts or cuts everything above `freq`.
    HighShelf,
}

/// A noise gate (downward expander with a floor): while the sound stays
/// below `threshold_db` it is lowered by `range_db`; when it rises above,
/// it is let through as it is. It cannot remove noise that plays under the
/// sound it lets through. Both channels get the same gain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// Peak level in dBFS below which the gate closes, from −100 to 0.
    #[serde(
        default = "default_gate_threshold",
        skip_serializing_if = "is_default_gate_threshold"
    )]
    pub threshold_db: f64,
    /// How much it lowers the sound when closed, in dB, from −100 to 0.
    #[serde(
        default = "default_gate_range",
        skip_serializing_if = "is_default_gate_range"
    )]
    pub range_db: f64,
    /// Seconds it takes to open, at most 1.
    #[serde(
        default = "default_gate_attack",
        skip_serializing_if = "is_default_gate_attack"
    )]
    pub attack: f64,
    /// Seconds it stays open after the sound falls below the threshold, so
    /// it does not close between words. At most 5.
    #[serde(
        default = "default_gate_hold",
        skip_serializing_if = "is_default_gate_hold"
    )]
    pub hold: f64,
    /// Seconds it takes to close after the hold, at most 5.
    #[serde(
        default = "default_gate_release",
        skip_serializing_if = "is_default_gate_release"
    )]
    pub release: f64,
}

impl Default for Gate {
    fn default() -> Self {
        Gate {
            threshold_db: default_gate_threshold(),
            range_db: default_gate_range(),
            attack: default_gate_attack(),
            hold: default_gate_hold(),
            release: default_gate_release(),
        }
    }
}

fn default_gate_threshold() -> f64 {
    -50.0
}

fn is_default_gate_threshold(value: &f64) -> bool {
    *value == default_gate_threshold()
}

fn default_gate_range() -> f64 {
    -40.0
}

fn is_default_gate_range(value: &f64) -> bool {
    *value == default_gate_range()
}

fn default_gate_attack() -> f64 {
    0.002
}

fn is_default_gate_attack(value: &f64) -> bool {
    *value == default_gate_attack()
}

fn default_gate_hold() -> f64 {
    0.1
}

fn is_default_gate_hold(value: &f64) -> bool {
    *value == default_gate_hold()
}

fn default_gate_release() -> f64 {
    0.15
}

fn is_default_gate_release(value: &f64) -> bool {
    *value == default_gate_release()
}

/// A compressor: lowers the sound by how far its peak level goes above
/// `threshold_db`, so that each dB above it comes out as `1 / ratio` dB.
/// Both channels get the same gain, so the stereo image stays. `{}` suits
/// speech.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Compressor {
    /// Peak level in dBFS above which it lowers the sound, from −60 to 0.
    #[serde(
        default = "default_compressor_threshold",
        skip_serializing_if = "is_default_compressor_threshold"
    )]
    pub threshold_db: f64,
    /// Decibels in above the threshold for each decibel out, from 1 (no
    /// change) to 20 (close to a limiter).
    #[serde(
        default = "default_compressor_ratio",
        skip_serializing_if = "is_default_compressor_ratio"
    )]
    pub ratio: f64,
    /// Seconds it takes to lower the sound when it gets louder, at most 1.
    #[serde(
        default = "default_compressor_attack",
        skip_serializing_if = "is_default_compressor_attack"
    )]
    pub attack: f64,
    /// Seconds it takes to come back up when the sound gets quieter, from
    /// 0.001 to 5.
    #[serde(
        default = "default_compressor_release",
        skip_serializing_if = "is_default_compressor_release"
    )]
    pub release: f64,
    /// Gain added after compressing, in dB, from 0 to 30.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub makeup_db: f64,
    /// Width in dB of the soft knee around the threshold, over which the
    /// ratio comes in gradually; 0 is a hard knee. At most 24.
    #[serde(
        default = "default_compressor_knee",
        skip_serializing_if = "is_default_compressor_knee"
    )]
    pub knee_db: f64,
}

impl Default for Compressor {
    fn default() -> Self {
        Compressor {
            threshold_db: default_compressor_threshold(),
            ratio: default_compressor_ratio(),
            attack: default_compressor_attack(),
            release: default_compressor_release(),
            makeup_db: 0.0,
            knee_db: default_compressor_knee(),
        }
    }
}

fn default_compressor_threshold() -> f64 {
    -20.0
}

fn is_default_compressor_threshold(value: &f64) -> bool {
    *value == default_compressor_threshold()
}

fn default_compressor_ratio() -> f64 {
    3.0
}

fn is_default_compressor_ratio(value: &f64) -> bool {
    *value == default_compressor_ratio()
}

fn default_compressor_attack() -> f64 {
    0.01
}

fn is_default_compressor_attack(value: &f64) -> bool {
    *value == default_compressor_attack()
}

fn default_compressor_release() -> f64 {
    0.15
}

fn is_default_compressor_release(value: &f64) -> bool {
    *value == default_compressor_release()
}

fn default_compressor_knee() -> f64 {
    6.0
}

fn is_default_compressor_knee(value: &f64) -> bool {
    *value == default_compressor_knee()
}

/// Lowers a track while the tracks in `under` play something louder than
/// `threshold_db`, such as music under a voice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Duck {
    /// Ids of the tracks whose sound lowers this one.
    pub under: Vec<String>,
    /// How much to lower it, in decibels. Negative.
    #[serde(
        default = "default_duck_amount",
        skip_serializing_if = "is_default_duck_amount"
    )]
    pub amount_db: f64,
    /// Level of those tracks, RMS in dB relative to full scale, above which
    /// they count as playing.
    #[serde(
        default = "default_duck_threshold",
        skip_serializing_if = "is_default_duck_threshold"
    )]
    pub threshold_db: f64,
    /// Seconds over which the sound goes down. It starts this long before
    /// those tracks do, so it is fully down when they begin.
    #[serde(
        default = "default_duck_attack",
        skip_serializing_if = "is_default_duck_attack"
    )]
    pub attack: f64,
    /// Seconds it stays down after they fall quiet, so pauses between words
    /// do not let it back up.
    #[serde(
        default = "default_duck_hold",
        skip_serializing_if = "is_default_duck_hold"
    )]
    pub hold: f64,
    /// Seconds over which it comes back up after the hold.
    #[serde(
        default = "default_duck_release",
        skip_serializing_if = "is_default_duck_release"
    )]
    pub release: f64,
}

fn default_duck_amount() -> f64 {
    -12.0
}

fn is_default_duck_amount(value: &f64) -> bool {
    *value == default_duck_amount()
}

fn default_duck_threshold() -> f64 {
    -40.0
}

fn is_default_duck_threshold(value: &f64) -> bool {
    *value == default_duck_threshold()
}

fn default_duck_attack() -> f64 {
    0.1
}

fn is_default_duck_attack(value: &f64) -> bool {
    *value == default_duck_attack()
}

fn default_duck_hold() -> f64 {
    0.25
}

fn is_default_duck_hold(value: &f64) -> bool {
    *value == default_duck_hold()
}

fn default_duck_release() -> f64 {
    0.5
}

fn is_default_duck_release(value: &f64) -> bool {
    *value == default_duck_release()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Clips show their picture and play their own audio (unless muted).
    Video,
    /// Clips only contribute sound.
    Audio,
}

/// Something placed on the timeline: a stretch of an asset, a piece of
/// text, a shape, a composition, or an adjustment of what is beneath it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// Unique among all clips. Stays the same across edits.
    #[serde(default)]
    pub id: String,
    /// Id of the asset to play. A clip has exactly one of `asset`, `text`, `shape`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Text to draw. A clip has exactly one of `asset`, `text`, `shape`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
    /// A shape to draw. A clip has exactly one of `asset`, `text`, `shape`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// Id of the composition to play: its clips, drawn and heard as one
    /// unit that this clip's `scale`, `position`, `opacity`, `rotation`,
    /// `grade`, `effects`, fades, transition, `gain_db` and `audio` apply
    /// to as a whole. A clip has exactly one of `asset`, `text`, `shape`,
    /// `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composition: Option<String>,
    /// Values for the composition's `params`, by name; the others keep
    /// the composition's own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// Makes the clip an adjustment clip: it draws nothing of its own and
    /// applies its `grade` and `effects` to everything drawn beneath it,
    /// inside its `mask`, mixed in by its `opacity` and fades. A clip has
    /// exactly one of `asset`, `text`, `shape`, `composition` and
    /// `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjustment: Option<Adjustment>,
    /// Where the clip begins on the timeline, in seconds.
    pub start: f64,
    /// Offset into the asset or composition where playback begins, in seconds.
    #[serde(rename = "in", default, skip_serializing_if = "is_zero")]
    pub source_in: f64,
    /// How long the clip plays, in seconds.
    pub duration: f64,
    /// Playback speed: `2` plays the asset twice as fast, `0.5` at half
    /// speed. `duration` stays the clip's length on the timeline, so it reads
    /// `duration × speed` seconds of the asset from `in`. `0` holds the
    /// frame at `in` for the whole clip, silently (a freeze frame).
    /// Otherwise between 0.1 and 10, or between -10 and -0.1 to play
    /// backwards: `-1` plays the same stretch of the asset, `in` to
    /// `in + duration × 1`, from its end back to `in`. Can be animated for
    /// a speed ramp, with every keyframe between 0.1 and 10 or every one
    /// between -10 and -0.1: the clip then reads as much of the asset as
    /// the speeds along it add up to.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub speed: Animated<f64>,
    /// How the sound of a sped-up or slowed-down clip follows `speed`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub pitch: Pitch,
    /// How the pictures of an asset are made where output frames and
    /// source frames do not line up one to one: in slow motion, along a
    /// ramp, played faster, or from a source with another frame rate.
    #[serde(default, skip_serializing_if = "is_default")]
    pub frames: Frames,
    /// The part of the asset's picture, or of a composition, to show, as
    /// `[x, y, width, height]` fractions of it: `[0.5, 0, 0.5, 1]` is its
    /// right half. The whole picture when omitted. Can be animated; its
    /// edges fall on even pixels of the asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Animated<[f64; 4]>>,
    /// How the picture is sized onto the canvas before `scale` applies.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: Fit,
    /// Rounds the corners of the picture of an asset or a composition, as a fraction of the canvas
    /// height at scale 1. Past half the picture's shorter side the corners
    /// meet, so a large value turns a square picture into a circle. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub radius: Animated<f64>,
    /// Size multiplier applied after `fit`. Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub scale: Animated<f64>,
    /// Center offset from the canvas center: `[1, 1]` is the bottom-right corner. Can be animated.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub position: Animated<[f64; 2]>,
    /// From 0 (invisible) to 1 (opaque). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub opacity: Animated<f64>,
    /// Turns the picture about its own center, in degrees clockwise. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub rotation: Animated<f64>,
    /// Shows only the part of what the clip draws that lies inside a
    /// shape, which can move and change size. It applies before `grade` and `effects`, and the shadow
    /// follows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
    /// A soft shadow cast by what the clip draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// Color correction of what the clip draws: brightness, contrast,
    /// saturation, white balance and so on. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "Grade::is_neutral")]
    pub grade: Grade,
    /// Filters over what the clip draws: blur, sharpen, vignette. None when
    /// omitted.
    #[serde(default, skip_serializing_if = "Effects::is_neutral")]
    pub effects: Effects,
    /// Makes a color of the picture transparent, such as a green or blue
    /// screen. Applies first, before `mask`, `grade` and everything else
    /// that follows the clip's outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chroma_key: Option<ChromaKey>,
    /// How the picture combines with what is beneath it, defined on
    /// R'G'B': `normal` (the default) covers it, `multiply` darkens,
    /// `screen` lightens and so on. Mixed in by the picture's own
    /// transparency and `opacity`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: BlendMode,
    /// Seconds over which picture and sound fade in at the start of the clip.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: f64,
    /// Seconds over which picture and sound fade out at the end of the clip.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: f64,
    /// How the clip takes over from the clip that ends where it starts on
    /// the same track. The transition is centred on the cut: both clips
    /// play on into their spare source for half of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    /// Volume change in decibels. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub gain_db: Animated<f64>,
    /// Silences the clip's own audio.
    #[serde(default, skip_serializing_if = "is_default")]
    pub mute: bool,
    /// Sound processing of the clip: which channels of its source it
    /// plays, filters, EQ, a noise gate, a compressor and pan, in that
    /// order, before the track's own `audio`. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "is_default")]
    pub audio: ClipAudio,
    /// Free text about the clip. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Markers on moments of the clip's source, in the seconds of its asset
    /// or composition (like `in`): they move with the clip, are hidden
    /// while trimmed away and go with the half that shows them when it is
    /// split.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

impl Clip {
    /// Where the clip ends on the timeline.
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    /// Seconds of the asset that the first `seconds` of the clip play,
    /// whichever way it plays them; negative before its start.
    pub fn source_seconds(&self, seconds: f64) -> f64 {
        match self.speed.reverses() {
            true => -self.speed.integral(seconds),
            false => self.speed.integral(seconds),
        }
    }

    /// Whether the clip plays its asset backwards: its speed is negative.
    pub fn reversed(&self) -> bool {
        self.speed.reverses()
    }

    /// The second of its source (the seconds of `in`) the clip shows
    /// `seconds` after its start, whichever way it plays; outside the
    /// clip too. A freeze frame counts as playing at speed 1 here, so
    /// that each of its moments has a place.
    pub fn source_at(&self, seconds: f64) -> f64 {
        if self.speed == Animated::Fixed(0.0) {
            return self.source_in + seconds;
        }
        match self.reversed() {
            true => {
                self.source_in + self.source_seconds(self.duration) - self.source_seconds(seconds)
            }
            false => self.source_in + self.source_seconds(seconds),
        }
    }

    /// Seconds from the clip's start at which it shows `source` seconds of
    /// its source: the inverse of [`Self::source_at`]. Negative, or past
    /// its duration, when that moment is trimmed away.
    pub fn seconds_showing(&self, source: f64) -> f64 {
        if self.speed == Animated::Fixed(0.0) {
            return source - self.source_in;
        }
        let pace = self.speed.magnitude();
        match self.reversed() {
            true => pace.seconds_for(self.source_in + self.source_seconds(self.duration) - source),
            false => pace.seconds_for(source - self.source_in),
        }
    }

    /// The `in` of what is left of the clip when `head` seconds are taken
    /// off its start and `tail` off its end (negative lengthens it), so
    /// that it shows the same frames where it still plays. Forwards, `in`
    /// follows the head; played backwards, the clip ends on `in`, so it
    /// follows the tail.
    pub fn in_after_trim(&self, head: f64, tail: f64) -> f64 {
        match self.reversed() {
            true => {
                self.source_in + self.source_seconds(self.duration)
                    - self.source_seconds(self.duration - tail)
            }
            false => self.source_in + self.source_seconds(head),
        }
    }

    /// Moves every animation key by `seconds`, keeping animations in place
    /// on the timeline when the clip's start moves the other way.
    pub fn shift_keys(&mut self, seconds: f64) {
        self.scale.shift(seconds);
        self.position.shift(seconds);
        self.opacity.shift(seconds);
        self.rotation.shift(seconds);
        self.gain_db.shift(seconds);
        self.audio.pan.shift(seconds);
        self.speed.shift(seconds);
        self.radius.shift(seconds);
        if let Some(crop) = &mut self.crop {
            crop.shift(seconds);
        }
        if let Some(text) = &mut self.text {
            text.color.shift(seconds);
            text.shift_words(seconds);
        }
        if let Some(shape) = &mut self.shape {
            shape.color.shift(seconds);
            if let Some(gradient) = &mut shape.gradient {
                gradient.shift(seconds);
            }
        }
        if let Some(mask) = &mut self.mask {
            mask.size.shift(seconds);
            mask.position.shift(seconds);
            mask.radius.shift(seconds);
            mask.feather.shift(seconds);
        }
        self.grade
            .values_mut()
            .into_iter()
            .chain(self.effects.values_mut())
            .for_each(|(_, value)| value.shift(seconds));
        if let Some(lut) = &mut self.grade.lut {
            lut.intensity.shift(seconds);
        }
        if let Some(key) = &mut self.chroma_key {
            key.tolerance.shift(seconds);
            key.softness.shift(seconds);
            key.spill.shift(seconds);
        }
    }

    /// After an edit changed where the clip begins or ends (its keys
    /// already shifted): the timed words of its text that are no longer
    /// inside it are dropped, see [`Text::keep_words_within`]. `false`
    /// when none would be left.
    pub fn keep_words(&mut self) -> bool {
        let duration = self.duration;
        self.text
            .as_mut()
            .is_none_or(|text| text.keep_words_within(duration))
    }
}

/// What an adjustment clip is: it has no settings of its own, `{}`. Its
/// `grade`, `effects`, `mask`, `opacity` and fades say what it does.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Adjustment {}

/// How a picture combines with what is beneath it. Every mode works on
/// R'G'B' from 0 to 1, each component on its own, with the picture as
/// the source and what is beneath as the backdrop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// The picture covers what is beneath it.
    #[default]
    Normal,
    /// Source × backdrop: darkens; white changes nothing, black gives black.
    Multiply,
    /// 1 − (1 − source) × (1 − backdrop): lightens; black changes nothing.
    Screen,
    /// Multiply where the backdrop is dark, screen where it is light:
    /// more contrast, the backdrop's lights and darks kept.
    Overlay,
    /// A gentler overlay led by the source, as in the W3C compositing spec.
    SoftLight,
    /// The darker of the two, component by component.
    Darken,
    /// The lighter of the two, component by component.
    Lighten,
    /// Source + backdrop, at most 1 (linear dodge).
    Add,
    /// |source − backdrop|.
    Difference,
}

impl BlendMode {
    /// `multiply`, `soft_light`, ….
    pub fn name(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::SoftLight => "soft_light",
            BlendMode::Darken => "darken",
            BlendMode::Lighten => "lighten",
            BlendMode::Add => "add",
            BlendMode::Difference => "difference",
        }
    }
}

/// Makes the parts of a picture whose color is close to `color`
/// transparent. Closeness is the distance between their chroma (Cb and
/// Cr, as fractions of their range), so a screen's shadows and highlights
/// go with it. Every number can be animated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChromaKey {
    /// The color of the screen, `"#rrggbb"`. Default `#00b140`, chroma key
    /// green; `#0047bb` is a usual blue.
    #[serde(default = "screen_green", skip_serializing_if = "is_screen_green")]
    pub color: Color,
    /// How far a color's chroma may be from the key's and still be
    /// removed entirely, from 0 to 1. Default 0.15.
    #[serde(
        default = "default_key_tolerance",
        skip_serializing_if = "is_default_key_tolerance"
    )]
    pub tolerance: Animated<f64>,
    /// How much farther than `tolerance` colors fade from transparent to
    /// opaque: the soft edge of the matte, from 0 (a hard edge) to 1.
    /// Default 0.1.
    #[serde(
        default = "default_key_softness",
        skip_serializing_if = "is_default_key_softness"
    )]
    pub softness: Animated<f64>,
    /// How much of the screen's color cast to take out of what is kept,
    /// from 0 (none) to 1 (all the chroma that leans toward the key).
    /// Default 0.5.
    #[serde(
        default = "default_key_spill",
        skip_serializing_if = "is_default_key_spill"
    )]
    pub spill: Animated<f64>,
}

impl ChromaKey {
    /// Each number by name.
    pub fn values(&self) -> [(&'static str, &Animated<f64>); 3] {
        [
            ("tolerance", &self.tolerance),
            ("softness", &self.softness),
            ("spill", &self.spill),
        ]
    }

    /// Whether no number is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value)| value.fixed().is_some())
    }
}

fn screen_green() -> Color {
    Color([0x00, 0xb1, 0x40])
}

fn is_screen_green(color: &Color) -> bool {
    *color == screen_green()
}

fn default_key_tolerance() -> Animated<f64> {
    Animated::Fixed(0.15)
}

fn is_default_key_tolerance(value: &Animated<f64>) -> bool {
    *value == default_key_tolerance()
}

fn default_key_softness() -> Animated<f64> {
    Animated::Fixed(0.1)
}

fn is_default_key_softness(value: &Animated<f64>) -> bool {
    *value == default_key_softness()
}

fn default_key_spill() -> Animated<f64> {
    Animated::Fixed(0.5)
}

fn is_default_key_spill(value: &Animated<f64>) -> bool {
    *value == default_key_spill()
}

/// Color correction, in the order it applies: the basic corrections, then
/// `curves`, then `lut`. Every number can be animated, apart from the
/// points of the curves, and the defaults leave the picture as it is.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Grade {
    /// Added to every R'G'B' component, from -1 to 1: `0.1` lightens the
    /// whole picture by a tenth of the range from black to white.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub brightness: Animated<f64>,
    /// Spreads every R'G'B' component away from mid gray (above 1) or
    /// draws it in (below 1), from 0 to 4. `0` is flat gray.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub contrast: Animated<f64>,
    /// Lightens (above 1) or darkens (below 1) the mid tones and keeps black
    /// and white, from 0.1 to 10. Applies to brightness only.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub gamma: Animated<f64>,
    /// How colorful the picture is, from 0 to 4: `0` is black and white,
    /// `2` twice as vivid. Brightness stays.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub saturation: Animated<f64>,
    /// Turns every color around the color wheel, in degrees: `120` takes
    /// red toward green, green toward blue and blue toward red.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub hue: Animated<f64>,
    /// White balance from -1 (cooler, toward blue) to 1 (warmer, toward
    /// orange). Black stays black and the shift grows toward white.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub temperature: Animated<f64>,
    /// White balance from -1 (toward green) to 1 (toward magenta), the
    /// other axis to `temperature`.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub tint: Animated<f64>,
    /// Tone curves on R'G'B', after the settings above: a master curve on
    /// all three components, then one per component. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "Curves::is_empty")]
    pub curves: Curves,
    /// A 3D (or 1D) LUT from a `.cube` file, applied last, to full-range
    /// R'G'B' in BT.709.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut: Option<Lut>,
}

impl Default for Grade {
    fn default() -> Self {
        Grade {
            brightness: fixed_zero(),
            contrast: fixed_one(),
            gamma: fixed_one(),
            saturation: fixed_one(),
            hue: fixed_zero(),
            temperature: fixed_zero(),
            tint: fixed_zero(),
            curves: Curves::default(),
            lut: None,
        }
    }
}

// Written by hand so that `curves` and `lut` show only when set: piece
// keys made before they existed stay valid.
impl std::fmt::Debug for Grade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Grade");
        for (name, value, _) in self.values() {
            out.field(name, value);
        }
        if !self.curves.is_empty() {
            out.field("curves", &self.curves);
        }
        if let Some(lut) = &self.lut {
            out.field("lut", lut);
        }
        out.finish()
    }
}

/// Tone curves, each a list of `[input, output]` points from 0 to 1 with
/// inputs rising. Between points the curve is a smooth monotone cubic that
/// never overshoots them; before the first point and after the last it
/// stays level. An omitted or empty curve leaves its components alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Curves {
    /// Applies to R', G' and B' alike, before the curve of each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub master: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub r: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub g: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub b: Vec<[f64; 2]>,
}

impl Curves {
    /// Each curve by name.
    pub fn all(&self) -> [(&'static str, &Vec<[f64; 2]>); 4] {
        [
            ("master", &self.master),
            ("r", &self.r),
            ("g", &self.g),
            ("b", &self.b),
        ]
    }

    /// Whether no curve has any points.
    pub fn is_empty(&self) -> bool {
        self.all().iter().all(|(_, points)| points.is_empty())
    }

    /// Whether every curve maps each value to itself.
    pub fn is_identity(&self) -> bool {
        self.all()
            .iter()
            .all(|(_, points)| is_identity_curve(points))
    }
}

/// Whether a curve through `points` maps every value from 0 to 1 to itself.
pub fn is_identity_curve(points: &[[f64; 2]]) -> bool {
    points.is_empty()
        || (points.iter().all(|[x, y]| x == y)
            && points.first().is_some_and(|p| p[0] == 0.0)
            && points.last().is_some_and(|p| p[0] == 1.0))
}

/// A LUT read from a `.cube` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lut {
    /// The `.cube` file, relative to the project file.
    pub path: String,
    /// How much of the LUT's change to apply, from 0 (none) to 1 (all of
    /// it, the default). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub intensity: Animated<f64>,
}

impl Grade {
    /// Each setting by name, with the value that leaves the picture as it is.
    pub fn values(&self) -> [(&'static str, &Animated<f64>, f64); 7] {
        [
            ("brightness", &self.brightness, 0.0),
            ("contrast", &self.contrast, 1.0),
            ("gamma", &self.gamma, 1.0),
            ("saturation", &self.saturation, 1.0),
            ("hue", &self.hue, 0.0),
            ("temperature", &self.temperature, 0.0),
            ("tint", &self.tint, 0.0),
        ]
    }

    fn values_mut(&mut self) -> [(&'static str, &mut Animated<f64>); 7] {
        [
            ("brightness", &mut self.brightness),
            ("contrast", &mut self.contrast),
            ("gamma", &mut self.gamma),
            ("saturation", &mut self.saturation),
            ("hue", &mut self.hue),
            ("temperature", &mut self.temperature),
            ("tint", &mut self.tint),
        ]
    }

    /// Whether it never changes the picture.
    pub fn is_neutral(&self) -> bool {
        all_neutral(&self.values())
            && self.curves.is_identity()
            && self
                .lut
                .as_ref()
                .is_none_or(|lut| lut.intensity.values().iter().all(|v| *v == 0.0))
    }

    /// Whether no setting is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value, _)| value.fixed().is_some())
            && self
                .lut
                .as_ref()
                .is_none_or(|lut| lut.intensity.fixed().is_some())
    }
}

/// Filters over a clip's picture, applied after its color correction in
/// the order they are listed. Every value can be animated, and the defaults
/// leave the picture as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// Makes fine detail crisper, from 0 to 4: `0.5` is gentle, `1` strong.
    /// Works on the picture's own pixels, before it is scaled.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub sharpen: Animated<f64>,
    /// Darkens the picture toward its corners, from 0 to 1: `1` turns them
    /// black.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub vignette: Animated<f64>,
    /// Softens the picture like a lens out of focus, from 0 to 0.5: a
    /// fraction of the canvas height at scale 1, in the same units as
    /// `shadow.blur`. A picture without transparency keeps its edges;
    /// text, shapes and pictures with transparency or rounded corners
    /// soften their outline too.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub blur: Animated<f64>,
}

impl Default for Effects {
    fn default() -> Self {
        Effects {
            sharpen: fixed_zero(),
            vignette: fixed_zero(),
            blur: fixed_zero(),
        }
    }
}

impl Effects {
    /// Each effect by name, with the value that leaves the picture as it is.
    pub fn values(&self) -> [(&'static str, &Animated<f64>, f64); 3] {
        [
            ("sharpen", &self.sharpen, 0.0),
            ("vignette", &self.vignette, 0.0),
            ("blur", &self.blur, 0.0),
        ]
    }

    fn values_mut(&mut self) -> [(&'static str, &mut Animated<f64>); 3] {
        [
            ("sharpen", &mut self.sharpen),
            ("vignette", &mut self.vignette),
            ("blur", &mut self.blur),
        ]
    }

    /// Whether it never changes the picture.
    pub fn is_neutral(&self) -> bool {
        all_neutral(&self.values())
    }

    /// Whether no effect is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value, _)| value.fixed().is_some())
    }
}

/// Whether every value, keyframes included, is the neutral one: then the
/// value is neutral at every moment.
fn all_neutral(values: &[(&'static str, &Animated<f64>, f64)]) -> bool {
    values
        .iter()
        .all(|(_, value, neutral)| value.values().iter().all(|v| v == neutral))
}

/// How a clip comes in from the one before it. `duration` is in seconds,
/// centred on the cut; the sound cross-fades over the same time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Transition {
    /// The pictures blend into each other.
    Dissolve { duration: f64 },
    /// The first picture fades to `color`, then the second fades in from it.
    Dip {
        duration: f64,
        #[serde(default = "black", skip_serializing_if = "is_black")]
        color: Color,
    },
    /// A straight edge moving in `direction` uncovers the second picture.
    Wipe {
        duration: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        direction: Direction,
    },
    /// The second picture slides in over the first, moving in `direction`.
    Slide {
        duration: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        direction: Direction,
    },
    /// The second picture pushes the first out, both moving in `direction`.
    Push {
        duration: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        direction: Direction,
    },
}

impl Transition {
    pub fn duration(&self) -> f64 {
        match self {
            Transition::Dissolve { duration }
            | Transition::Dip { duration, .. }
            | Transition::Wipe { duration, .. }
            | Transition::Slide { duration, .. }
            | Transition::Push { duration, .. } => *duration,
        }
    }

    /// `dissolve`, `wipe`, ….
    pub fn name(&self) -> &'static str {
        match self {
            Transition::Dissolve { .. } => "dissolve",
            Transition::Dip { .. } => "dip",
            Transition::Wipe { .. } => "wipe",
            Transition::Slide { .. } => "slide",
            Transition::Push { .. } => "push",
        }
    }
}

/// Which way a wipe's edge or a sliding picture moves on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Toward the left: the new picture comes in from the right.
    #[default]
    Left,
    Right,
    Up,
    Down,
}

/// A soft shadow cast by a clip's visible shape: the letters of text, the
/// outline of a shape, the rounded rectangle of a picture. Lengths are
/// fractions of the canvas height at scale 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub color: Color,
    /// From 0 to 1, before the clip's own opacity.
    #[serde(
        default = "default_shadow_opacity",
        skip_serializing_if = "is_default_shadow_opacity"
    )]
    pub opacity: f64,
    /// How far the shadow falls from the clip, `[right, down]`. It keeps
    /// this direction when the clip rotates.
    #[serde(
        default = "default_shadow_offset",
        skip_serializing_if = "is_default_shadow_offset"
    )]
    pub offset: [f64; 2],
    /// How soft its edge is, like the blur radius of a CSS shadow. 0 is a sharp copy of the shape.
    #[serde(
        default = "default_shadow_blur",
        skip_serializing_if = "is_default_shadow_blur"
    )]
    pub blur: f64,
}

fn default_shadow_opacity() -> f64 {
    0.5
}

fn is_default_shadow_opacity(opacity: &f64) -> bool {
    *opacity == default_shadow_opacity()
}

fn default_shadow_offset() -> [f64; 2] {
    [0.0, 0.01]
}

fn is_default_shadow_offset(offset: &[f64; 2]) -> bool {
    *offset == default_shadow_offset()
}

fn default_shadow_blur() -> f64 {
    0.01
}

fn is_default_shadow_blur(blur: &f64) -> bool {
    *blur == default_shadow_blur()
}

fn fixed_one() -> Animated<f64> {
    Animated::Fixed(1.0)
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

fn is_fixed_zero(value: &Animated<f64>) -> bool {
    *value == fixed_zero()
}

fn is_fixed_origin(value: &Animated<[f64; 2]>) -> bool {
    *value == fixed_origin()
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

/// How a clip's sound follows its `speed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Pitch {
    /// The sound is stretched in time and keeps its pitch, as editors do by
    /// default. Best between speeds 0.5 and 2.
    #[default]
    Keep,
    /// The sound is resampled, so its pitch rises and falls with the speed,
    /// like a tape played faster or slower.
    Shift,
}

/// How a clip's pictures follow its `speed` and its source's frame rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Frames {
    /// Each output frame shows the source frame on screen at its time:
    /// slow motion repeats frames and fast motion skips them.
    #[default]
    Nearest,
    /// Between two source frames, a mix of both weighted by how close
    /// each is; an output frame that spans several source frames (fast
    /// motion, a source with more frames per second) is their average,
    /// of at most 8. A time on a source frame shows that frame as it is.
    Blend,
}

impl Frames {
    pub fn name(self) -> &'static str {
        match self {
            Frames::Nearest => "nearest",
            Frames::Blend => "blend",
        }
    }
}

/// A value that either stays fixed or moves through keyframes:
/// `0.5`, or `[{"t": 0, "v": 0}, {"t": 1, "v": 1, "ease": "out"}]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Animated<T> {
    Fixed(T),
    /// Keyframes in increasing time order.
    Keys(Vec<Key<T>>),
}

/// The value an animated property has at one moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Key<T> {
    /// Seconds from the start of the clip. May be negative.
    pub t: f64,
    /// The value at that moment.
    pub v: T,
    /// How the value moves from this key to the next.
    #[serde(default, skip_serializing_if = "is_default")]
    pub ease: Ease,
}

/// The pace of the change between two keyframes: a named curve like
/// `"out_cubic"`, a cubic bezier `[x1, y1, x2, y2]` as in CSS
/// `cubic-bezier()`, a spring `{"kind": "spring", "bounce": 0.3}` or steps
/// `{"kind": "steps", "count": 4}`.
#[derive(Clone, Copy, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Ease {
    Curve(Curve),
    /// A cubic bezier from (0, 0) to (1, 1) through the control points
    /// (x1, y1) and (x2, y2), as CSS `cubic-bezier(x1, y1, x2, y2)`: x is
    /// the time between the keys, y how far the value has moved. x1 and x2
    /// are between 0 and 1; y1 and y2 below 0 or above 1 overshoot.
    Bezier([f64; 4]),
    Shaped(Shaped),
}

impl Default for Ease {
    fn default() -> Self {
        Ease::Curve(Curve::Linear)
    }
}

/// Written as the named curves always were (`Linear`, `InOut`, …) so that
/// cache keys made from it stay the same.
impl std::fmt::Debug for Ease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ease::Curve(curve) => curve.fmt(f),
            Ease::Bezier(points) => write!(f, "Bezier({points:?})"),
            Ease::Shaped(shaped) => shaped.fmt(f),
        }
    }
}

/// Told apart by the JSON value's type, for the clearest error from each.
impl<'de> Deserialize<'de> for Ease {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(_) => Curve::deserialize(value).map(Ease::Curve),
            serde_json::Value::Array(_) => <[f64; 4]>::deserialize(value).map(Ease::Bezier),
            serde_json::Value::Object(_) => Shaped::deserialize(value).map(Ease::Shaped),
            _ => {
                return Err(D::Error::custom(
                    r#"an ease is a name like "out_cubic", a cubic bezier [x1, y1, x2, y2], {"kind": "spring", "bounce": 0.3} or {"kind": "steps", "count": 4}"#,
                ));
            }
        }
        .map_err(D::Error::custom)
    }
}

/// A named easing curve. `in`, `out` and `in_out` are the cubic ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    /// Constant speed.
    #[default]
    Linear,
    /// Starts slowly (the same as `in_cubic`).
    In,
    /// Ends slowly (the same as `out_cubic`).
    Out,
    /// Starts and ends slowly (the same as `in_out_cubic`).
    InOut,
    /// Stays at this key's value, then jumps at the next key.
    Hold,
    InSine,
    OutSine,
    InOutSine,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    InQuart,
    OutQuart,
    InOutQuart,
    InQuint,
    OutQuint,
    InOutQuint,
    InExpo,
    OutExpo,
    InOutExpo,
    InCirc,
    OutCirc,
    InOutCirc,
    /// Pulls back a little before it starts: overshoots below the first key.
    InBack,
    /// Goes a little past the next key and comes back to it.
    OutBack,
    InOutBack,
    /// Winds up with growing oscillations: overshoots.
    InElastic,
    /// Springs past the next key and oscillates into it: overshoots.
    OutElastic,
    InOutElastic,
    /// Bounces off the first key's value, never past it.
    InBounce,
    /// Falls onto the next key's value and bounces on it, never past it.
    OutBounce,
    InOutBounce,
}

/// An ease with parameters, told apart by `kind`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shaped {
    /// A damped spring that arrives at the next key exactly at its time.
    Spring {
        /// From 0 (no overshoot: it glides in, critically damped) to 0.9
        /// (rings many times). 0.3 when left out.
        #[serde(default = "default_bounce", skip_serializing_if = "is_default_bounce")]
        bounce: f64,
    },
    /// Moves in `count` equal jumps, like CSS `steps(count)`, for
    /// stop-motion: it holds this key's value for the first 1/count of
    /// the time, then jumps 1/count of the way, and so on; the last jump
    /// lands on the next key at its time. `1` is `hold`.
    Steps { count: u32 },
}

fn default_bounce() -> f64 {
    0.3
}

fn is_default_bounce(value: &f64) -> bool {
    *value == default_bounce()
}

/// `ln(1000)`: a spring's motion decays by a factor of 1000 between its two keys.
const SPRING_SETTLE: f64 = 6.907_755_278_982_137;

/// Constants of the Penner / easings.net formulas.
const BACK: f64 = 1.70158;
const BACK_IN_OUT: f64 = BACK * 1.525;
const ELASTIC: f64 = 2.0 * std::f64::consts::PI / 3.0;
const ELASTIC_IN_OUT: f64 = 2.0 * std::f64::consts::PI / 4.5;

/// How a family of curves is laid out from its `in` curve.
#[derive(Clone, Copy)]
enum Side {
    In,
    /// `1 - in(1 - u)`.
    Out,
    /// `in(2u) / 2`, then `1 - in(2 - 2u) / 2`.
    InOut,
}

impl Curve {
    fn apply(self, progress: f64) -> f64 {
        use std::f64::consts::PI;
        let u = progress.clamp(0.0, 1.0);
        match self {
            Curve::Linear => return u,
            Curve::In | Curve::InCubic => return u * u * u,
            Curve::Out | Curve::OutCubic => return 1.0 - (1.0 - u).powi(3),
            Curve::InOut | Curve::InOutCubic if u < 0.5 => return 4.0 * u * u * u,
            Curve::InOut | Curve::InOutCubic => return 1.0 - (-2.0 * u + 2.0).powi(3) / 2.0,
            Curve::Hold => return 0.0,
            _ => {}
        }
        // The formulas below are a hair off at their ends.
        if u <= 0.0 {
            return 0.0;
        }
        if u >= 1.0 {
            return 1.0;
        }
        let half = u < 0.5;
        match self {
            Curve::InSine => 1.0 - (u * PI / 2.0).cos(),
            Curve::OutSine => (u * PI / 2.0).sin(),
            Curve::InOutSine => -((PI * u).cos() - 1.0) / 2.0,
            Curve::InQuad => u * u,
            Curve::OutQuad => 1.0 - (1.0 - u) * (1.0 - u),
            Curve::InOutQuad if half => 2.0 * u * u,
            Curve::InOutQuad => 1.0 - (-2.0 * u + 2.0).powi(2) / 2.0,
            Curve::InQuart => u.powi(4),
            Curve::OutQuart => 1.0 - (1.0 - u).powi(4),
            Curve::InOutQuart if half => 8.0 * u.powi(4),
            Curve::InOutQuart => 1.0 - (-2.0 * u + 2.0).powi(4) / 2.0,
            Curve::InQuint => u.powi(5),
            Curve::OutQuint => 1.0 - (1.0 - u).powi(5),
            Curve::InOutQuint if half => 16.0 * u.powi(5),
            Curve::InOutQuint => 1.0 - (-2.0 * u + 2.0).powi(5) / 2.0,
            Curve::InExpo => 2f64.powf(10.0 * u - 10.0),
            Curve::OutExpo => 1.0 - 2f64.powf(-10.0 * u),
            Curve::InOutExpo if half => 2f64.powf(20.0 * u - 10.0) / 2.0,
            Curve::InOutExpo => (2.0 - 2f64.powf(-20.0 * u + 10.0)) / 2.0,
            Curve::InCirc => 1.0 - (1.0 - u * u).sqrt(),
            Curve::OutCirc => (1.0 - (u - 1.0).powi(2)).sqrt(),
            Curve::InOutCirc if half => (1.0 - (1.0 - (2.0 * u).powi(2)).sqrt()) / 2.0,
            Curve::InOutCirc => ((1.0 - (-2.0 * u + 2.0).powi(2)).sqrt() + 1.0) / 2.0,
            Curve::InBack => (BACK + 1.0) * u * u * u - BACK * u * u,
            Curve::OutBack => 1.0 + (BACK + 1.0) * (u - 1.0).powi(3) + BACK * (u - 1.0).powi(2),
            Curve::InOutBack if half => {
                (2.0 * u).powi(2) * ((BACK_IN_OUT + 1.0) * 2.0 * u - BACK_IN_OUT) / 2.0
            }
            Curve::InOutBack => {
                ((2.0 * u - 2.0).powi(2) * ((BACK_IN_OUT + 1.0) * (u * 2.0 - 2.0) + BACK_IN_OUT)
                    + 2.0)
                    / 2.0
            }
            Curve::InElastic => -2f64.powf(10.0 * u - 10.0) * ((u * 10.0 - 10.75) * ELASTIC).sin(),
            Curve::OutElastic => 2f64.powf(-10.0 * u) * ((u * 10.0 - 0.75) * ELASTIC).sin() + 1.0,
            Curve::InOutElastic if half => {
                -(2f64.powf(20.0 * u - 10.0) * ((20.0 * u - 11.125) * ELASTIC_IN_OUT).sin()) / 2.0
            }
            Curve::InOutElastic => {
                2f64.powf(-20.0 * u + 10.0) * ((20.0 * u - 11.125) * ELASTIC_IN_OUT).sin() / 2.0
                    + 1.0
            }
            Curve::InBounce => 1.0 - out_bounce(1.0 - u),
            Curve::OutBounce => out_bounce(u),
            Curve::InOutBounce if half => (1.0 - out_bounce(1.0 - 2.0 * u)) / 2.0,
            Curve::InOutBounce => (1.0 + out_bounce(2.0 * u - 1.0)) / 2.0,
            Curve::Linear
            | Curve::In
            | Curve::Out
            | Curve::InOut
            | Curve::Hold
            | Curve::InCubic
            | Curve::OutCubic
            | Curve::InOutCubic => unreachable!(),
        }
    }

    fn area(self, progress: f64) -> f64 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Curve::Linear => return u * u / 2.0,
            Curve::In | Curve::InCubic => return u.powi(4) / 4.0,
            Curve::Out | Curve::OutCubic => return u - (1.0 - (1.0 - u).powi(4)) / 4.0,
            Curve::InOut | Curve::InOutCubic if u < 0.5 => return u.powi(4),
            Curve::InOut | Curve::InOutCubic => return u - 0.5 + (2.0 - 2.0 * u).powi(4) / 16.0,
            Curve::Hold => return 0.0,
            Curve::InElastic | Curve::OutElastic | Curve::InOutElastic => {
                return integrate(|s| self.apply(s), u);
            }
            _ => {}
        }
        // The area under each family's `in` curve from 0 to `x`.
        let (side, of_in): (Side, fn(f64) -> f64) = match self {
            Curve::InSine => (Side::In, |x| {
                x - 2.0 / std::f64::consts::PI * (x * std::f64::consts::PI / 2.0).sin()
            }),
            Curve::OutSine => (Side::Out, |x| {
                x - 2.0 / std::f64::consts::PI * (x * std::f64::consts::PI / 2.0).sin()
            }),
            Curve::InOutSine => (Side::InOut, |x| {
                x - 2.0 / std::f64::consts::PI * (x * std::f64::consts::PI / 2.0).sin()
            }),
            Curve::InQuad => (Side::In, |x| x.powi(3) / 3.0),
            Curve::OutQuad => (Side::Out, |x| x.powi(3) / 3.0),
            Curve::InOutQuad => (Side::InOut, |x| x.powi(3) / 3.0),
            Curve::InQuart => (Side::In, |x| x.powi(5) / 5.0),
            Curve::OutQuart => (Side::Out, |x| x.powi(5) / 5.0),
            Curve::InOutQuart => (Side::InOut, |x| x.powi(5) / 5.0),
            Curve::InQuint => (Side::In, |x| x.powi(6) / 6.0),
            Curve::OutQuint => (Side::Out, |x| x.powi(6) / 6.0),
            Curve::InOutQuint => (Side::InOut, |x| x.powi(6) / 6.0),
            Curve::InExpo => (Side::In, area_in_expo),
            Curve::OutExpo => (Side::Out, area_in_expo),
            Curve::InOutExpo => (Side::InOut, area_in_expo),
            Curve::InCirc => (Side::In, area_in_circ),
            Curve::OutCirc => (Side::Out, area_in_circ),
            Curve::InOutCirc => (Side::InOut, area_in_circ),
            Curve::InBack => (Side::In, |x| area_in_back(BACK, x)),
            Curve::OutBack => (Side::Out, |x| area_in_back(BACK, x)),
            Curve::InOutBack => (Side::InOut, |x| area_in_back(BACK_IN_OUT, x)),
            Curve::InBounce => (Side::In, area_in_bounce),
            Curve::OutBounce => (Side::Out, area_in_bounce),
            Curve::InOutBounce => (Side::InOut, area_in_bounce),
            _ => unreachable!(),
        };
        match side {
            Side::In => of_in(u),
            Side::Out => u - (of_in(1.0) - of_in(1.0 - u)),
            Side::InOut if u < 0.5 => of_in(2.0 * u) / 4.0,
            Side::InOut => u - 0.5 + of_in(2.0 - 2.0 * u) / 4.0,
        }
    }

    fn overshoots(self) -> bool {
        matches!(
            self,
            Curve::InBack
                | Curve::OutBack
                | Curve::InOutBack
                | Curve::InElastic
                | Curve::OutElastic
                | Curve::InOutElastic
        )
    }
}

/// easings.net's `easeOutBounce`.
fn out_bounce(x: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if x < 1.0 / D {
        N * x * x
    } else if x < 2.0 / D {
        N * (x - 1.5 / D).powi(2) + 0.75
    } else if x < 2.5 / D {
        N * (x - 2.25 / D).powi(2) + 0.9375
    } else {
        N * (x - 2.625 / D).powi(2) + 0.984375
    }
}

/// The area under [`out_bounce`] from 0 to `x`, parabola by parabola.
fn area_out_bounce(x: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    // Each piece: where it starts, its vertex and its height there.
    let pieces = [
        (0.0, 0.0, 0.0),
        (1.0 / D, 1.5 / D, 0.75),
        (2.0 / D, 2.25 / D, 0.9375),
        (2.5 / D, 2.625 / D, 0.984375),
    ];
    let mut area = 0.0;
    for (i, &(from, vertex, height)) in pieces.iter().enumerate() {
        let to = pieces.get(i + 1).map_or(1.0, |next| next.0).min(x);
        if to <= from {
            break;
        }
        area += N / 3.0 * ((to - vertex).powi(3) - (from - vertex).powi(3)) + height * (to - from);
    }
    area
}

fn area_in_bounce(x: f64) -> f64 {
    x - (area_out_bounce(1.0) - area_out_bounce(1.0 - x))
}

fn area_in_expo(x: f64) -> f64 {
    (2f64.powf(10.0 * x - 10.0) - 2f64.powi(-10)) / (10.0 * std::f64::consts::LN_2)
}

fn area_in_circ(x: f64) -> f64 {
    x - (x * (1.0 - x * x).max(0.0).sqrt() + x.asin()) / 2.0
}

fn area_in_back(c: f64, x: f64) -> f64 {
    (c + 1.0) * x.powi(4) / 4.0 - c * x.powi(3) / 3.0
}

/// The integral of `f` from 0 to `u` (0 to 1) by five-point Gauss–Legendre
/// on panels of 1/64 laid from 0, the last one cut short at `u`: a fixed
/// scheme, so it gives the same sum everywhere, exact to about 1e-12 for
/// smooth curves; the kink of an `in_out` curve falls on a panel's edge.
fn integrate(f: impl Fn(f64) -> f64, u: f64) -> f64 {
    const PANELS: f64 = 64.0;
    const NODES: [(f64, f64); 5] = [
        (0.0, 0.568_888_888_888_888_9),
        (-0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (-0.906_179_845_938_664, 0.236_926_885_056_189_1),
        (0.906_179_845_938_664, 0.236_926_885_056_189_1),
    ];
    let panel = |from: f64, to: f64| {
        let (middle, half) = ((from + to) / 2.0, (to - from) / 2.0);
        half * NODES
            .iter()
            .map(|&(x, weight)| weight * f(middle + half * x))
            .sum::<f64>()
    };
    let whole = (u * PANELS).floor().clamp(0.0, PANELS) as usize;
    let mut area: f64 = (0..whole)
        .map(|k| panel(k as f64 / PANELS, (k + 1) as f64 / PANELS))
        .sum();
    let start = whole as f64 / PANELS;
    if u > start {
        area += panel(start, u);
    }
    area
}

/// The `t` at which the bezier's x reaches `x`: Newton's method from `x`,
/// and bisection when that does not settle. Only arithmetic, so it gives
/// the same answer on every machine.
fn bezier_t([x1, _, x2, _]: [f64; 4], x: f64) -> f64 {
    let c = 3.0 * x1;
    let b = 3.0 * (x2 - x1) - c;
    let a = 1.0 - c - b;
    let at = |t: f64| ((a * t + b) * t + c) * t;
    let mut t = x;
    for _ in 0..8 {
        let error = at(t) - x;
        if error.abs() < 1e-14 {
            return t;
        }
        let slope = (3.0 * a * t + 2.0 * b) * t + c;
        if slope.abs() < 1e-9 {
            break;
        }
        t -= error / slope;
        if !(0.0..=1.0).contains(&t) {
            break;
        }
    }
    // x rises with t, since x1 and x2 are between 0 and 1.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..80 {
        let middle = (low + high) / 2.0;
        if at(middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

fn bezier_y([_, y1, _, y2]: [f64; 4], t: f64) -> f64 {
    let c = 3.0 * y1;
    let b = 3.0 * (y2 - y1) - c;
    let a = 1.0 - c - b;
    ((a * t + b) * t + c) * t
}

fn bezier(points: [f64; 4], u: f64) -> f64 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    bezier_y(points, bezier_t(points, u))
}

/// The area under a bezier up to `u`: ∫ y dx = ∫ y(t) x'(t) dt up to the
/// `t` of `u`, a polynomial of degree 5, which three-point Gauss–Legendre
/// integrates exactly.
fn bezier_area(points: [f64; 4], u: f64) -> f64 {
    let [x1, _, x2, _] = points;
    let end = if u >= 1.0 { 1.0 } else { bezier_t(points, u) };
    let c = 3.0 * x1;
    let b = 3.0 * (x2 - x1) - c;
    let a = 1.0 - c - b;
    let slope = |t: f64| (3.0 * a * t + 2.0 * b) * t + c;
    let half = end / 2.0;
    let node = (0.6f64).sqrt();
    let f = |t: f64| bezier_y(points, t) * slope(t);
    half * (5.0 / 9.0 * f(half - half * node)
        + 8.0 / 9.0 * f(half)
        + 5.0 / 9.0 * f(half + half * node))
}

/// A spring released from the first key toward the next with no speed,
/// critically damped at bounce 0 and less damped above (damping ratio
/// `1 - bounce`). Its stiffness is set so that its motion has decayed by a
/// factor of 1000 at the next key; what little is left is spread evenly
/// over the segment, so it arrives exactly then.
fn spring(bounce: f64, u: f64) -> f64 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let free = |u: f64| {
        let damping = 1.0 - bounce;
        // damping × natural frequency is the decay rate.
        let omega = SPRING_SETTLE / damping;
        if bounce <= 0.0 {
            1.0 - (1.0 + omega * u) * (-omega * u).exp()
        } else {
            let ringing = omega * (1.0 - damping * damping).sqrt();
            1.0 - (-SPRING_SETTLE * u).exp()
                * ((ringing * u).cos() + SPRING_SETTLE / ringing * (ringing * u).sin())
        }
    };
    free(u) + u * (1.0 - free(1.0))
}

impl Ease {
    /// Maps progress between two keys (0–1) to how far the value has moved:
    /// 0 at the first key, 1 at the next (0 for `hold`).
    pub fn apply(self, progress: f64) -> f64 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Ease::Curve(curve) => curve.apply(progress),
            Ease::Bezier(points) => bezier(points, u),
            Ease::Shaped(Shaped::Spring { bounce }) => spring(bounce, u),
            Ease::Shaped(Shaped::Steps { count }) => {
                let count = count.max(1) as f64;
                (u * count).floor() / count
            }
        }
    }

    /// The area under the curve from 0 to `progress`.
    fn area(self, progress: f64) -> f64 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Ease::Curve(curve) => curve.area(progress),
            Ease::Bezier(points) => bezier_area(points, u),
            Ease::Shaped(Shaped::Spring { bounce }) => integrate(|s| spring(bounce, s), u),
            Ease::Shaped(Shaped::Steps { count }) => {
                let count = count.max(1) as f64;
                let k = (u * count).floor().min(count);
                k * (k - 1.0) / (2.0 * count * count) + k / count * (u - k / count)
            }
        }
    }

    /// How it is written in short: `out_back`, `bezier(0.2,0.8,0.2,1)`,
    /// `spring(0.3)` or `steps(4)`.
    pub fn name(self) -> String {
        match self {
            Ease::Curve(curve) => match serde_json::to_value(curve) {
                Ok(serde_json::Value::String(name)) => name,
                _ => unreachable!("a curve is written as its name"),
            },
            Ease::Bezier(points) => format!("bezier({})", points.map(|v| v.to_string()).join(",")),
            Ease::Shaped(Shaped::Spring { bounce }) => format!("spring({bounce})"),
            Ease::Shaped(Shaped::Steps { count }) => format!("steps({count})"),
        }
    }

    /// Whether the value can go beyond the two keys it moves between.
    pub fn overshoots(self) -> bool {
        match self {
            Ease::Curve(curve) => curve.overshoots(),
            Ease::Bezier([_, y1, _, y2]) => {
                !((0.0..=1.0).contains(&y1) && (0.0..=1.0).contains(&y2))
            }
            Ease::Shaped(Shaped::Spring { bounce }) => bounce > 0.0,
            Ease::Shaped(Shaped::Steps { .. }) => false,
        }
    }

    /// Why the ease is unusable, if it is.
    fn problem(self) -> Option<&'static str> {
        match self {
            Ease::Curve(_) => None,
            Ease::Bezier(points) if points.iter().any(|v| !v.is_finite()) => {
                Some("has a cubic bezier ease with a number that is not finite")
            }
            Ease::Bezier([x1, _, x2, _])
                if !((0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2)) =>
            {
                Some("has a cubic bezier ease [x1, y1, x2, y2] whose x1 or x2 is outside 0 to 1")
            }
            Ease::Bezier(_) => None,
            Ease::Shaped(Shaped::Spring { bounce }) if !(0.0..=0.9).contains(&bounce) => {
                Some("has a spring ease whose bounce is not between 0 and 0.9")
            }
            Ease::Shaped(Shaped::Steps { count: 0 }) => {
                Some("has a steps ease with a count of 0; use 1 or more")
            }
            Ease::Shaped(_) => None,
        }
    }
}

/// Values that can be interpolated.
pub trait Blend: Copy {
    fn blend(self, other: Self, amount: f64) -> Self;
    /// The numbers that make up the value.
    fn components(&self) -> Vec<f64>;
}

impl Blend for f64 {
    fn blend(self, other: f64, amount: f64) -> f64 {
        self + (other - self) * amount
    }

    fn components(&self) -> Vec<f64> {
        vec![*self]
    }
}

impl Blend for [f64; 2] {
    fn blend(self, other: [f64; 2], amount: f64) -> [f64; 2] {
        [
            self[0].blend(other[0], amount),
            self[1].blend(other[1], amount),
        ]
    }

    fn components(&self) -> Vec<f64> {
        self.to_vec()
    }
}

impl Blend for [f64; 4] {
    fn blend(self, other: [f64; 4], amount: f64) -> [f64; 4] {
        std::array::from_fn(|i| self[i].blend(other[i], amount))
    }

    fn components(&self) -> Vec<f64> {
        self.to_vec()
    }
}

/// Channel by channel, on the `#rrggbb` values as they are written; an
/// ease that overshoots stops each channel at 0 and 255.
impl Blend for Color {
    fn blend(self, other: Color, amount: f64) -> Color {
        Color(std::array::from_fn(|i| {
            (self.0[i] as f64)
                .blend(other.0[i] as f64, amount)
                .round()
                .clamp(0.0, 255.0) as u8
        }))
    }

    fn components(&self) -> Vec<f64> {
        self.0.iter().map(|&channel| channel as f64).collect()
    }
}

impl Animated<f64> {
    /// The value added up from the start of the clip to `seconds` after it
    /// (negative before): for a speed, the seconds of source played.
    pub fn integral(&self, seconds: f64) -> f64 {
        let keys = match self {
            Animated::Fixed(value) => return value * seconds,
            Animated::Keys(keys) => keys,
        };
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return 0.0;
        };
        // From the first key to `t`.
        let upto = |t: f64| {
            if t <= first.t {
                return (t - first.t) * first.v;
            }
            let mut area = 0.0;
            for pair in keys.windows(2) {
                let (from, to) = (&pair[0], &pair[1]);
                let span = to.t - from.t;
                let progress = ((t - from.t) / span).clamp(0.0, 1.0);
                area += span * (from.v * progress + (to.v - from.v) * from.ease.area(progress));
                if t <= to.t {
                    return area;
                }
            }
            area + (t - last.t) * last.v
        };
        upto(seconds) - upto(0.0)
    }

    /// Whether a speed plays its source backwards: its values are below 0.
    pub fn reverses(&self) -> bool {
        match self {
            Animated::Fixed(value) => *value < 0.0,
            Animated::Keys(keys) => keys.iter().any(|key| key.v < 0.0),
        }
    }

    /// The same animation with every value made positive: for a speed,
    /// how fast it goes through its source whichever way it goes.
    pub fn magnitude(&self) -> Self {
        match self {
            Animated::Fixed(value) => Animated::Fixed(value.abs()),
            Animated::Keys(keys) => Animated::Keys(
                keys.iter()
                    .map(|key| Key {
                        v: key.v.abs(),
                        ..key.clone()
                    })
                    .collect(),
            ),
        }
    }

    /// The seconds from the start of the clip at which [`Self::integral`]
    /// reaches `total`. Every value must be above 0.
    pub fn seconds_for(&self, total: f64) -> f64 {
        if let Animated::Fixed(value) = self {
            return total / value;
        }
        let values = self.values();
        let slowest = values.iter().copied().fold(f64::INFINITY, f64::min);
        let fastest = values.iter().copied().fold(0.0, f64::max);
        let (mut low, mut high) = match total >= 0.0 {
            true => (total / fastest, total / slowest),
            false => (total / slowest, total / fastest),
        };
        for _ in 0..64 {
            let middle = (low + high) / 2.0;
            match self.integral(middle) < total {
                true => low = middle,
                false => high = middle,
            }
        }
        (low + high) / 2.0
    }
}

impl<T: Blend> Animated<T> {
    /// The value `seconds` after the start of the clip. Before the first key
    /// and after the last, the value holds. `None` only without any key.
    pub fn at(&self, seconds: f64) -> Option<T> {
        let keys = match self {
            Animated::Fixed(value) => return Some(*value),
            Animated::Keys(keys) => keys,
        };
        let next = keys.partition_point(|key| key.t <= seconds);
        match (
            next.checked_sub(1).map(|index| &keys[index]),
            keys.get(next),
        ) {
            (Some(from), Some(to)) => Some(
                from.v
                    .blend(to.v, from.ease.apply((seconds - from.t) / (to.t - from.t))),
            ),
            (Some(only), None) | (None, Some(only)) => Some(only.v),
            (None, None) => None,
        }
    }

    /// The value, when it never changes.
    pub fn fixed(&self) -> Option<T> {
        match self {
            Animated::Fixed(value) => Some(*value),
            Animated::Keys(_) => None,
        }
    }

    /// Every value the property is set to.
    pub fn values(&self) -> Vec<T> {
        match self {
            Animated::Fixed(value) => vec![*value],
            Animated::Keys(keys) => keys.iter().map(|key| key.v).collect(),
        }
    }

    /// Why the animation is unusable, if it is.
    pub fn problem(&self) -> Option<&'static str> {
        let Animated::Keys(keys) = self else {
            return None;
        };
        if keys.is_empty() {
            Some("needs at least one keyframe")
        } else if keys.iter().any(|key| !key.t.is_finite()) {
            Some("has a keyframe without a finite time")
        } else if keys.windows(2).any(|pair| pair[1].t <= pair[0].t) {
            Some("keyframes must be in increasing time order")
        } else {
            keys.iter().find_map(|key| key.ease.problem())
        }
    }

    /// Whether the value can go beyond its keys somewhere: some key eases
    /// into the next with an overshooting curve.
    pub fn overshoots(&self) -> bool {
        match self {
            Animated::Fixed(_) => false,
            Animated::Keys(keys) => keys.windows(2).any(|pair| pair[0].ease.overshoots()),
        }
    }

    /// Every value the property is set to and, between keys whose ease
    /// overshoots, 63 more along the way, closely enough to find how far
    /// it goes.
    pub fn swept(&self) -> Vec<T> {
        let Animated::Keys(keys) = self else {
            return self.values();
        };
        let mut out = Vec::new();
        for (index, key) in keys.iter().enumerate() {
            out.push(key.v);
            if let Some(next) = keys.get(index + 1)
                && key.ease.overshoots()
            {
                out.extend((1..64).map(|n| key.v.blend(next.v, key.ease.apply(n as f64 / 64.0))));
            }
        }
        out
    }

    fn shift(&mut self, seconds: f64) {
        if let Animated::Keys(keys) = self {
            keys.iter_mut()
                .for_each(|key| key.t = ((key.t + seconds) * 1e6).round() / 1e6);
        }
    }
}

/// Text drawn on the canvas, centered on the clip's `position`.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// The words to show. Line breaks are kept; long lines wrap. May be
    /// left out when `words` is given: the words are then shown one after
    /// the other, separated by a space (a line break after a word whose
    /// text ends with one).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    /// Letter height as a fraction of the canvas height.
    #[serde(
        default = "default_text_size",
        skip_serializing_if = "is_default_text_size"
    )]
    pub size: f64,
    /// Can be animated.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: Animated<Color>,
    /// A .ttf or .otf file, relative to the project file. A system sans-serif font when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub align: Align,
    /// Widest a line may be before wrapping, as a fraction of the canvas width.
    #[serde(
        default = "default_max_width",
        skip_serializing_if = "is_default_max_width"
    )]
    pub max_width: f64,
    /// Color of a box drawn behind the text, for legibility over footage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// How opaque that box is, from 0 to 1.
    #[serde(
        default = "default_background_opacity",
        skip_serializing_if = "is_default_background_opacity"
    )]
    pub background_opacity: f64,
    /// Width of a contour around the letters, as a fraction of the letter
    /// height: `0.15` is a thick one. None when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub outline: f64,
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub outline_color: Color,
    /// A part of `content` drawn in `highlight_color`, such as the key word
    /// of a title. Matched exactly, at its first occurrence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    #[serde(default = "yellow", skip_serializing_if = "is_yellow")]
    pub highlight_color: Color,
    /// Distance from one line to the next as a multiple of `size`, like CSS
    /// `line-height`. The font's own spacing when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f64>,
    /// Parts of the text with a style of their own and, for captions, the
    /// time each is said. Each word is found in `content` after the one
    /// before it, so they come in the order of the text; parts of
    /// `content` between them keep the text's own style. With times, every
    /// word must have both `start` and `end`, and `karaoke` styles them as
    /// they are said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
    /// Styles the words by when they are said: the one being said, those
    /// already said and those still to come. Needs `words` with times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub karaoke: Option<Karaoke>,
}

/// Written like the derived one, with `words` and `karaoke` only when set,
/// so text without them describes itself as it always has (render cache
/// keys are made of it).
impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Text");
        out.field("content", &self.content)
            .field("size", &self.size)
            .field("color", &self.color)
            .field("font", &self.font)
            .field("align", &self.align)
            .field("max_width", &self.max_width)
            .field("background", &self.background)
            .field("background_opacity", &self.background_opacity)
            .field("outline", &self.outline)
            .field("outline_color", &self.outline_color)
            .field("highlight", &self.highlight)
            .field("highlight_color", &self.highlight_color)
            .field("line_height", &self.line_height);
        if !self.words.is_empty() {
            out.field("words", &self.words);
        }
        if let Some(karaoke) = &self.karaoke {
            out.field("karaoke", karaoke);
        }
        out.finish()
    }
}

impl Text {
    /// Whether its words say when they are said.
    pub fn is_timed(&self) -> bool {
        self.words.iter().any(|word| word.start.is_some())
    }

    /// The text as drawn: `content`, or the words one after the other.
    pub fn shown(&self) -> std::borrow::Cow<'_, str> {
        match self.content.is_empty() && !self.words.is_empty() {
            true => joined(&self.words).into(),
            false => self.content.as_str().into(),
        }
    }

    /// Where each word is in [`Text::shown`], in order, or the index of the
    /// first word that is not there.
    pub fn word_ranges(&self) -> Result<Vec<std::ops::Range<usize>>, usize> {
        let shown = self.shown();
        let mut ranges = Vec::with_capacity(self.words.len());
        let mut from = 0;
        for (index, word) in self.words.iter().enumerate() {
            let wanted = word.text.trim();
            if wanted.is_empty() {
                return Err(index);
            }
            let at = shown[from..].find(wanted).ok_or(index)? + from;
            ranges.push(at..at + wanted.len());
            from = at + wanted.len();
        }
        Ok(ranges)
    }

    /// The part of the text each timed word stands for: from where it
    /// begins up to where the next begins, so punctuation and spaces after
    /// a word go with it; the first also takes anything before it.
    pub fn word_owners(&self) -> Vec<std::ops::Range<usize>> {
        let Ok(ranges) = self.word_ranges() else {
            return Vec::new();
        };
        let length = self.shown().len();
        (0..ranges.len())
            .map(|index| {
                let start = if index == 0 { 0 } else { ranges[index].start };
                let end = ranges.get(index + 1).map_or(length, |next| next.start);
                start..end
            })
            .collect()
    }

    /// After an edit made the clip `duration` seconds long, with the word
    /// times already moved: keeps the timed words whose middle is inside
    /// the clip (a word cut through goes with the part that has more of
    /// it), and cuts `content` to what they stand for. `false` when the
    /// text had timed words and none are left.
    pub fn keep_words_within(&mut self, duration: f64) -> bool {
        if !self.is_timed() {
            return true;
        }
        let inside = |word: &Word| {
            let middle = (word.start.unwrap_or(0.0) + word.end.unwrap_or(0.0)) / 2.0;
            (0.0..duration).contains(&middle)
        };
        let kept: Vec<usize> = (0..self.words.len())
            .filter(|&index| inside(&self.words[index]))
            .collect();
        if kept.len() == self.words.len() {
            return true;
        }
        if kept.is_empty() {
            return false;
        }
        if !self.content.is_empty() {
            let owners = self.word_owners();
            if let (Some(first), Some(last)) = (
                kept.first().and_then(|&i| owners.get(i)),
                kept.last().and_then(|&i| owners.get(i)),
            ) {
                // Not the part before the first word unless it is kept.
                let start = match kept[0] {
                    0 => first.start,
                    index => self.word_ranges().map_or(first.start, |r| r[index].start),
                };
                self.content = self.content[start..last.end].trim().to_string();
            }
        }
        let words = std::mem::take(&mut self.words);
        self.words = words
            .into_iter()
            .enumerate()
            .filter(|(index, _)| kept.contains(index))
            .map(|(_, word)| word)
            .collect();
        true
    }

    /// The same text with the times of its words left out: what it looks
    /// like, apart from how far its words have got.
    pub fn without_times(&self) -> Text {
        let mut text = self.clone();
        for word in &mut text.words {
            (word.start, word.end) = (None, None);
        }
        text
    }

    fn shift_words(&mut self, seconds: f64) {
        let moved = |time: &mut Option<f64>| {
            if let Some(time) = time {
                *time = ((*time + seconds) * 1e6).round() / 1e6;
            }
        };
        for word in &mut self.words {
            moved(&mut word.start);
            moved(&mut word.end);
        }
    }
}

/// The words one after the other: a space between two, or a line break
/// when the first ends with one.
pub fn joined(words: &[Word]) -> String {
    let mut out = String::new();
    for word in words {
        let text = word.text.trim();
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push(' ');
        }
        out.push_str(text);
        if word.text.trim_start().ends_with('\n') {
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// A part of a text clip's words: one word of a caption with the time it
/// is said, or any part with a style of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Word {
    /// As it is written in `content`, matched exactly. A text that ends
    /// with a line break (`"world\n"`) ends its line when `content` is
    /// left out.
    pub text: String,
    /// Seconds from the start of the clip when it begins to be said, like
    /// the time of a keyframe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    /// Seconds from the start of the clip when it has been said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// Its letters' color instead of the text's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Its letter height as a multiple of the text's `size`.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub size: f64,
    /// Color of a rounded box behind just this part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
}

/// How a caption's words look as they are said. `{}` draws the word being
/// said in yellow and the others in the text's color.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Karaoke {
    /// Letters of the word being said, over any color of its own.
    #[serde(default = "yellow", skip_serializing_if = "is_yellow")]
    pub active_color: Color,
    /// Color of a rounded box behind the word being said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_background: Option<Color>,
    /// Size of the word being said, as a multiple of its own, from 0.5 to
    /// 2. It grows about its middle without moving the other words.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub active_scale: f64,
    /// Letters of the words already said; the text's color when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken_color: Option<Color>,
    /// Letters of the words still to come; the text's color when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unspoken_color: Option<Color>,
    /// Opacity of the words still to come, from 0 (hidden: the line builds
    /// up word by word) to 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub unspoken_opacity: f64,
    /// How each word comes in when it starts to be said: `pop` grows it
    /// from half its size with a little overshoot, `fade` fades it in.
    /// Words with an entrance are hidden until then.
    #[serde(default, skip_serializing_if = "is_default")]
    pub entrance: Entrance,
    /// Seconds the entrance takes.
    #[serde(
        default = "default_entrance_duration",
        skip_serializing_if = "is_default_entrance_duration"
    )]
    pub entrance_duration: f64,
}

impl Default for Karaoke {
    fn default() -> Self {
        Karaoke {
            active_color: yellow(),
            active_background: None,
            active_scale: 1.0,
            spoken_color: None,
            unspoken_color: None,
            unspoken_opacity: 1.0,
            entrance: Entrance::None,
            entrance_duration: default_entrance_duration(),
        }
    }
}

/// How a caption's word comes in when it starts to be said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Entrance {
    /// It is simply there.
    #[default]
    None,
    /// Grows from half its size, a little past its own and back.
    Pop,
    /// Fades in.
    Fade,
}

fn default_entrance_duration() -> f64 {
    0.15
}

fn is_default_entrance_duration(seconds: &f64) -> bool {
    *seconds == default_entrance_duration()
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn yellow() -> Color {
    Color([0xff, 0xd4, 0x00])
}

fn is_yellow(color: &Color) -> bool {
    *color == yellow()
}

fn black() -> Color {
    Color([0, 0, 0])
}

fn is_black(color: &Color) -> bool {
    *color == black()
}

fn default_text_size() -> f64 {
    0.06
}

fn is_default_text_size(size: &f64) -> bool {
    *size == default_text_size()
}

fn default_max_width() -> f64 {
    0.9
}

fn is_default_max_width(width: &f64) -> bool {
    *width == default_max_width()
}

fn default_background_opacity() -> f64 {
    0.6
}

fn is_default_background_opacity(opacity: &f64) -> bool {
    *opacity == default_background_opacity()
}

fn white() -> Animated<Color> {
    Animated::Fixed(Color([255, 255, 255]))
}

fn is_white(color: &Animated<Color>) -> bool {
    *color == white()
}

/// A filled shape: a rectangle, an ellipse, a regular polygon, a star, a
/// line, an arrow or an SVG path, in one color or a gradient.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: ShapeKind,
    /// Width and height as fractions of the canvas width and height:
    /// `[1, 0.2]` is a band across the whole picture. Required for `rect`,
    /// `ellipse`, `polygon`, `star` and `path`, which are centered on the
    /// clip's `position`; a `polygon`, a `star` and a `path` keep their
    /// proportions and are as large as fits.
    #[serde(default, skip_serializing_if = "is_default")]
    pub size: [f64; 2],
    /// Can be animated.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: Animated<Color>,
    /// Fills the shape with a gradient instead of `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    /// Corner rounding of a rectangle, a polygon or a star, as a fraction
    /// of the canvas height.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub radius: f64,
    /// Width of a border drawn inside the shape's edge, as a fraction of
    /// the canvas height. None when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub outline: f64,
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub outline_color: Color,
    /// The points a `line` or an `arrow` goes through, two or more, in the
    /// coordinates of `position`: `[-1, -1]` is the top-left corner of the
    /// canvas and `[1, 1]` the bottom-right one. The clip's `position`
    /// moves them all. An arrow points at the last one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    /// Thickness of a `line` or an `arrow`, as a fraction of the canvas
    /// height.
    #[serde(
        default = "default_line_width",
        skip_serializing_if = "is_default_line_width"
    )]
    pub width: f64,
    /// What a `path` draws: SVG path data, the `d` of a `<path>`, filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The part of the path's own coordinates that `size` holds, as
    /// `[x, y, width, height]`, like the `viewBox` of an SVG. The box
    /// around the path when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<[f64; 4]>,
    /// Which parts of a `path` that overlaps itself are filled.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fill_rule: FillRule,
    /// How many sides a `polygon` has (default 6), or how many points a
    /// `star` has (default 5). 3 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<u32>,
    /// How far a `star`'s inner corners are from its middle, as a fraction
    /// of its points' distance: small is spiky. Default 0.4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<f64>,
}

/// Written like the derived one, with `gradient`, `sides` and `inner`
/// only when set, so shapes without them describe themselves as they
/// always have (render cache keys are made of it).
impl std::fmt::Debug for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Shape");
        out.field("kind", &self.kind)
            .field("size", &self.size)
            .field("color", &self.color)
            .field("radius", &self.radius)
            .field("outline", &self.outline)
            .field("outline_color", &self.outline_color)
            .field("points", &self.points)
            .field("width", &self.width)
            .field("path", &self.path)
            .field("view", &self.view)
            .field("fill_rule", &self.fill_rule);
        if let Some(gradient) = &self.gradient {
            out.field("gradient", gradient);
        }
        if let Some(sides) = &self.sides {
            out.field("sides", sides);
        }
        if let Some(inner) = &self.inner {
            out.field("inner", inner);
        }
        out.finish()
    }
}

impl Shape {
    /// Whether its color or gradient stays as it is for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.color.fixed().is_some() && self.gradient.as_ref().is_none_or(Gradient::is_fixed)
    }

    /// Whether `color` was set to something other than its default.
    pub fn has_color(&self) -> bool {
        !is_white(&self.color)
    }

    /// The sides of a polygon or the points of a star.
    pub fn corners(&self) -> u32 {
        self.sides.unwrap_or(match self.kind {
            ShapeKind::Star => 5,
            _ => 6,
        })
    }

    /// A star's inner corners' distance from its middle, relative to its points'.
    pub fn inner_ratio(&self) -> f64 {
        self.inner.unwrap_or(0.4)
    }
}

fn default_line_width() -> f64 {
    0.01
}

fn is_default_line_width(width: &f64) -> bool {
    *width == default_line_width()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    /// A stroke through `points`, with round ends and corners.
    Line,
    /// A line with a head at its last point.
    Arrow,
    /// The filled outline of `path`.
    Path,
    /// A regular polygon with `sides` sides, a corner at the top.
    Polygon,
    /// A star with `sides` points, one at the top.
    Star,
}

/// Which parts of a path that overlaps itself are inside it, as in SVG.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FillRule {
    /// An outline drawn the other way round inside another cuts a hole.
    #[default]
    Nonzero,
    /// Every outline inside another cuts a hole.
    Evenodd,
}

/// Shows only the part of a clip's picture that lies inside a shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: MaskKind,
    /// Width and height as fractions of the picture's: `[1, 1]`, the
    /// default, reaches its four sides. A `path` keeps its proportions and
    /// is as large as fits. Can be animated.
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub size: Animated<[f64; 2]>,
    /// Center offset from the picture's center: `[1, 1]` is its
    /// bottom-right corner. Can be animated.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub position: Animated<[f64; 2]>,
    /// Corner rounding of a `rect`, as a fraction of the picture's height.
    /// Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub radius: Animated<f64>,
    /// Width of a soft edge, as a fraction of the picture's height. The
    /// edge is sharp when 0. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub feather: Animated<f64>,
    /// The outline of a `path`: SVG path data, the `d` of a `<path>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The part of the path's own coordinates that `size` holds, as
    /// `[x, y, width, height]`. The box around the path when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fill_rule: FillRule,
    /// Shows what lies outside the shape instead: the shape cuts a hole.
    #[serde(default, skip_serializing_if = "is_default")]
    pub invert: bool,
}

impl Mask {
    /// Whether it stays as it is for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.size.fixed().is_some()
            && self.position.fixed().is_some()
            && self.radius.fixed().is_some()
            && self.feather.fixed().is_some()
    }
}

fn whole() -> Animated<[f64; 2]> {
    Animated::Fixed([1.0, 1.0])
}

fn is_whole(size: &Animated<[f64; 2]>) -> bool {
    *size == whole()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MaskKind {
    #[default]
    Rect,
    Ellipse,
    Path,
}

/// How lines of text line up with each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(json: &str) -> Animated<f64> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_speed_adds_up_to_the_source_it_plays() {
        assert_eq!(Animated::Fixed(2.0).integral(1.5), 3.0);
        // 1× until 1 s, up to 3× by 3 s, 3× from then on; also before 0.
        let ramp = keys(r#"[{"t": 1, "v": 1}, {"t": 3, "v": 3}]"#);
        for (seconds, played) in [(-2.0, -2.0), (1.0, 1.0), (2.0, 2.5), (3.0, 5.0), (4.0, 8.0)] {
            assert!((ramp.integral(seconds) - played).abs() < 1e-12, "{seconds}");
            assert!(
                (ramp.seconds_for(played) - seconds).abs() < 1e-9,
                "{seconds}"
            );
        }
        // Every ease adds up to what its own curve gives, step by step.
        for ease in ["linear", "in", "out", "in_out", "hold"] {
            let ramp = keys(&format!(
                r#"[{{"t": 0.5, "v": 0.5, "ease": "{ease}"}}, {{"t": 2.5, "v": 4}}]"#
            ));
            let steps = 200_000;
            let summed: f64 = (0..steps)
                .map(|n| {
                    ramp.at((n as f64 + 0.5) * 3.0 / steps as f64).unwrap() * 3.0 / steps as f64
                })
                .sum();
            assert!((ramp.integral(3.0) - summed).abs() < 1e-4, "{ease}");
        }
    }

    fn ease(json: &str) -> Ease {
        serde_json::from_str(json).unwrap()
    }

    /// Every named curve, as written.
    const NAMES: [&str; 35] = [
        "linear",
        "in",
        "out",
        "in_out",
        "hold",
        "in_sine",
        "out_sine",
        "in_out_sine",
        "in_quad",
        "out_quad",
        "in_out_quad",
        "in_cubic",
        "out_cubic",
        "in_out_cubic",
        "in_quart",
        "out_quart",
        "in_out_quart",
        "in_quint",
        "out_quint",
        "in_out_quint",
        "in_expo",
        "out_expo",
        "in_out_expo",
        "in_circ",
        "out_circ",
        "in_out_circ",
        "in_back",
        "out_back",
        "in_out_back",
        "in_elastic",
        "out_elastic",
        "in_out_elastic",
        "in_bounce",
        "out_bounce",
        "in_out_bounce",
    ];

    /// The easings.net formulas, written out again independently.
    fn reference(name: &str, x: f64) -> f64 {
        use std::f64::consts::PI;
        let (c1, c4, c5) = (1.70158, 2.0 * PI / 3.0, 2.0 * PI / 4.5);
        let (c2, c3) = (c1 * 1.525, c1 + 1.0);
        let out_bounce = |x: f64| {
            let (n1, d1) = (7.5625, 2.75);
            if x < 1.0 / d1 {
                n1 * x * x
            } else if x < 2.0 / d1 {
                n1 * (x - 1.5 / d1) * (x - 1.5 / d1) + 0.75
            } else if x < 2.5 / d1 {
                n1 * (x - 2.25 / d1) * (x - 2.25 / d1) + 0.9375
            } else {
                n1 * (x - 2.625 / d1) * (x - 2.625 / d1) + 0.984375
            }
        };
        let p = f64::powf;
        match name {
            "linear" => x,
            "in_sine" => 1.0 - (x * PI / 2.0).cos(),
            "out_sine" => (x * PI / 2.0).sin(),
            "in_out_sine" => -((PI * x).cos() - 1.0) / 2.0,
            "in_quad" => x * x,
            "out_quad" => 1.0 - (1.0 - x) * (1.0 - x),
            "in_out_quad" if x < 0.5 => 2.0 * x * x,
            "in_out_quad" => 1.0 - p(-2.0 * x + 2.0, 2.0) / 2.0,
            "in" | "in_cubic" => x * x * x,
            "out" | "out_cubic" => 1.0 - p(1.0 - x, 3.0),
            "in_out" | "in_out_cubic" if x < 0.5 => 4.0 * x * x * x,
            "in_out" | "in_out_cubic" => 1.0 - p(-2.0 * x + 2.0, 3.0) / 2.0,
            "in_quart" => p(x, 4.0),
            "out_quart" => 1.0 - p(1.0 - x, 4.0),
            "in_out_quart" if x < 0.5 => 8.0 * p(x, 4.0),
            "in_out_quart" => 1.0 - p(-2.0 * x + 2.0, 4.0) / 2.0,
            "in_quint" => p(x, 5.0),
            "out_quint" => 1.0 - p(1.0 - x, 5.0),
            "in_out_quint" if x < 0.5 => 16.0 * p(x, 5.0),
            "in_out_quint" => 1.0 - p(-2.0 * x + 2.0, 5.0) / 2.0,
            "in_expo" => p(2.0, 10.0 * x - 10.0),
            "out_expo" => 1.0 - p(2.0, -10.0 * x),
            "in_out_expo" if x < 0.5 => p(2.0, 20.0 * x - 10.0) / 2.0,
            "in_out_expo" => (2.0 - p(2.0, -20.0 * x + 10.0)) / 2.0,
            "in_circ" => 1.0 - (1.0 - x * x).sqrt(),
            "out_circ" => (1.0 - (x - 1.0) * (x - 1.0)).sqrt(),
            "in_out_circ" if x < 0.5 => (1.0 - (1.0 - 4.0 * x * x).sqrt()) / 2.0,
            "in_out_circ" => ((1.0 - p(-2.0 * x + 2.0, 2.0)).sqrt() + 1.0) / 2.0,
            "in_back" => c3 * x * x * x - c1 * x * x,
            "out_back" => 1.0 + c3 * p(x - 1.0, 3.0) + c1 * p(x - 1.0, 2.0),
            "in_out_back" if x < 0.5 => p(2.0 * x, 2.0) * ((c2 + 1.0) * 2.0 * x - c2) / 2.0,
            "in_out_back" => {
                (p(2.0 * x - 2.0, 2.0) * ((c2 + 1.0) * (x * 2.0 - 2.0) + c2) + 2.0) / 2.0
            }
            "in_elastic" => -p(2.0, 10.0 * x - 10.0) * ((x * 10.0 - 10.75) * c4).sin(),
            "out_elastic" => p(2.0, -10.0 * x) * ((x * 10.0 - 0.75) * c4).sin() + 1.0,
            "in_out_elastic" if x < 0.5 => {
                -(p(2.0, 20.0 * x - 10.0) * ((20.0 * x - 11.125) * c5).sin()) / 2.0
            }
            "in_out_elastic" => {
                p(2.0, -20.0 * x + 10.0) * ((20.0 * x - 11.125) * c5).sin() / 2.0 + 1.0
            }
            "in_bounce" => 1.0 - out_bounce(1.0 - x),
            "out_bounce" => out_bounce(x),
            "in_out_bounce" if x < 0.5 => (1.0 - out_bounce(1.0 - 2.0 * x)) / 2.0,
            "in_out_bounce" => (1.0 + out_bounce(2.0 * x - 1.0)) / 2.0,
            _ => unreachable!("{name}"),
        }
    }

    #[test]
    fn named_eases_follow_the_easings_net_formulas() {
        for name in NAMES.into_iter().filter(|name| *name != "hold") {
            let curve = ease(&format!("{name:?}"));
            assert_eq!(curve.apply(0.0), 0.0, "{name}");
            assert_eq!(curve.apply(1.0), 1.0, "{name}");
            for n in 1..1000 {
                let x = n as f64 / 1000.0;
                assert!(
                    (curve.apply(x) - reference(name, x)).abs() < 1e-12,
                    "{name} at {x}: {} instead of {}",
                    curve.apply(x),
                    reference(name, x)
                );
            }
            // A curve that neither overshoots nor bounces never turns back.
            if !curve.overshoots() && !name.contains("bounce") {
                for n in 0..1000 {
                    let (a, b) = (n as f64 / 1000.0, (n + 1) as f64 / 1000.0);
                    assert!(curve.apply(b) >= curve.apply(a), "{name} at {a}");
                }
            }
            // Bounces stay between the keys; only back and elastic leave them.
            let leaves = (0..=1000)
                .map(|n| curve.apply(n as f64 / 1000.0))
                .any(|v| !(0.0..=1.0).contains(&v));
            assert_eq!(leaves, curve.overshoots(), "{name}");
        }
        // A few values worked out by hand.
        for (name, x, value) in [
            ("in_quad", 0.5, 0.25),
            ("out_quad", 0.5, 0.75),
            ("in_out_quad", 0.25, 0.125),
            ("in_quart", 0.5, 0.0625),
            ("out_quint", 0.5, 1.0 - 1.0 / 32.0),
            ("in_expo", 0.5, 1.0 / 32.0),
            ("out_expo", 0.5, 1.0 - 1.0 / 32.0),
            ("in_out_sine", 0.5, 0.5),
            ("out_circ", 0.5, 0.75f64.sqrt()),
            ("in_back", 0.5, 2.70158 / 8.0 - 1.70158 / 4.0),
            ("out_bounce", 0.5, 0.765625),
        ] {
            assert!(
                (ease(&format!("{name:?}")).apply(x) - value).abs() < 1e-12,
                "{name}"
            );
        }
        assert_eq!(ease(r#""hold""#).apply(0.7), 0.0);
        // Out of their range, progress is held at the ends.
        assert_eq!(ease(r#""out_back""#).apply(1.5), 1.0);
        assert_eq!(ease(r#""out_back""#).apply(-0.5), 0.0);
    }

    #[test]
    fn the_first_eases_are_the_cubic_ones_and_unchanged() {
        // Values of `apply` and `area` as they were before more eases came,
        // to the bit.
        let pinned: [(&str, f64, u64, u64); 9] = [
            ("in", 0.1, 0x3f50624dd2f1a9fd, 0x3efa36e2eb1c4330),
            ("in", 1.0 / 3.0, 0x3fa2f684bda12f68, 0x3f6948b0fcd6e9e0),
            ("in", 0.7, 0x3fd5f3b645a1cabf, 0x3faebb98c7e2823e),
            ("out", 1.0 / 3.0, 0x3fe684bda12f684b, 0x3fc0fcd6e9e06523),
            ("out", 0.7, 0x3fef22d0e5604189, 0x3fdcedfa43fe5c91),
            ("out", 0.9, 0x3feff7ced916872b, 0x3fe4cd013a92a306),
            ("in_out", 0.1, 0x3f70624dd2f1a9fd, 0x3f1a36e2eb1c4330),
            ("in_out", 1.0 / 3.0, 0x3fc2f684bda12f68, 0x3f8948b0fcd6e9e0),
            ("in_out", 0.7, 0x3fec8b4395810624, 0x3fcaa305532617c0),
        ];
        for (name, x, apply, area) in pinned {
            for name in [name.to_string(), format!("{name}_cubic")] {
                let curve = ease(&format!("{name:?}"));
                assert_eq!(curve.apply(x).to_bits(), apply, "{name} at {x}");
                assert_eq!(curve.area(x).to_bits(), area, "{name} at {x}");
            }
        }
        assert_eq!(ease(r#""linear""#).area(0.1).to_bits(), 0x3f747ae147ae147c);
        assert_eq!(ease(r#""hold""#).area(0.5), 0.0);
        let ramp = keys(
            r#"[{"t": 0, "v": 1, "ease": "in_out"}, {"t": 1, "v": 4, "ease": "hold"}, {"t": 2, "v": 4, "ease": "out"}, {"t": 3, "v": 1, "ease": "in"}, {"t": 4, "v": 2}]"#,
        );
        for (seconds, played, back) in [
            (0.3, 0x3fd4c154c985f06f, 0x3fd3333333333332),
            (1.7, 0x4015333333333333, 0x3ffb333333333332),
            (2.5, 0x401ed00000000000, 0x4004000000000000),
            (3.3, 0x40211aa305532618, 0x400a666666666666),
            (5.0, 0x4027000000000000, 0x4014000000000000),
        ] {
            let total = ramp.integral(seconds);
            assert_eq!(total.to_bits(), played, "{seconds}");
            assert_eq!(ramp.seconds_for(total).to_bits(), back, "{seconds}");
        }
        // Cache keys are made from this.
        assert_eq!(
            format!("{ramp:?}"),
            "Keys([Key { t: 0.0, v: 1.0, ease: InOut }, Key { t: 1.0, v: 4.0, ease: Hold }, Key { t: 2.0, v: 4.0, ease: Out }, Key { t: 3.0, v: 1.0, ease: In }, Key { t: 4.0, v: 2.0, ease: Linear }])"
        );
        // And they are still written as they were.
        assert_eq!(
            serde_json::to_string(&ramp).unwrap(),
            r#"[{"t":0.0,"v":1.0,"ease":"in_out"},{"t":1.0,"v":4.0,"ease":"hold"},{"t":2.0,"v":4.0,"ease":"out"},{"t":3.0,"v":1.0,"ease":"in"},{"t":4.0,"v":2.0}]"#
        );
    }

    /// x of a CSS cubic bezier at `t`, and the `t` of `x` by plain bisection.
    fn css(points: [f64; 4], x: f64) -> f64 {
        let along = |a: f64, b: f64, t: f64| {
            3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
        };
        let (mut low, mut high) = (0.0f64, 1.0f64);
        for _ in 0..200 {
            let middle = (low + high) / 2.0;
            match along(points[0], points[2], middle) < x {
                true => low = middle,
                false => high = middle,
            }
        }
        along(points[1], points[3], (low + high) / 2.0)
    }

    #[test]
    fn beziers_match_css() {
        let ease_css = [0.25, 0.1, 0.25, 1.0];
        let in_out_css = [0.42, 0.0, 0.58, 1.0];
        for points in [
            ease_css,
            in_out_css,
            [0.0, 0.0, 1.0, 1.0],
            [0.68, -0.6, 0.32, 1.6],
            [0.0, 1.0, 0.0, 1.0],
            [1.0, 0.0, 1.0, 0.0],
        ] {
            let curve = Ease::Bezier(points);
            assert_eq!(curve.apply(0.0), 0.0);
            assert_eq!(curve.apply(1.0), 1.0);
            for n in 1..200 {
                let x = n as f64 / 200.0;
                assert!(
                    (curve.apply(x) - css(points, x)).abs() < 1e-6,
                    "{points:?} at {x}"
                );
            }
        }
        // `ease` halfway, as browsers have it; `ease-in-out` is symmetric.
        assert!((Ease::Bezier(ease_css).apply(0.5) - 0.802_403_4).abs() < 1e-6);
        let in_out = Ease::Bezier(in_out_css);
        assert!((in_out.apply(0.5) - 0.5).abs() < 1e-12);
        for x in [0.1, 0.25, 0.4] {
            assert!((in_out.apply(x) + in_out.apply(1.0 - x) - 1.0).abs() < 1e-12);
        }
        // Control points a third of the way along are a straight line.
        let straight = Ease::Bezier([1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0]);
        for x in [0.1, 0.37, 0.8] {
            assert!((straight.apply(x) - x).abs() < 1e-12);
        }
        assert!(!Ease::Bezier(in_out_css).overshoots());
        assert!(Ease::Bezier([0.68, -0.6, 0.32, 1.6]).overshoots());
    }

    #[test]
    fn springs_land_on_the_next_key() {
        let peak = |bounce: f64| {
            let spring = ease(&format!(r#"{{"kind": "spring", "bounce": {bounce}}}"#));
            assert_eq!(spring.apply(0.0), 0.0);
            assert_eq!(spring.apply(1.0), 1.0);
            // Arrived to within a hair before the end.
            assert!((spring.apply(0.999) - 1.0).abs() < 1e-2, "{bounce}");
            (0..=1000)
                .map(|n| spring.apply(n as f64 / 1000.0))
                .fold(f64::NEG_INFINITY, f64::max)
        };
        // Without bounce it glides in and never goes past.
        let still = ease(r#"{"kind": "spring", "bounce": 0}"#);
        assert!(!still.overshoots());
        for n in 0..1000 {
            let (a, b) = (
                still.apply(n as f64 / 1000.0),
                still.apply((n + 1) as f64 / 1000.0),
            );
            assert!(b >= a && b <= 1.0, "{n}");
        }
        assert_eq!(peak(0.0), 1.0);
        let peaks = [0.1, 0.3, 0.6, 0.9].map(peak);
        assert!(peaks[0] > 1.0);
        assert!(peaks.windows(2).all(|pair| pair[1] > pair[0]), "{peaks:?}");
        // 0.3 when left out, and then not written.
        let default = ease(r#"{"kind": "spring"}"#);
        assert_eq!(default, Ease::Shaped(Shaped::Spring { bounce: 0.3 }));
        assert_eq!(
            serde_json::to_string(&default).unwrap(),
            r#"{"kind":"spring"}"#
        );
        assert!(default.overshoots());
    }

    #[test]
    fn steps_jump_in_equal_parts() {
        let steps = ease(r#"{"kind": "steps", "count": 4}"#);
        let at = [0.0, 0.1, 0.25, 0.3, 0.5, 0.74, 0.75, 0.99, 1.0].map(|x| steps.apply(x));
        assert_eq!(at, [0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0]);
        assert!(!steps.overshoots());
        // One step holds, as `hold` does.
        let one = ease(r#"{"kind": "steps", "count": 1}"#);
        assert_eq!(one.apply(0.9), 0.0);
        assert_eq!(one.area(0.9), 0.0);
    }

    #[test]
    fn eases_are_written_and_read_back() {
        for json in [
            r#""out_back""#,
            r#"[0.2,0.8,0.2,1.0]"#,
            r#"{"kind":"spring","bounce":0.5}"#,
            r#"{"kind":"spring"}"#,
            r#"{"kind":"steps","count":6}"#,
        ] {
            assert_eq!(serde_json::to_string(&ease(json)).unwrap(), json);
        }
        assert_eq!(format!("{:?}", ease(r#""in_out_back""#)), "InOutBack");
        assert_eq!(
            format!("{:?}", ease("[0.2, 0.8, 0.2, 1]")),
            "Bezier([0.2, 0.8, 0.2, 1.0])"
        );
        assert_eq!(
            format!("{:?}", ease(r#"{"kind": "steps", "count": 3}"#)),
            "Steps { count: 3 }"
        );
        assert_eq!(ease(r#""out_back""#).name(), "out_back");
        assert_eq!(ease("[0.2, 0.8, 0.2, 1]").name(), "bezier(0.2,0.8,0.2,1)");
        assert_eq!(ease(r#"{"kind": "spring"}"#).name(), "spring(0.3)");
        let wrong = |json: &str| serde_json::from_str::<Ease>(json).unwrap_err().to_string();
        assert!(
            wrong(r#""bouncy""#).contains("out_bounce"),
            "{}",
            wrong(r#""bouncy""#)
        );
        assert!(wrong("[0.2, 0.8, 0.2]").contains("4"));
        assert!(wrong(r#"{"kind": "spring", "stiffness": 3}"#).contains("stiffness"));
        assert!(wrong(r#"{"kind": "steps"}"#).contains("count"));
        assert!(wrong("3").contains("cubic bezier"));
        // Keys that are unusable say why.
        let problem = |ease: &str| {
            keys(&format!(
                r#"[{{"t": 0, "v": 0, "ease": {ease}}}, {{"t": 1, "v": 1}}]"#
            ))
            .problem()
        };
        assert_eq!(problem(r#""out_back""#), None);
        assert_eq!(problem("[0.1, 2, 0.2, -1]"), None);
        assert!(problem("[1.2, 0, 0.5, 1]").unwrap().contains("x1 or x2"));
        assert!(problem("[0.2, 0, -0.1, 1]").unwrap().contains("x1 or x2"));
        assert!(
            problem(r#"{"kind": "spring", "bounce": 1}"#)
                .unwrap()
                .contains("bounce")
        );
        assert!(
            problem(r#"{"kind": "spring", "bounce": -0.1}"#)
                .unwrap()
                .contains("bounce")
        );
        assert!(
            problem(r#"{"kind": "steps", "count": 0}"#)
                .unwrap()
                .contains("count")
        );
    }

    /// Every kind of ease, as written in a key.
    fn every_ease() -> Vec<String> {
        NAMES
            .iter()
            .map(|name| format!("{name:?}"))
            .chain([
                "[0.25, 0.1, 0.25, 1]".to_string(),
                "[0.68, -0.6, 0.32, 1.6]".to_string(),
                "[0, 1, 0, 1]".to_string(),
                r#"{"kind": "spring", "bounce": 0}"#.to_string(),
                r#"{"kind": "spring", "bounce": 0.6}"#.to_string(),
                r#"{"kind": "steps", "count": 5}"#.to_string(),
            ])
            .collect()
    }

    #[test]
    fn every_ease_adds_up_to_the_area_under_its_curve() {
        for json in every_ease() {
            let curve = ease(&json);
            // A fine midpoint sum, the slow and simple way.
            let steps = 400_000;
            let mut summed = 0.0;
            for n in 0..steps {
                summed += curve.apply((n as f64 + 0.5) / steps as f64) / steps as f64;
                let x = (n + 1) as f64 / steps as f64;
                if (n + 1) % 40_000 == 0 {
                    assert!(
                        (curve.area(x) - summed).abs() < 2e-6,
                        "{json} at {x}: {} instead of {summed}",
                        curve.area(x)
                    );
                }
            }
            assert_eq!(curve.area(0.0), 0.0, "{json}");
        }
    }

    #[test]
    fn smooth_curves_are_integrated_to_well_under_a_sample() {
        // Composite Simpson on 2^16 panels as the reference.
        let simpson = |curve: Ease, u: f64| {
            let n = 1 << 16;
            let h = u / n as f64;
            let inner: f64 = (1..n)
                .map(|i| curve.apply(i as f64 * h) * if i % 2 == 1 { 4.0 } else { 2.0 })
                .sum();
            // Just inside the ends, where elastic curves jump to their formulas.
            let end = curve.apply(u * (1.0 - f64::EPSILON));
            h / 3.0 * (curve.apply(f64::MIN_POSITIVE) + inner + end)
        };
        for json in [
            r#""in_elastic""#,
            r#""out_elastic""#,
            r#""in_out_elastic""#,
            r#"{"kind": "spring", "bounce": 0}"#,
            r#"{"kind": "spring", "bounce": 0.3}"#,
            r#"{"kind": "spring", "bounce": 0.9}"#,
        ] {
            let curve = ease(json);
            for u in [0.013, 0.25, 0.5, 0.731, 1.0] {
                let (area, exact) = (curve.area(u), simpson(curve, u));
                assert!(
                    (area - exact).abs() < 1e-10,
                    "{json} at {u}: {area} instead of {exact}"
                );
            }
        }
    }

    #[test]
    fn ramps_with_every_ease_play_back_and_forth_alike() {
        for json in every_ease() {
            if ease(&json).overshoots() {
                continue;
            }
            let ramp = keys(&format!(
                r#"[{{"t": 0.5, "v": 0.5, "ease": {json}}}, {{"t": 2.5, "v": 4}}]"#
            ));
            let steps = 300_000;
            let summed: f64 = (0..steps)
                .map(|n| {
                    ramp.at((n as f64 + 0.5) * 3.0 / steps as f64).unwrap() * 3.0 / steps as f64
                })
                .sum();
            assert!((ramp.integral(3.0) - summed).abs() < 1e-4, "{json}");
            // The source played only grows, and the way back finds the same
            // moment to well under a sample at 48 kHz.
            let mut last = f64::NEG_INFINITY;
            for n in 0..=600 {
                let seconds = -0.5 + n as f64 * 4.0 / 600.0;
                let played = ramp.integral(seconds);
                assert!(played > last, "{json} at {seconds}");
                last = played;
                assert!(
                    (ramp.seconds_for(played) - seconds).abs() < 1e-9,
                    "{json} at {seconds}"
                );
            }
        }
    }

    #[test]
    fn overshooting_eases_are_found_and_swept() {
        let plain = keys(
            r#"[{"t": 0, "v": 0, "ease": "out_bounce"}, {"t": 1, "v": 1, "ease": "out_back"}]"#,
        );
        // The last key's ease leads nowhere.
        assert!(!plain.overshoots());
        assert_eq!(plain.swept(), plain.values());
        let back = keys(r#"[{"t": 0, "v": 0, "ease": "out_back"}, {"t": 1, "v": 1}]"#);
        assert!(back.overshoots());
        let swept = back.swept();
        assert_eq!(swept.len(), 65);
        let highest = swept.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(highest > 1.09 && highest < 1.11, "{highest}");
    }

    #[test]
    fn overshooting_colors_and_stop_opacities_stay_in_range() {
        let color: Animated<Color> = serde_json::from_str(
            r##"[{"t": 0, "v": "#000000", "ease": "out_back"}, {"t": 1, "v": "#ff8000"}]"##,
        )
        .unwrap();
        // Past the end, red stops at 255 while green goes past 128.
        let [r, g, b] = color.at(0.6).unwrap().0;
        assert_eq!((r, b), (255, 0));
        assert!(g > 128, "{g}");
        let stop: GradientStop = serde_json::from_str(
            r##"{"color": "#ffffff", "opacity": [{"t": 0, "v": 0, "ease": "out_elastic"}, {"t": 1, "v": 1}]}"##,
        )
        .unwrap();
        let opacities: Vec<f64> = (0..100)
            .map(|n| stop.opacity_at(n as f64 / 100.0))
            .collect();
        assert!(opacities.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(opacities.contains(&1.0));
    }

    #[test]
    fn crops_and_colors_take_keyframes() {
        let crop: Animated<[f64; 4]> = serde_json::from_str(
            r#"[{"t": 0, "v": [0, 0, 1, 1]}, {"t": 2, "v": [0.5, 0, 0.5, 1]}]"#,
        )
        .unwrap();
        assert_eq!(crop.at(1.0), Some([0.25, 0.0, 0.75, 1.0]));
        let color: Animated<Color> =
            serde_json::from_str(r##"[{"t": 0, "v": "#000000"}, {"t": 1, "v": "#ff8000"}]"##)
                .unwrap();
        assert_eq!(color.at(0.5), Some(Color([128, 64, 0])));
        let fixed: Animated<Color> = serde_json::from_str(r##""#ff0000""##).unwrap();
        assert_eq!(fixed.fixed(), Some(Color([255, 0, 0])));
        assert_eq!(serde_json::to_string(&fixed).unwrap(), r##""#ff0000""##);
    }
}
