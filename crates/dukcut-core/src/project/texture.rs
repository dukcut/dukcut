//! Film grain and digital damage: effects whose picture is noise that
//! changes from frame to frame.
//!
//! Their noise is a function of their `seed` and of the frame within the
//! clip alone (its output frames, not its source's: a frozen picture
//! still shimmers), so a frame looks the same however it is reached: in a
//! full render, a range, any piece or any number of workers. Like a
//! shake's, a `phase` keeps it in place on the timeline when an edit takes
//! time off the clip's start.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, fixed_zero, is_default, is_fixed_zero, is_zero};
use crate::time::{FrameRate, Time};

/// Film grain: fine noise over the picture, strongest in the midtones.
/// Changes every frame by default (`hold: 1`), stays fixed like paper or
/// print stock at `hold: 0`, or steps every `hold` frames for a tactile
/// boiling texture.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Grain {
    /// How strong it is, from 0 to 1: 0.15 is barely there, 0.3 fine
    /// film grain, 0.6 heavy, 1 very coarse. Default 0.3.
    #[serde(
        default = "default_grain_amount",
        skip_serializing_if = "is_default_grain_amount"
    )]
    pub amount: Animated<f64>,
    /// How large a grain is, from 0 to 0.02, as a fraction of the canvas
    /// height at scale 1 like `blur`, so it looks the same at any
    /// resolution: 0.002 is about two pixels at 1080p. 0 makes every pixel
    /// its own grain, as a sensor's noise. Default 0.002.
    #[serde(
        default = "default_grain_size",
        skip_serializing_if = "is_default_grain_size"
    )]
    pub size: Animated<f64>,
    /// How much of it is color, from 0 to 1: 0 is grain in brightness
    /// alone, as film's, 1 colored specks as much as bright ones, as a
    /// phone's in the dark. Default 0.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub chroma: Animated<f64>,
    /// How much less of it there is in blacks and whites than in the
    /// midtones, from 0 to 1: 0 puts as much everywhere, as a sensor's
    /// noise, 1 none at all in pure black or white. Default 0.8.
    #[serde(
        default = "default_grain_response",
        skip_serializing_if = "is_default_grain_response"
    )]
    pub response: Animated<f64>,
    /// How many frames each grain pattern is held before changing, from 0
    /// to 60: `1` (default) changes it every frame, `0` keeps it static
    /// like paper stock, and `2` or `3` boils like hand-printed animation.
    /// It cannot be animated.
    #[serde(
        default = "default_grain_hold",
        skip_serializing_if = "is_default_grain_hold"
    )]
    pub hold: u32,
    /// Another number gives other grain of the same character. Default 0.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
    /// Seconds into the grain at the clip's start. Edits that take time
    /// off the clip's start (trimming its head, splitting it) set it, so
    /// that every frame keeps its grain. Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub phase: f64,
}

// Written by hand so that default `hold: 1` keeps the exact Debug format
// used in existing render cache keys.
impl std::fmt::Debug for Grain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Grain");
        out.field("amount", &self.amount)
            .field("size", &self.size)
            .field("chroma", &self.chroma)
            .field("response", &self.response);
        if self.hold != default_grain_hold() {
            out.field("hold", &self.hold);
        }
        out.field("seed", &self.seed)
            .field("phase", &self.phase)
            .finish()
    }
}

/// Organic turbulent displacement: warps the picture smoothly with 2D
/// procedural noise for hand-drawn line boil, heat shimmer, or water
/// ripple.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Displace {
    /// Maximum displacement distance, from 0 to 0.2, as a fraction of the
    /// canvas height at scale 1. Default 0.008 (`0.002` is subtle line
    /// boil, `0.01` is heat haze). Can be animated.
    #[serde(
        default = "default_displace_amount",
        skip_serializing_if = "is_default_displace_amount"
    )]
    pub amount: Animated<f64>,
    /// Wavelength of the displacement noise, from 0.002 to 1, as a
    /// fraction of the canvas height at scale 1. Default 0.06. Can be
    /// animated.
    #[serde(
        default = "default_displace_size",
        skip_serializing_if = "is_default_displace_size"
    )]
    pub size: Animated<f64>,
    /// Continuous evolution rate in cycles per second, from 0 to 20.
    /// Default 0 (static unless `hold` steps the pattern).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speed: f64,
    /// How many frames each displacement pattern is held before stepping,
    /// from 0 to 60: `0` (default) evolves smoothly with `speed` (or stays
    /// static when `speed` is 0); `1..=60` steps every `hold` frames (`3`
    /// or `4` gives hand-drawn animation line boil).
    #[serde(default, skip_serializing_if = "is_default")]
    pub hold: u32,
    /// Another number gives another pattern of the same character.
    /// Default 0.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
    /// Seconds into the displacement at the clip's start, as for `grain`.
    /// Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub phase: f64,
}

