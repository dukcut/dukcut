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

/// How many channels the sound of a render has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AudioLayout {
    /// Left and right.
    #[default]
    Stereo,
    /// One channel: half the sum of the mix's left and right.
    Mono,
}

impl AudioLayout {
    /// `stereo` or `mono`.
    pub fn name(self) -> &'static str {
        match self {
            AudioLayout::Stereo => "stereo",
            AudioLayout::Mono => "mono",
        }
    }
}

/// Which channels of its source a clip plays, on which side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ChannelsRepr", into = "ChannelsRepr")]
pub enum Channels {
    /// Left on the left, right on the right, as recorded. A source with
    /// more than two channels is mixed down to them (see `docs/sound.md`).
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
    /// One channel of the source, as it is, on both sides: a microphone
    /// of a recorder that keeps each on a channel of its own, or the
    /// dialogue in the centre channel of a 5.1 mix.
    One(SourceChannel),
    /// Two channels of the source, as they are: the first on the left, the
    /// second on the right.
    Pair(SourceChannel, SourceChannel),
}

/// A channel of a source: by its number, from 1, or by its name where the
/// source's channel layout names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SourceChannel {
    Number(u32),
    Name(ChannelName),
}

/// A channel of a surround layout. `surround_left` and `surround_right`
/// are the side channels where the layout has them (`5.1(side)`, `7.1`),
/// and otherwise the back ones (`5.1`); `back_left` and `back_right` are
/// always the back ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelName {
    FrontLeft,
    FrontRight,
    Center,
    Lfe,
    SurroundLeft,
    SurroundRight,
    BackLeft,
    BackRight,
}

impl ChannelName {
    /// `center`, `lfe`, ….
    pub fn name(self) -> &'static str {
        match self {
            ChannelName::FrontLeft => "front_left",
            ChannelName::FrontRight => "front_right",
            ChannelName::Center => "center",
            ChannelName::Lfe => "lfe",
            ChannelName::SurroundLeft => "surround_left",
            ChannelName::SurroundRight => "surround_right",
            ChannelName::BackLeft => "back_left",
            ChannelName::BackRight => "back_right",
        }
    }

    /// FFmpeg's names of the channels it stands for, the first one present
    /// in a layout being the one meant.
    pub fn ffmpeg(self) -> &'static [&'static str] {
        match self {
            ChannelName::FrontLeft => &["FL"],
            ChannelName::FrontRight => &["FR"],
            ChannelName::Center => &["FC"],
            ChannelName::Lfe => &["LFE"],
            ChannelName::SurroundLeft => &["SL", "BL"],
            ChannelName::SurroundRight => &["SR", "BR"],
            ChannelName::BackLeft => &["BL"],
            ChannelName::BackRight => &["BR"],
        }
    }

    /// Which of `channels` (FFmpeg's names, in order) it is, from 0.
    pub fn find(self, channels: &[String]) -> Option<usize> {
        self.ffmpeg()
            .iter()
            .find_map(|name| channels.iter().position(|channel| channel == name))
    }
}

impl SourceChannel {
    /// `3`, `center`.
    pub fn name(self) -> String {
        match self {
            SourceChannel::Number(number) => number.to_string(),
            SourceChannel::Name(name) => name.name().into(),
        }
    }
}

impl Channels {
    /// `stereo`, `left`, …, `3`, `center`, `[1, 2]`.
    pub fn name(self) -> String {
        match self {
            Channels::Stereo => "stereo".into(),
            Channels::Left => "left".into(),
            Channels::Right => "right".into(),
            Channels::Mono => "mono".into(),
            Channels::Swap => "swap".into(),
            Channels::One(channel) => channel.name(),
            Channels::Pair(left, right) => format!("[{}, {}]", left.name(), right.name()),
        }
    }

    /// The channels of the source it plays, left and right, when it picks
    /// them rather than taking the source's own stereo.
    pub fn picked(self) -> Option<[SourceChannel; 2]> {
        match self {
            Channels::One(channel) => Some([channel; 2]),
            Channels::Pair(left, right) => Some([left, right]),
            _ => None,
        }
    }
}

