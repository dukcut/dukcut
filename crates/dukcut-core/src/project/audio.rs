//! A clip's and a track's sound: channels, the processing chain, ducking and the limiter.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, fixed_zero, is_default, is_fixed_zero, is_zero};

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