/// Digital damage: bands of the picture torn sideways with their colors
/// pulled apart, and blocks of it flattened or smeared, in a pattern that
/// jumps every `hold` frames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Glitch {
    /// How much damage, from 0 to 1: how many bands tear and how far.
    /// 0.15 is a flicker of bad signal, 0.5 a clear glitch, 1 a wreck.
    /// Default 0.5. Animate it for a hit: up on a beat, back to 0 a few
    /// frames later.
    #[serde(
        default = "default_glitch_amount",
        skip_serializing_if = "is_default_glitch_amount"
    )]
    pub amount: Animated<f64>,
    /// How many frames each pattern is held before the next, from 1 to
    /// 60: 1 changes it on every frame, 2 or 3 stutters as real
    /// glitches do. Default 2. It cannot be animated.
    #[serde(default = "default_hold", skip_serializing_if = "is_default_hold")]
    pub hold: u32,
    /// How far red and blue part on a torn band, from 0 to 1, as a share
    /// of how far the band moves (0.5 is about a seventh of it): 0 tears
    /// without color fringes. Default 0.5.
    #[serde(
        default = "default_glitch_split",
        skip_serializing_if = "is_default_glitch_split"
    )]
    pub split: Animated<f64>,
    /// How many blocks are flattened to a few colors or smeared down from
    /// their top rows, from 0 to 1, along with `amount`: 0 tears bands
    /// only. Default 0.5.
    #[serde(
        default = "default_glitch_blocks",
        skip_serializing_if = "is_default_glitch_blocks"
    )]
    pub blocks: Animated<f64>,
    /// Another number gives another pattern of the same character.
    /// Default 0.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
    /// Seconds into the pattern at the clip's start, as for `grain`.
    /// Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub phase: f64,
}

macro_rules! default_value {
    ($default:ident, $is_default:ident, $value:expr) => {
        fn $default() -> Animated<f64> {
            Animated::Fixed($value)
        }

        fn $is_default(value: &Animated<f64>) -> bool {
            *value == $default()
        }
    };
}

default_value!(default_grain_amount, is_default_grain_amount, 0.3);
default_value!(default_grain_size, is_default_grain_size, 0.002);
default_value!(default_grain_response, is_default_grain_response, 0.8);
default_value!(default_displace_amount, is_default_displace_amount, 0.008);
default_value!(default_displace_size, is_default_displace_size, 0.06);
default_value!(default_glitch_amount, is_default_glitch_amount, 0.5);
default_value!(default_glitch_split, is_default_glitch_split, 0.5);
default_value!(default_glitch_blocks, is_default_glitch_blocks, 0.5);

fn default_grain_hold() -> u32 {
    1
}

fn is_default_grain_hold(value: &u32) -> bool {
    *value == default_grain_hold()
}

fn default_hold() -> u32 {
    2
}

fn is_default_hold(value: &u32) -> bool {
    *value == default_hold()
}

/// The most frames a grain, glitch or displace pattern can be held.
pub const MOST_HOLD: u32 = 60;

/// The fastest smooth evolution rate for [`Displace`], in cycles per second.
pub const MOST_DISPLACE_SPEED: f64 = 20.0;

impl Default for Grain {
    fn default() -> Self {
        Grain {
            amount: default_grain_amount(),
            size: default_grain_size(),
            chroma: fixed_zero(),
            response: default_grain_response(),
            hold: default_grain_hold(),
            seed: 0,
            phase: 0.0,
        }
    }
}

impl Default for Displace {
    fn default() -> Self {
        Displace {
            amount: default_displace_amount(),
            size: default_displace_size(),
            speed: 0.0,
            hold: 0,
            seed: 0,
            phase: 0.0,
        }
    }
}

impl Default for Glitch {
    fn default() -> Self {
        Glitch {
            amount: default_glitch_amount(),
            hold: default_hold(),
            split: default_glitch_split(),
            blocks: default_glitch_blocks(),
            seed: 0,
            phase: 0.0,
        }
    }
}

impl Grain {
    /// Which frame of its noise the grain shows `local` seconds into its
    /// clip, at `fps`. `hold == 0` stays fixed on frame 0; `hold >= 2`
    /// steps every `hold` frames.
    pub fn frame_at(&self, local: f64, fps: FrameRate) -> i64 {
        match self.hold {
            0 => 0,
            1 => noise_frame(local, self.phase, fps),
            hold => noise_frame(local, self.phase, fps).div_euclid(hold.min(MOST_HOLD) as i64),
        }
    }

    /// Moves the grain the other way from the clip's start; see
    /// [`shifted_phase`].
    pub(super) fn shift(&mut self, seconds: f64) {
        self.phase = shifted_phase(self.phase, seconds);
    }
}

impl Displace {
    /// Whether the displacement changes from frame to frame on its own.
    pub fn is_changing(&self) -> bool {
        self.hold > 0 || self.speed != 0.0
    }