/// How `channels` is written: a word, a channel, or a list of one or two.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum ChannelsRepr {
    Word(ChannelsWord),
    One(SourceChannel),
    List(Vec<SourceChannel>),
    /// Any other word, refused with a list of those there are.
    #[schemars(skip)]
    Unknown(String),
    /// Anything else, refused.
    #[schemars(skip)]
    #[serde(skip_serializing)]
    Other(serde::de::IgnoredAny),
}

/// The ways to play a source's own left and right.
#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum ChannelsWord {
    Stereo,
    Left,
    Right,
    Mono,
    Swap,
}

impl TryFrom<ChannelsRepr> for Channels {
    type Error = String;

    fn try_from(repr: ChannelsRepr) -> Result<Self, String> {
        Ok(match repr {
            ChannelsRepr::Word(word) => match word {
                ChannelsWord::Stereo => Channels::Stereo,
                ChannelsWord::Left => Channels::Left,
                ChannelsWord::Right => Channels::Right,
                ChannelsWord::Mono => Channels::Mono,
                ChannelsWord::Swap => Channels::Swap,
            },
            ChannelsRepr::One(channel) => Channels::One(channel),
            ChannelsRepr::Unknown(word) => {
                return Err(format!(
                    "unknown channels {word:?}: stereo, left, right, mono or swap play the \
                     source's own stereo; a channel number from 1, a name (front_left, \
                     front_right, center, lfe, surround_left, surround_right, back_left, \
                     back_right) or a list of two pick channels of it"
                ));
            }
            ChannelsRepr::Other(_) => {
                return Err(
                    "channels is a word (stereo, left, right, mono, swap), a channel \
                     number from 1 or name (center, lfe, front_left, ...), or a list of one or \
                     two of them"
                        .into(),
                );
            }
            ChannelsRepr::List(list) => match list[..] {
                [channel] => Channels::One(channel),
                [left, right] => Channels::Pair(left, right),
                _ => {
                    return Err(format!(
                        "channels lists {} channels; list one, or two for the left and the right",
                        list.len()
                    ));
                }
            },
        })
    }
}

impl From<Channels> for ChannelsRepr {
    fn from(channels: Channels) -> Self {
        match channels {
            Channels::Stereo => ChannelsRepr::Word(ChannelsWord::Stereo),
            Channels::Left => ChannelsRepr::Word(ChannelsWord::Left),
            Channels::Right => ChannelsRepr::Word(ChannelsWord::Right),
            Channels::Mono => ChannelsRepr::Word(ChannelsWord::Mono),
            Channels::Swap => ChannelsRepr::Word(ChannelsWord::Swap),
            Channels::One(channel) => ChannelsRepr::One(channel),
            Channels::Pair(left, right) => ChannelsRepr::List(vec![left, right]),
        }
    }
}

impl JsonSchema for Channels {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Channels".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        ChannelsRepr::json_schema(generator)
    }
}

