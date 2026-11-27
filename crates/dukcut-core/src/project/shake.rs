//! Camera shake: smooth noise that jitters a clip's picture.
//!
//! The motion is a deterministic function of the seed and of time: two
//! octaves of one-dimensional gradient noise built on an integer hash, one
//! independent channel each for across, down, the turn and the zoom. It is
//! continuous in time, averages out to no motion, and never goes past the
//! peaks it is given. Only integer arithmetic and the four basic operations
//! on floats go into it, so every machine computes the same picture.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, fixed_zero, is_default, is_fixed_zero, is_zero};
use crate::time::FLICKS_PER_SECOND;

/// Jitters a clip's picture like a handheld or shaken camera: on an
/// adjustment clip, everything beneath it. It moves, and if asked turns
/// and zooms, the picture about where its `position`, `rotation` and
/// `scale` put it, and so shows what lies beneath at the edges a moved
/// picture leaves bare.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shake {
    /// The most the picture moves each way, across and down alike, from
    /// 0 to 0.5, as a fraction of the canvas height like `shadow.offset`:
    /// 0.02 is about 22 pixels at 1080p. It moves about a third of that
    /// on average. Default 0.02. Can be animated, as for a hit that dies
    /// away.
    #[serde(default = "default_amount", skip_serializing_if = "is_default_amount")]
    pub amount: Animated<f64>,
    /// How fast it moves: about how many times a second it changes
    /// direction, from 0.1 to 60 (as After Effects' `wiggle`). Default 12.
    /// It cannot be animated.
    #[serde(
        default = "default_frequency",
        skip_serializing_if = "is_default_frequency"
    )]
    pub frequency: f64,
    /// The most it turns each way, in degrees, from 0 to 45. Default 0.
    /// Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub rotation: Animated<f64>,
    /// The most it grows or shrinks, as a fraction of its size, from 0 to
    /// 0.5: `0.05` zooms between 0.95 and 1.05 times. Default 0. Can be
    /// animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub scale: Animated<f64>,
    /// Another number gives another shake of the same character. Default 0.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
    /// Seconds into the shake at the clip's start. Edits that take time
    /// off the clip's start (trimming its head, splitting it) set it, so
    /// that the shake stays where it was on the timeline, as keyframes do.
    /// Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub phase: f64,
}

fn default_amount() -> Animated<f64> {
    Animated::Fixed(0.02)
}

fn is_default_amount(value: &Animated<f64>) -> bool {
    *value == default_amount()
}

fn default_frequency() -> f64 {
    12.0
}

fn is_default_frequency(value: &f64) -> bool {
    *value == default_frequency()
}

impl Default for Shake {
    fn default() -> Self {
        Shake {
            amount: default_amount(),
            frequency: default_frequency(),
            rotation: fixed_zero(),
            scale: fixed_zero(),
            seed: 0,
            phase: 0.0,
        }
    }
}

/// How far a shake moves a picture at one moment, about where it would be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jolt {
    /// Across (right) and down, as fractions of the canvas height.
    pub offset: [f64; 2],
    /// Degrees clockwise.
    pub rotation: f64,
    /// What the size is multiplied by, around 1.
    pub scale: f64,
}

impl Jolt {
    /// No motion at all.
    pub const NONE: Jolt = Jolt {
        offset: [0.0, 0.0],
        rotation: 0.0,
        scale: 1.0,
    };
}

/// The range each of a shake's numbers may take: lowest, highest, and how
/// to say it.
pub fn shake_range(name: &str) -> (f64, f64, &'static str) {
    match name {
        "amount" | "scale" => (0.0, 0.5, "between 0 and 0.5"),
        "rotation" => (0.0, 45.0, "between 0 and 45"),
        "frequency" => (0.1, 60.0, "between 0.1 and 60"),
        _ => (f64::NEG_INFINITY, f64::INFINITY, "finite"),
    }
}

