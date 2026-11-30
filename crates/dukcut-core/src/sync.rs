//! How two recordings of the same moment line up, found from their sound
//! by the engine (`dukcut sync`, the `sync` edit).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where a recording sits against a reference recording of the same
/// moment: a moment `t` seconds into the reference is
/// `(t - offset) × (1 + drift_ppm / 1 000 000)` seconds into the other.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Match {
    /// Seconds into the reference at which the other begins; negative when
    /// it began earlier.
    pub offset: f64,
    /// From 0 (nothing in common) to 1 (one clear answer): how far the best
    /// match stands above the next best one. Below 0.4 the files do not
    /// share their sound: unrelated ones come out under 0.2.
    pub confidence: f64,
    /// How much faster the other's clock runs, in millionths: two
    /// recorders at a nominal 48 kHz differ by tens. Measured only where
    /// they share at least 20 seconds of sound.
    pub drift_ppm: Option<f64>,
    /// Seconds of sound the two share.
    pub overlap: f64,
    /// Seconds of the reference's sound.
    pub reference_duration: f64,
    /// Seconds of the other's sound.
    pub duration: f64,
}

impl Match {
    /// The other's clock against the reference's: `1 + drift`.
    pub fn rate(&self) -> f64 {
        1.0 + self.drift_ppm.unwrap_or(0.0) * 1e-6
    }

    /// Seconds into the other at `seconds` into the reference.
    pub fn other_at(&self, seconds: f64, drift: bool) -> f64 {
        let rate = if drift { self.rate() } else { 1.0 };
        (seconds - self.offset) * rate
    }

    /// Seconds into the reference at `seconds` into the other.
    pub fn reference_at(&self, seconds: f64, drift: bool) -> f64 {
        let rate = if drift { self.rate() } else { 1.0 };
        self.offset + seconds / rate
    }

    /// The match without drift that is exact `seconds` into the reference.
    pub fn at(&self, seconds: f64) -> Match {
        Match {
            offset: seconds - self.other_at(seconds, true),
            drift_ppm: None,
            ..*self
        }
    }
}

/// The least confidence the `sync` edit accepts without `force`.
pub const MIN_CONFIDENCE: f64 = 0.4;