/// Sound processing of one clip. Each part is off when omitted; it applies
/// to the clip's sound after `speed` and `pitch`, in this order: `denoise`,
/// `channels`, `highpass`, `lowpass`, `eq`, `gate`, `compressor`, then the
/// clip's `gain_db`, fades, crossfade and transition, then `pan`. Only `pan`
/// can be animated. `crossfade` and `split` say how its sound takes over
/// from the clip before it on its track, and `curve` the shape of its fades.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipAudio {
    /// Which channels of the source play: `stereo` (as recorded), `left`
    /// or `right` (that channel on both sides), `mono` (the average of
    /// both) or `swap`; or channels of the source picked by number from 1
    /// or by name (`center`, `lfe`, `front_left`, `surround_left`, ...):
    /// one (`3`, `"center"`) plays it on both sides, a list of two
    /// (`[1, 2]`) plays the first on the left and the second on the right.
    #[serde(default, skip_serializing_if = "is_default")]
    pub channels: Channels,
    /// Which audio stream of the source plays, by its number from 1
    /// (`dukcut probe` lists them): a second language, a commentary, or the
    /// microphone a screen recorder keeps apart from the desktop sound.
    /// The file's main stream when omitted. Clips that play an asset only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<u32>,
    /// Lowers a steady background noise (hiss, hum, a fan, air
    /// conditioning) under and between the words, from a profile of the
    /// noise measured once on the clip's source. Clips that play an asset
    /// only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denoise: Option<Denoise>,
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
    /// Seconds over which the sound crosses from the clip that ends where
    /// this one starts on its track to this one, centred on where the
    /// sound cuts, whatever the picture does: a hard picture cut keeps its
    /// picture and gets a smooth sound. Both clips play on into their
    /// spare source for half of it. From 0 (a hard cut) to 10.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub crossfade: f64,
    /// Seconds by which this clip's sound starts before its picture at the
    /// cut from the clip before it (a J-cut), while that clip's sound stops
    /// as early; negative, the clip before goes on being heard under this
    /// one's picture for that long (an L-cut). From -30 to 30.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub split: f64,
    /// The shape of the sound's `fade_in` and `fade_out`, and of the
    /// crossfade into this clip (its `crossfade`, or its transition's).
    /// When omitted, fades are linear and a crossfade is linear between
    /// two parts of one recording and `equal_power` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<FadeCurve>,
}

impl Default for ClipAudio {
    fn default() -> Self {
        ClipAudio {
            channels: Channels::Stereo,
            stream: None,
            denoise: None,
            highpass: None,
            lowpass: None,
            eq: Vec::new(),
            gate: None,
            compressor: None,
            pan: fixed_zero(),
            crossfade: 0.0,
            split: 0.0,
            curve: None,
        }
    }
}

// Written out so that the fields added after the first ones (denoise and
// crossfades) show only when they are set: the sound key
// (`mix::sound_key` in the engine) is made from this, and a project that
// does not use them keeps its key. Every field is named, so a new one does
// not compile until it is listed here.
impl std::fmt::Debug for ClipAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ClipAudio {
            channels,
            denoise,
            highpass,
            lowpass,
            eq,
            gate,
            compressor,
            pan,
            crossfade,
            split,
            curve,
            stream,
        } = self;
        let mut out = f.debug_struct("ClipAudio");
        out.field("channels", channels)
            .field("highpass", highpass)
            .field("lowpass", lowpass)
            .field("eq", eq)
            .field("gate", gate)
            .field("compressor", compressor)
            .field("pan", pan);
        if let Some(denoise) = denoise {
            out.field("denoise", denoise);
        }
        if let Some(stream) = stream {
            out.field("stream", stream);
        }
        if *crossfade != 0.0 {
            out.field("crossfade", crossfade);
        }
        if *split != 0.0 {
            out.field("split", split);
        }
        if let Some(curve) = curve {
            out.field("curve", curve);
        }
        out.finish()
    }
}

/// How the gain of a fade goes from silence to full, `x` being how far
/// through it is (0 to 1); a fade out is the same curve backwards, and in a
/// crossfade the outgoing sound fades out as the incoming one fades in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FadeCurve {
    /// The gain changes evenly: `x`. Two crossfading parts of one
    /// recording add up to the same level; unrelated sounds dip by 3 dB in
    /// the middle.
    Linear,
    /// `sin(x × π/2)`: the powers of the two sounds of a crossfade add up
    /// to 1, so unrelated sounds keep their loudness throughout.
    EqualPower,
    /// `(1 − cos(x × π)) / 2`: slow at both ends, quick in the middle; the
    /// gains of a crossfade add up to 1, like `linear`.
    SCurve,
    /// Evenly in decibels over 60 dB, `(1000^x − 1) / 999`: a fade out
    /// drops quickly, then lingers, which sounds like an even fade. The
    /// natural fade out of music.
    Exp,
    /// The mirror of `exp`, `1 − exp(1 − x)`: a fade in rises quickly
    /// then settles; a fade out holds the level and drops at the end.
    Log,
}