impl Shake {
    /// Its animatable numbers by name: how far it moves, turns and zooms.
    pub fn values(&self) -> [(&'static str, &Animated<f64>); 3] {
        [
            ("amount", &self.amount),
            ("rotation", &self.rotation),
            ("scale", &self.scale),
        ]
    }

    /// Whether it never moves the picture: every value of each of its
    /// peaks, keyframes included, is 0.
    pub fn is_still(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value)| value.values().iter().all(|v| *v == 0.0))
    }

    /// The jolt `seconds` after the clip's start, between frames too.
    /// The same moment always gives the same jolt, however it is reached.
    pub fn at(&self, seconds: f64) -> Jolt {
        let peak = |name: &str, value: &Animated<f64>| {
            let (low, high, _) = shake_range(name);
            value.at(seconds).unwrap_or(0.0).clamp(low, high)
        };
        let (amount, rotation, scale) = (
            peak("amount", &self.amount),
            peak("rotation", &self.rotation),
            peak("scale", &self.scale),
        );
        if amount == 0.0 && rotation == 0.0 && scale == 0.0 {
            return Jolt::NONE;
        }
        let at = self.cells(seconds);
        let channel = |channel: u32| noise(self.seed, channel, at);
        Jolt {
            offset: [amount * channel(0), amount * channel(1)],
            rotation: rotation * channel(2),
            scale: 1.0 + scale * channel(3),
        }
    }

    /// The farthest it ever goes: each peak's largest value along its
    /// keys and anything an ease overshoots them by, as a jolt that moves
    /// across and down by `amount` and turns and zooms by their peaks.
    pub fn peaks(&self) -> Jolt {
        let largest = |name: &str, value: &Animated<f64>| {
            let (low, high, _) = shake_range(name);
            value
                .swept()
                .into_iter()
                .map(|v| v.clamp(low, high))
                .fold(0.0, f64::max)
        };
        let amount = largest("amount", &self.amount);
        Jolt {
            offset: [amount, amount],
            rotation: largest("rotation", &self.rotation),
            scale: 1.0 + largest("scale", &self.scale),
        }
    }

    /// Where in its noise the shake is `seconds` after the clip's start, in
    /// lattice cells: on the flick nearest to that moment, so that the same
    /// moment reached two ways (a split clip's second half and the whole
    /// clip) gives exactly the same number.
    fn cells(&self, seconds: f64) -> f64 {
        let flicks = ((seconds + self.phase) * FLICKS_PER_SECOND as f64).round();
        flicks * self.frequency / FLICKS_PER_SECOND as f64
    }

    /// Moves its keys by `seconds` and the noise the other way, keeping the
    /// shake in place on the timeline when the clip's start moves by
    /// `-seconds`.
    pub(super) fn shift(&mut self, seconds: f64) {
        self.amount.shift(seconds);
        self.rotation.shift(seconds);
        self.scale.shift(seconds);
        let phase = self.phase - seconds;
        // Tidied only when that changes it by far less than a flick.
        let tidy = (phase * 1e6).round() / 1e6;
        self.phase = match (phase - tidy).abs() < 1e-12 {
            true => tidy,
            false => phase,
        };
    }
}

/// How each octave is laid: how many lattice cells it has per cell of
/// the first, and how much of it is in the sum.
const OCTAVES: [(f64, f64); 2] = [(1.0, 1.0), (0.5, 0.5)];

/// Smooth noise between -1 and 1 for one `channel` of the shake with
/// `seed`, `cells` lattice cells in: the octaves of [`gradient`] added up,
/// each starting at its own place between lattice points so that the
/// channels do not all pass through 0 together.
fn noise(seed: u32, channel: u32, cells: f64) -> f64 {
    let mut sum = 0.0;
    let mut weights = 0.0;
    for (octave, (rate, weight)) in OCTAVES.into_iter().enumerate() {
        let key = hash(((seed as u64) << 32) | ((channel as u64) << 8) | octave as u64);
        let start = unit(hash(key ^ 0x5bd1_e995));
        sum += weight * gradient(key, cells * rate + start);
        weights += weight;
    }
    // Gradient noise lingers near 0; this lifts small values, keeping
    // -1, 0 and 1 where they are, so that the motion is felt.
    let x = (sum / weights).clamp(-1.0, 1.0);
    LIFT * x / (1.0 + (LIFT - 1.0) * x.abs())
}

