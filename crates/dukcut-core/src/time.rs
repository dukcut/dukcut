//! Exact time arithmetic.
//!
//! Time is stored as an integer count of *flicks* (1/705_600_000 s). That base
//! divides evenly by every common frame rate (24, 25, 30, 60, 120 and their
//! NTSC 1000/1001 variants) and audio sample rate (44.1k, 48k, 96k), so frame
//! and sample boundaries never accumulate rounding error.

use std::fmt;
use std::ops::{Add, Sub};

use serde::{Deserialize, Serialize, Serializer};

pub const FLICKS_PER_SECOND: i64 = 705_600_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(pub i64);

impl Time {
    pub const ZERO: Time = Time(0);

    pub fn from_secs_f64(secs: f64) -> Self {
        Time((secs * FLICKS_PER_SECOND as f64).round() as i64)
    }

    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / FLICKS_PER_SECOND as f64
    }

    /// Converts a timestamp expressed in `num/den` seconds units (an FFmpeg
    /// time base), rounding to the nearest flick.
    pub fn from_timebase(ts: i64, num: i32, den: i32) -> Self {
        let n = ts as i128 * num as i128 * FLICKS_PER_SECOND as i128;
        let d = den as i128;
        Time(((n + d / 2).div_euclid(d)) as i64)
    }

    /// Index of the audio sample playing at this time.
    pub fn sample_index(self, sample_rate: u32) -> i64 {
        (self.0 as i128 * sample_rate as i128).div_euclid(FLICKS_PER_SECOND as i128) as i64
    }

    /// Index of the frame boundary nearest to this time.
    pub fn round_to_frame(self, rate: FrameRate) -> i64 {
        let n = self.0 as i128 * rate.num as i128;
        let d = FLICKS_PER_SECOND as i128 * rate.den as i128;
        (2 * n + d).div_euclid(2 * d) as i64
    }

    /// Index of the frame being displayed at this time.
    pub fn frame_index(self, rate: FrameRate) -> i64 {
        let n = self.0 as i128 * rate.num as i128;
        let d = FLICKS_PER_SECOND as i128 * rate.den as i128;
        n.div_euclid(d) as i64
    }
}

impl Add for Time {
    type Output = Time;
    fn add(self, rhs: Time) -> Time {
        Time(self.0 + rhs.0)
    }
}

impl Sub for Time {
    type Output = Time;
    fn sub(self, rhs: Time) -> Time {
        Time(self.0 - rhs.0)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}s", self.as_secs_f64())
    }
}

impl schemars::JsonSchema for Time {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Seconds".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"description": "Seconds, to the microsecond.", "type": "number"})
    }
}

/// Serialized as seconds.
impl Serialize for Time {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64((self.as_secs_f64() * 1e6).round() / 1e6)
    }
}

/// Frames per second as an exact fraction (e.g. 30000/1001).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "FrameRateRepr")]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub fn new(num: u32, den: u32) -> Self {
        assert!(num > 0 && den > 0, "frame rate must be positive");
        FrameRate { num, den }
    }

    /// Start time of frame `index`.
    pub fn frame_time(self, index: i64) -> Time {
        let n = index as i128 * FLICKS_PER_SECOND as i128 * self.den as i128;
        Time(n.div_euclid(self.num as i128) as i64)
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Whether two fractions denote the same rate (`30/1` and `60/2` do).
    pub fn is_same_rate(self, other: FrameRate) -> bool {
        self.num as u64 * other.den as u64 == other.num as u64 * self.den as u64
    }

    /// Interprets a decimal rate, mapping NTSC values such as 29.97 and
    /// 23.976 to their exact 1000/1001 fractions.
    pub fn from_f64(fps: f64) -> Option<Self> {
        if !fps.is_finite() || fps <= 0.0 || fps > 1000.0 {
            return None;
        }
        if fps.fract() == 0.0 {
            return Some(FrameRate::new(fps as u32, 1));
        }
        let ntsc = fps * 1001.0 / 1000.0;
        if (ntsc - ntsc.round()).abs() < 0.005 {
            return Some(FrameRate::new(ntsc.round() as u32 * 1000, 1001));
        }
        Some(FrameRate::new((fps * 1000.0).round() as u32, 1000))
    }

    /// Parses `"30"`, `"29.97"` or `"30000/1001"`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.split_once('/') {
            Some((num, den)) => match (num.trim().parse(), den.trim().parse()) {
                (Ok(num), Ok(den)) if num > 0 && den > 0 => Some(FrameRate::new(num, den)),
                _ => None,
            },
            None => FrameRate::from_f64(text.trim().parse().ok()?),
        }
    }
}

/// `30` for whole rates, otherwise three decimals (`29.970`).
impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.num.is_multiple_of(self.den) {
            write!(f, "{}", self.num / self.den)
        } else {
            write!(f, "{:.3}", self.as_f64())
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FrameRateRepr {
    Number(f64),
    Text(String),
}

impl TryFrom<FrameRateRepr> for FrameRate {
    type Error = String;

    fn try_from(repr: FrameRateRepr) -> Result<Self, String> {
        let parsed = match &repr {
            FrameRateRepr::Number(fps) => FrameRate::from_f64(*fps),
            FrameRateRepr::Text(text) => FrameRate::parse(text),
        };
        parsed.ok_or_else(|| {
            "invalid fps, expected a number like 30 or 29.97, or a fraction like \"30000/1001\""
                .into()
        })
    }
}

impl schemars::JsonSchema for FrameRate {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "FrameRate".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "Frames per second: a number (30, 29.97) or an exact fraction (\"30000/1001\").",
            "anyOf": [{"type": "number", "exclusiveMinimum": 0}, {"type": "string", "pattern": "^[0-9]+/[0-9]+$"}]
        })
    }
}

/// A number for whole rates, otherwise the exact `"num/den"` fraction.
impl Serialize for FrameRate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.num.is_multiple_of(self.den) {
            serializer.serialize_u32(self.num / self.den)
        } else {
            serializer.serialize_str(&format!("{}/{}", self.num, self.den))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_frames_round_trip_without_drift() {
        let rate = FrameRate::new(30000, 1001);
        // ~10 hours of 29.97 fps footage.
        for index in [0, 1, 2, 1799, 107_892, 1_078_920] {
            assert_eq!(rate.frame_time(index).frame_index(rate), index);
        }
    }

    #[test]
    fn decimal_ntsc_rates_become_exact_fractions() {
        assert_eq!(
            FrameRate::from_f64(29.97),
            Some(FrameRate::new(30000, 1001))
        );
        assert_eq!(
            FrameRate::from_f64(23.976),
            Some(FrameRate::new(24000, 1001))
        );
        assert_eq!(FrameRate::from_f64(25.0), Some(FrameRate::new(25, 1)));
        assert_eq!(FrameRate::from_f64(12.5), Some(FrameRate::new(12500, 1000)));
        assert_eq!(
            FrameRate::parse("60000/1001"),
            Some(FrameRate::new(60000, 1001))
        );
        assert_eq!(FrameRate::parse("0"), None);
    }

    #[test]
    fn timebase_conversion_is_exact_for_common_bases() {
        assert_eq!(
            Time::from_timebase(90_000, 1, 90_000),
            Time(FLICKS_PER_SECOND)
        );
        assert_eq!(
            Time::from_timebase(48_000, 1, 48_000),
            Time(FLICKS_PER_SECOND)
        );
        assert_eq!(
            Time::from_timebase(1001, 1, 30_000),
            FrameRate::new(30000, 1001).frame_time(1)
        );
    }
}