impl FadeCurve {
    /// `linear`, `equal_power`, ….
    pub fn name(self) -> &'static str {
        match self {
            FadeCurve::Linear => "linear",
            FadeCurve::EqualPower => "equal_power",
            FadeCurve::SCurve => "s_curve",
            FadeCurve::Exp => "exp",
            FadeCurve::Log => "log",
        }
    }

    /// The gain of a fade in `x` of the way through it, from 0 to 1.
    pub fn rise(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        let exp = |x: f64| (1000f64.powf(x) - 1.0) / 999.0;
        match self {
            FadeCurve::Linear => x,
            FadeCurve::EqualPower => (x * std::f64::consts::FRAC_PI_2).sin(),
            FadeCurve::SCurve => (1.0 - (x * std::f64::consts::PI).cos()) / 2.0,
            FadeCurve::Exp => exp(x),
            FadeCurve::Log => 1.0 - exp(1.0 - x),
        }
    }

    /// The gain of a fade out `x` of the way through it.
    pub fn fall(self, x: f64) -> f64 {
        self.rise(1.0 - x)
    }
}

impl ClipAudio {
    /// The denoiser, filters, gate and compressor: the part with memory.
    pub fn chain(&self) -> Chain<'_> {
        Chain {
            denoise: self.denoise.as_ref(),
            highpass: self.highpass,
            lowpass: self.lowpass,
            eq: &self.eq,
            gate: self.gate.as_ref(),
            compressor: self.compressor.as_ref(),
            delay: None,
            reverb: None,
        }
    }

    /// Whether it never changes the sound.
    pub fn is_neutral(&self) -> bool {
        self.channels == Channels::Stereo
            && self.stream.is_none()
            && self.chain().is_empty()
            && self.pan.values().iter().all(|pan| *pan == 0.0)
            && self.crossfade == 0.0
            && self.split == 0.0
            && self.curve.is_none()
    }
}

/// Sound processing of a track's summed sound, in this order: `highpass`,
/// `lowpass`, `eq`, `gate`, `compressor`, `delay`, `reverb`. Each part is
/// off when omitted. `crossfade` smooths the sound at every hard cut between
/// its clips.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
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
    /// Echoes of the track's sound, each `time` seconds after the last.
    /// They ring on past the end of a clip, to the end of the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<Delay>,
    /// Puts the track's sound in a room: an algorithmic reverb whose tail
    /// rings on past the end of a clip, to the end of the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverb: Option<Reverb>,
    /// Seconds over which the sound crosses over at every hard cut between
    /// two of its clips (no transition, no fade there, no `crossfade` or
    /// `split` of their own), to hide the click of a cut: 0.01 is enough.
    /// Shorter where the clips lack the spare source; none where either
    /// plays at another speed. From 0 (off) to 10.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub crossfade: f64,
}

impl TrackAudio {
    pub fn chain(&self) -> Chain<'_> {
        Chain {
            denoise: None,
            highpass: self.highpass,
            lowpass: self.lowpass,
            eq: &self.eq,
            gate: self.gate.as_ref(),
            compressor: self.compressor.as_ref(),
            delay: self.delay.as_ref(),
            reverb: self.reverb.as_ref(),
        }
    }
}

// Written out for the same reason as `ClipAudio`'s.
impl std::fmt::Debug for TrackAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let TrackAudio {
            highpass,
            lowpass,
            eq,
            gate,
            compressor,
            delay,
            reverb,
            crossfade,
        } = self;
        let mut out = f.debug_struct("TrackAudio");
        out.field("highpass", highpass)
            .field("lowpass", lowpass)
            .field("eq", eq)
            .field("gate", gate)
            .field("compressor", compressor);
        if let Some(delay) = delay {
            out.field("delay", delay);
        }
        if let Some(reverb) = reverb {
            out.field("reverb", reverb);
        }
        if *crossfade != 0.0 {
            out.field("crossfade", crossfade);
        }
        out.finish()
    }
}