/// How much [`noise`] lifts values near 0: three times at 0.
const LIFT: f64 = 3.0;

/// One-dimensional gradient (Perlin) noise at `x`, from -1 to 1: 0 on
/// every lattice point, leaving it with a slope from -1 to 1 the `key`
/// chooses, blended between the two points around `x` by a quintic so
/// that its speed changes smoothly too.
fn gradient(key: u64, x: f64) -> f64 {
    let cell = x.floor();
    let (i, f) = (cell as i64, x - cell);
    let slope =
        |i: i64| 2.0 * unit(hash(key ^ (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))) - 1.0;
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    // At most 0.5 either way, with slopes of 1 and -1 at f = 0.5.
    2.0 * (slope(i) * f * (1.0 - s) + slope(i + 1) * (f - 1.0) * s)
}

/// SplitMix64's finalizer: every bit of `x` changes about half of the
/// bits of the result.
fn hash(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The top 53 bits of `bits` as a number from 0 up to 1.
fn unit(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shake(json: &str) -> Shake {
        serde_json::from_str(json).unwrap()
    }

    /// `count` moments `step` seconds apart from 0.
    fn sweep(count: usize, step: f64) -> impl Iterator<Item = f64> {
        (0..count).map(move |n| n as f64 * step)
    }

    #[test]
    fn the_same_moment_gives_the_same_jolt() {
        let a = shake(r#"{"amount": 0.03, "rotation": 2, "scale": 0.05, "seed": 7}"#);
        let b = a.clone();
        for t in sweep(500, 0.0137) {
            assert_eq!(a.at(t), b.at(t));
        }
        // Whatever came before.
        let once = a.at(3.21);
        let _ = a.at(9.0);
        assert_eq!(a.at(3.21), once);
    }

    #[test]
    fn it_never_goes_past_its_peaks() {
        let s = shake(r#"{"amount": 0.04, "rotation": 3, "scale": 0.1, "frequency": 20}"#);
        let mut most = [0f64; 4];
        for t in sweep(200_000, 0.0011) {
            let jolt = s.at(t);
            for (m, v) in most.iter_mut().zip([
                jolt.offset[0] / 0.04,
                jolt.offset[1] / 0.04,
                jolt.rotation / 3.0,
                (jolt.scale - 1.0) / 0.1,
            ]) {
                assert!(v.abs() <= 1.0 + 1e-12, "{v} at {t}");
                *m = m.max(v.abs());
            }
        }
        // And it gets near them.
        assert!(most.iter().all(|&m| m > 0.6), "{most:?}");
    }

    #[test]
    fn it_moves_smoothly_and_no_faster_than_its_frequency_allows() {
        let s = shake(r#"{"amount": 0.02, "frequency": 12}"#);
        let dt = 1e-4;
        let mut largest: f64 = 0.0;
        for t in sweep(20_000, 0.00123) {
            let (a, b) = (s.at(t), s.at(t + dt));
            let moved = (b.offset[0] - a.offset[0]).abs() / 0.02;
            largest = largest.max(moved);
        }
        // Slopes of at most 1 blended by a quintic, doubled and lifted
        // three times: well under 12 amounts per cell.
        let bound = 12.0 * 12.0 * dt;
        assert!(largest < bound, "{largest} >= {bound}");
        assert!(largest > 0.0);
    }

    #[test]
    fn it_averages_out_to_no_motion() {
        let s = shake(r#"{"amount": 1e-1, "rotation": 10, "scale": 0.2}"#);
        let count = 100_000;
        let mut sums = [0f64; 4];
        let mut squares = 0.0;
        for t in sweep(count, 0.0173) {
            let jolt = s.at(t);
            let values = [
                jolt.offset[0] / 0.1,
                jolt.offset[1] / 0.1,
                jolt.rotation / 10.0,
                (jolt.scale - 1.0) / 0.2,
            ];
            squares += values[0] * values[0];
            for (sum, v) in sums.iter_mut().zip(values) {
                *sum += v;
            }
        }
        for sum in sums {
            assert!((sum / count as f64).abs() < 0.02, "{}", sum / count as f64);
        }
        // About a third of the peak, typically.
        let rms = (squares / count as f64).sqrt();
        assert!((0.3..0.45).contains(&rms), "{rms}");
    }

    #[test]
    fn channels_and_seeds_differ() {
        let one = shake(r#"{"amount": 0.02, "rotation": 1}"#);
        let other = shake(r#"{"amount": 0.02, "rotation": 1, "seed": 1}"#);
        let mut same_seed = 0;
        let mut across_down = 0;
        for t in sweep(1000, 0.0101) {
            let (a, b) = (one.at(t), other.at(t));
            same_seed += (a.offset == b.offset) as usize;
            across_down += (a.offset[0] == a.offset[1]) as usize;
        }
        assert_eq!((same_seed, across_down), (0, 0));
    }

    #[test]
    fn nothing_moves_where_every_peak_is_zero() {
        let s = shake(r#"{"amount": [{"t": 0, "v": 0.02, "ease": "out"}, {"t": 0.25, "v": 0}]}"#);
        assert_ne!(s.at(0.1), Jolt::NONE);
        assert_eq!(s.at(0.25), Jolt::NONE);
        assert_eq!(s.at(4.0), Jolt::NONE);
        assert!(!s.is_still());
        assert!(shake(r#"{"amount": 0}"#).is_still());
        assert!(shake(r#"{"amount": [{"t": 0, "v": 0}, {"t": 1, "v": 0}]}"#).is_still());
        assert!(!shake(r#"{"amount": 0, "scale": 0.1}"#).is_still());
    }

    #[test]
    fn shifting_keeps_the_motion_in_place() {
        let whole = shake(
            r#"{"amount": [{"t": 0, "v": 0.05}, {"t": 2, "v": 0, "ease": "out"}], "rotation": 2, "seed": 3}"#,
        );
        // The clip's start moves 0.7 s later: its keys and its noise 0.7 s
        // earlier.
        let mut rest = whole.clone();
        rest.shift(-0.7);
        assert_eq!(rest.phase, 0.7);
        for n in 0..40 {
            // Frames of the second half at 30 fps.
            let t = n as f64 / 30.0;
            assert_eq!(rest.at(t), whole.at(t + 0.7), "frame {n}");
        }
        // A third of a second is kept exactly, not tidied.
        let mut third = whole.clone();
        third.shift(-1.0 / 3.0);
        assert_eq!(third.phase, 1.0 / 3.0);
    }

    #[test]
    fn defaults_are_left_out_when_written() {
        let s = shake("{}");
        assert_eq!(s, Shake::default());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
        let full =
            r#"{"amount":0.03,"frequency":8.0,"rotation":1.5,"scale":0.02,"seed":4,"phase":0.5}"#;
        let read = shake(full);
        assert_eq!(serde_json::to_string(&read).unwrap(), full);
        assert!(serde_json::from_str::<Shake>(r#"{"amont": 1}"#).is_err());
    }

    #[test]
    fn peaks_include_overshoot() {
        let s = shake(
            r#"{"amount": [{"t": 0, "v": 0, "ease": "out_back"}, {"t": 1, "v": 0.1}], "rotation": 4}"#,
        );
        let peaks = s.peaks();
        assert!(peaks.offset[0] > 0.1 && peaks.rotation == 4.0 && peaks.scale == 1.0);
    }
}