    /// The `(pattern, evolution)` of the displacement `local` seconds into
    /// its clip, at `fps`.
    /// - `hold == 0, speed == 0`: static organic warp `(0, 0.0)`.
    /// - `hold > 0, speed == 0`: stepped hand-drawn line boil every `hold` frames.
    /// - `hold == 0, speed > 0`: smooth continuous drift at `speed` cycles/s.
    /// - `hold > 0, speed > 0`: smooth drift quantized to steps of `hold` frames.
    pub fn sample_at(&self, local: f64, fps: FrameRate) -> (i64, f32) {
        match (self.hold, self.speed != 0.0) {
            (0, false) => (0, 0.0),
            (0, true) => (0, ((local + self.phase) * self.speed) as f32),
            (hold, false) => {
                let h = hold.min(MOST_HOLD) as i64;
                (noise_frame(local, self.phase, fps).div_euclid(h), 0.0)
            }
            (hold, true) => {
                let h = hold.min(MOST_HOLD) as i64;
                let stepped = noise_frame(local, self.phase, fps).div_euclid(h) * h;
                let t = fps.frame_time(stepped).as_secs_f64();
                (0, (t * self.speed) as f32)
            }
        }
    }

    /// See [`Grain::shift`].
    pub(super) fn shift(&mut self, seconds: f64) {
        self.phase = shifted_phase(self.phase, seconds);
    }
}

impl Glitch {
    /// Which of its patterns the glitch shows `local` seconds into its
    /// clip, at `fps`: one every `hold` frames.
    pub fn pattern_at(&self, local: f64, fps: FrameRate) -> i64 {
        noise_frame(local, self.phase, fps).div_euclid(self.hold.clamp(1, MOST_HOLD) as i64)
    }

    /// See [`Grain::shift`].
    pub(super) fn shift(&mut self, seconds: f64) {
        self.phase = shifted_phase(self.phase, seconds);
    }
}

/// The frame of a noise with `phase` that `local` seconds into its clip
/// falls on: the nearest at `fps`, counted on flicks so that the same
/// moment reached two ways (a split clip's second half and the whole
/// clip) gives the same frame.
fn noise_frame(local: f64, phase: f64, fps: FrameRate) -> i64 {
    Time::from_secs_f64(local + phase).round_to_frame(fps)
}

/// A noise's phase after its clip's keys move by `seconds`: it moves the
/// other way, tidied when that changes it by far less than a flick.
fn shifted_phase(phase: f64, seconds: f64) -> f64 {
    let phase = phase - seconds;
    let tidy = (phase * 1e6).round() / 1e6;
    match (phase - tidy).abs() < 1e-12 {
        true => tidy,
        false => phase,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_read_from_an_empty_object_and_write_back_to_one() {
        let grain: Grain = serde_json::from_str("{}").unwrap();
        assert_eq!(grain, Grain::default());
        assert_eq!(serde_json::to_string(&grain).unwrap(), "{}");
        let glitch: Glitch = serde_json::from_str(r#"{"hold": 3, "seed": 4}"#).unwrap();
        assert_eq!((glitch.hold, glitch.seed), (3, 4));
        assert_eq!(glitch.amount, Animated::Fixed(0.5));
    }

    #[test]
    fn the_frame_follows_the_clip_and_its_phase_and_a_pattern_holds() {
        let fps = FrameRate::new(30, 1);
        let mut grain = Grain::default();
        assert_eq!(grain.frame_at(0.0, fps), 0);
        assert_eq!(grain.frame_at(1.0, fps), 30);
        // Its start trimmed by 0.5 s: the same moment, the same frame.
        grain.shift(-0.5);
        assert_eq!(grain.phase, 0.5);
        assert_eq!(grain.frame_at(0.5, fps), 30);
        let glitch = Glitch {
            hold: 3,
            ..Default::default()
        };
        let patterns: Vec<i64> = (0..7)
            .map(|n| glitch.pattern_at(n as f64 / 30.0, fps))
            .collect();
        assert_eq!(patterns, [0, 0, 0, 1, 1, 1, 2]);

        // Grain with hold=0 stays static on frame 0; hold=3 steps every 3 frames.
        let static_grain = Grain {
            hold: 0,
            ..Default::default()
        };
        assert_eq!(static_grain.frame_at(2.5, fps), 0);
        let held_grain = Grain {
            hold: 3,
            ..Default::default()
        };
        let held: Vec<i64> = (0..7)
            .map(|n| held_grain.frame_at(n as f64 / 30.0, fps))
            .collect();
        assert_eq!(held, [0, 0, 0, 1, 1, 1, 2]);

        // Displace: static, stepped boil, and smooth shimmer modes.
        let static_disp = Displace::default();
        assert!(!static_disp.is_changing());
        assert_eq!(static_disp.sample_at(1.0, fps), (0, 0.0));
        let boil_disp = Displace {
            hold: 4,
            ..Default::default()
        };
        assert!(boil_disp.is_changing());
        assert_eq!(boil_disp.sample_at(5.0 / 30.0, fps), (1, 0.0));
        let wave_disp = Displace {
            speed: 2.0,
            ..Default::default()
        };
        assert!(wave_disp.is_changing());
        assert_eq!(wave_disp.sample_at(0.5, fps), (0, 1.0));
    }
}