/// The denoiser, filters, EQ, gate, compressor, delay and reverb of a clip
/// or a track, in the order they apply. A clip has no delay or reverb, a
/// track no denoiser.
#[derive(Clone, Copy, Debug)]
pub struct Chain<'a> {
    pub denoise: Option<&'a Denoise>,
    pub highpass: Option<f64>,
    pub lowpass: Option<f64>,
    pub eq: &'a [EqBand],
    pub gate: Option<&'a Gate>,
    pub compressor: Option<&'a Compressor>,
    pub delay: Option<&'a Delay>,
    pub reverb: Option<&'a Reverb>,
}

impl Chain<'_> {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        self.denoise.is_none()
            && self.highpass.is_none()
            && self.lowpass.is_none()
            && self.eq.is_empty()
            && self.gate.is_none()
            && self.compressor.is_none()
            && self.delay.is_none()
            && self.reverb.is_none()
    }

    /// How long its sound rings on after what goes into it falls silent,
    /// in seconds, until 60 dB down: that of the delay and the reverb.
    pub fn tail(&self) -> f64 {
        self.delay.map_or(0.0, Delay::tail) + self.reverb.map_or(0.0, Reverb::tail)
    }
}

/// A broadband noise reduction (spectral, a Wiener gain from a
/// decision-directed estimate of each frequency's signal-to-noise ratio).
/// It lowers a steady noise and leaves what stands above it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Denoise {
    /// How hard it works, from 0 (off) to 1: the noise comes down by up to
    /// `amount` × 40 dB. Above about 0.7 speech starts to sound thin and
    /// watery.
    #[serde(
        default = "default_denoise_amount",
        skip_serializing_if = "is_default_denoise_amount"
    )]
    pub amount: f64,
    /// A stretch of the source, `[start, end]` in its own seconds, that
    /// holds only the noise. When omitted the noise is found in the
    /// quietest tenth of the whole source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<[f64; 2]>,
}

impl Default for Denoise {
    fn default() -> Self {
        Denoise {
            amount: default_denoise_amount(),
            profile: None,
        }
    }
}

fn default_denoise_amount() -> f64 {
    0.5
}

fn is_default_denoise_amount(value: &f64) -> bool {
    *value == default_denoise_amount()
}

/// Echoes: the sound comes back after `time`, then again after each
/// `time`, each `feedback` times as loud as the one before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delay {
    /// Seconds between echoes, from 0.01 to 5.
    #[serde(
        default = "default_delay_time",
        skip_serializing_if = "is_default_delay_time"
    )]
    pub time: f64,
    /// How loud each echo is next to the one before, from 0 (a single
    /// echo) to 0.95.
    #[serde(
        default = "default_delay_feedback",
        skip_serializing_if = "is_default_delay_feedback"
    )]
    pub feedback: f64,
    /// Balance of echoes and dry sound, from 0 (only the dry sound) to 1
    /// (only the echoes): the dry sound plays at `1 - mix`, the first echo
    /// at `mix`.
    #[serde(
        default = "default_delay_mix",
        skip_serializing_if = "is_default_delay_mix"
    )]
    pub mix: f64,
    /// Echoes alternate between the left and the right, starting left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ping_pong: bool,
}

impl Default for Delay {
    fn default() -> Self {
        Delay {
            time: default_delay_time(),
            feedback: default_delay_feedback(),
            mix: default_delay_mix(),
            ping_pong: false,
        }
    }
}

impl Delay {
    /// Seconds until its echoes are 60 dB below the sound that made them.
    pub fn tail(&self) -> f64 {
        if self.mix <= 0.0 {
            return 0.0;
        }
        let echoes = match self.feedback > 0.0 && self.feedback < 1.0 {
            true => {
                1.0 + ((1e-3 / self.mix).ln() / self.feedback.ln())
                    .max(0.0)
                    .ceil()
            }
            false => 1.0,
        };
        echoes * self.time
    }
}

