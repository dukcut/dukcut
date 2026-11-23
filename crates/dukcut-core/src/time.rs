//! Exact time arithmetic.
//!
//! Time is stored as an integer count of *flicks* (1/705_600_000 s). That base
//! divides evenly by every common frame rate (24, 25, 30, 60, 120 and their
//! NTSC 1000/1001 variants) and audio sample rate (44.1k, 48k, 96k), so frame
//! and sample boundaries never accumulate rounding error.

use std::fmt;
use std::ops::{Add, Sub};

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

/// Frames per second as an exact fraction (e.g. 30000/1001).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