fn default_delay_time() -> f64 {
    0.25
}

fn is_default_delay_time(value: &f64) -> bool {
    *value == default_delay_time()
}

fn default_delay_feedback() -> f64 {
    0.35
}

fn is_default_delay_feedback(value: &f64) -> bool {
    *value == default_delay_feedback()
}

fn default_delay_mix() -> f64 {
    0.3
}

fn is_default_delay_mix(value: &f64) -> bool {
    *value == default_delay_mix()
}

/// An algorithmic reverb (eight damped comb filters and four all-passes
/// per side, after Freeverb), stereo and fully deterministic. `{}` is a
/// small room, subtle on a voice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reverb {
    /// Balance of reverb and dry sound, from 0 (only the dry sound) to 1
    /// (only the reverb): the dry sound plays at `1 - mix`.
    #[serde(
        default = "default_reverb_mix",
        skip_serializing_if = "is_default_reverb_mix"
    )]
    pub mix: f64,
    /// Seconds the reverb takes to die away by 60 dB (RT60), the size of
    /// the space: 0.3 a small room, 1 a hall, 3 a cathedral. From 0.1 to 10.
    #[serde(
        default = "default_reverb_decay",
        skip_serializing_if = "is_default_reverb_decay"
    )]
    pub decay: f64,
    /// How much faster the highs die away than the lows, from 0 (a hard,
    /// bright space) to 1 (a soft, dark one).
    #[serde(
        default = "default_reverb_damping",
        skip_serializing_if = "is_default_reverb_damping"
    )]
    pub damping: f64,
    /// Seconds between the dry sound and the start of the reverb, from 0
    /// to 0.5: a little keeps a voice clear in front of its room.
    #[serde(
        default = "default_reverb_pre_delay",
        skip_serializing_if = "is_default_reverb_pre_delay"
    )]
    pub pre_delay: f64,
}

impl Default for Reverb {
    fn default() -> Self {
        Reverb {
            mix: default_reverb_mix(),
            decay: default_reverb_decay(),
            damping: default_reverb_damping(),
            pre_delay: default_reverb_pre_delay(),
        }
    }
}

impl Reverb {
    /// Seconds until it is 60 dB below the sound that made it.
    pub fn tail(&self) -> f64 {
        match self.mix > 0.0 {
            true => self.pre_delay + self.decay,
            false => 0.0,
        }
    }
}

fn default_reverb_mix() -> f64 {
    0.15
}

fn is_default_reverb_mix(value: &f64) -> bool {
    *value == default_reverb_mix()
}

fn default_reverb_decay() -> f64 {
    0.6
}

fn is_default_reverb_decay(value: &f64) -> bool {
    *value == default_reverb_decay()
}

fn default_reverb_damping() -> f64 {
    0.5
}

fn is_default_reverb_damping(value: &f64) -> bool {
    *value == default_reverb_damping()
}

fn default_reverb_pre_delay() -> f64 {
    0.01
}

fn is_default_reverb_pre_delay(value: &f64) -> bool {
    *value == default_reverb_pre_delay()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_without_the_later_effects_reads_as_it_did_before_them() {
        // What `#[derive(Debug)]` printed before denoise, delay, reverb and
        // crossfades existed. The sound key is made of this text: a project
        // that sets none of them keeps its key, and so its mixed sound in
        // the cache.
        assert_eq!(
            format!("{:?}", ClipAudio::default()),
            "ClipAudio { channels: Stereo, highpass: None, lowpass: None, eq: [], gate: None, compressor: None, pan: Fixed(0.0) }"
        );
        assert_eq!(
            format!("{:?}", TrackAudio::default()),
            "TrackAudio { highpass: None, lowpass: None, eq: [], gate: None, compressor: None }"
        );
        let set = TrackAudio {
            reverb: Some(Reverb::default()),
            ..TrackAudio::default()
        };
        assert!(format!("{set:?}").contains("reverb: Reverb { mix: 0.15"));
        let picked: ClipAudio = serde_json::from_str(r#"{"stream": 2}"#).unwrap();
        assert!(format!("{picked:?}").ends_with("pan: Fixed(0.0), stream: 2 }"));
        let audio: ClipAudio = serde_json::from_str(r#"{"denoise": {}}"#).unwrap();
        assert_eq!(audio.denoise, Some(Denoise::default()));
        assert_eq!(audio.chain().tail(), 0.0);
        let delay = Delay {
            time: 0.5,
            feedback: 0.5,
            mix: 0.5,
            ping_pong: false,
        };
        // 0.5, 0.25, ...: the tenth echo is the first under 1/1000.
        assert_eq!(delay.tail(), 5.0);
        let crossed = ClipAudio {
            crossfade: 0.02,
            split: -0.5,
            curve: Some(FadeCurve::Exp),
            denoise: Some(Denoise::default()),
            ..Default::default()
        };
        assert!(format!("{crossed:?}").ends_with(
            "pan: Fixed(0.0), denoise: Denoise { amount: 0.5, profile: None }, crossfade: 0.02, split: -0.5, curve: Exp }"
        ));
        let track = TrackAudio {
            crossfade: 0.01,
            delay: Some(Delay::default()),
            ..TrackAudio::default()
        };
        assert!(format!("{track:?}").ends_with("delay: Delay { time: 0.25, feedback: 0.35, mix: 0.3, ping_pong: false }, crossfade: 0.01 }"));
    }

    #[test]
    fn every_curve_goes_from_silence_to_full() {
        for curve in [
            FadeCurve::Linear,
            FadeCurve::EqualPower,
            FadeCurve::SCurve,
            FadeCurve::Exp,
            FadeCurve::Log,
        ] {
            assert!(curve.rise(0.0).abs() < 1e-12 && (curve.rise(1.0) - 1.0).abs() < 1e-12);
            assert_eq!(curve.fall(0.25), curve.rise(0.75));
        }
        assert!((FadeCurve::Exp.rise(0.5) - (1000f64.sqrt() - 1.0) / 999.0).abs() < 1e-12);
        assert!((FadeCurve::SCurve.rise(0.25) + FadeCurve::SCurve.fall(0.25) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn channels_are_read_as_words_numbers_names_and_lists() {
        use SourceChannel::{Name, Number};
        for (json, channels, back) in [
            (r#""left""#, Channels::Left, r#""left""#),
            ("3", Channels::One(Number(3)), "3"),
            (
                r#""center""#,
                Channels::One(Name(ChannelName::Center)),
                r#""center""#,
            ),
            ("[2]", Channels::One(Number(2)), "2"),
            (
                r#"[1, "lfe"]"#,
                Channels::Pair(Number(1), Name(ChannelName::Lfe)),
                r#"[1,"lfe"]"#,
            ),
        ] {
            let read: Channels = serde_json::from_str(json).unwrap();
            assert_eq!(read, channels, "{json}");
            assert_eq!(serde_json::to_string(&read).unwrap(), back);
        }
        for wrong in [r#""centre""#, "[1, 2, 3]", "[]", "-1"] {
            let error = serde_json::from_str::<Channels>(wrong)
                .unwrap_err()
                .to_string();
            assert!(!error.contains("untagged"), "{wrong}: {error}");
        }
        // Side channels where there are, else the back ones.
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let side = names(&["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"]);
        assert_eq!(ChannelName::SurroundLeft.find(&side), Some(6));
        assert_eq!(ChannelName::BackLeft.find(&side), Some(4));
        let back = names(&["FL", "FR", "FC", "LFE", "BL", "BR"]);
        assert_eq!(ChannelName::SurroundRight.find(&back), Some(5));
        assert_eq!(ChannelName::Lfe.find(&names(&["FL", "FR"])), None);
    }
}
