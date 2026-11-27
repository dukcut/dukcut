//! Motion blur: what a camera shows of things that move while its shutter
//! is open.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Animated;

/// Blurs what moves during each frame along the way it moves, as a camera
/// whose shutter stays open part of the frame would: the motion dukcut
/// gives the clip itself (animated `scale`, `position` and `rotation`, and
/// its `shake`; on an adjustment clip, the motion it gives everything
/// beneath it), and with `footage`, the motion inside the clip's own
/// footage, found by optical flow. `{}` turns on both at the film
/// standard's half-frame shutter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MotionBlur {
    /// How long the shutter is open, as a fraction of the time between two
    /// frames, centred on the frame's time: from 0 (no blur) to 2. 0.5 (the
    /// default) is film's 180° shutter, 1 blurs each thing the whole way it
    /// moves from one frame to the next, and above 1 overlaps the frames
    /// around it for an exaggerated streak. Can be animated.
    #[serde(
        default = "default_shutter",
        skip_serializing_if = "is_default_shutter"
    )]
    pub shutter: Animated<f64>,
    /// Whether motion inside the footage of a clip that plays a video is
    /// blurred too, along the motion found between its source frames:
    /// what the camera that recorded it would have shown with that shutter.
    /// Costs a motion estimate per source frame. It does nothing for
    /// pictures, text, shapes, compositions and adjustment clips. Default
    /// true.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub footage: bool,
}

fn default_shutter() -> Animated<f64> {
    Animated::Fixed(0.5)
}

fn is_default_shutter(value: &Animated<f64>) -> bool {
    *value == default_shutter()
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

impl Default for MotionBlur {
    fn default() -> Self {
        MotionBlur {
            shutter: default_shutter(),
            footage: true,
        }
    }
}

/// The values `shutter` may take, and how to say it.
pub const SHUTTER_RANGE: (f64, f64, &str) = (0.0, 2.0, "between 0 and 2");

impl MotionBlur {
    /// Whether it never blurs anything: every value of its shutter,
    /// keyframes included, is 0.
    pub fn is_off(&self) -> bool {
        self.shutter.values().iter().all(|v| *v == 0.0)
    }

    /// The shutter `seconds` after the clip's start, kept inside its range.
    pub fn shutter_at(&self, seconds: f64) -> f64 {
        let (low, high, _) = SHUTTER_RANGE;
        self.shutter.at(seconds).unwrap_or(0.5).clamp(low, high)
    }

    /// Moves its keys by `seconds`.
    pub(super) fn shift(&mut self, seconds: f64) {
        self.shutter.shift(seconds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_left_out_when_written() {
        let blur: MotionBlur = serde_json::from_str("{}").unwrap();
        assert_eq!(blur, MotionBlur::default());
        assert_eq!(serde_json::to_string(&blur).unwrap(), "{}");
        let full = r#"{"shutter":1.5,"footage":false}"#;
        let read: MotionBlur = serde_json::from_str(full).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), full);
        assert!(serde_json::from_str::<MotionBlur>(r#"{"shuter": 1}"#).is_err());
    }

    #[test]
    fn a_shutter_of_zero_is_off_and_values_stay_in_range() {
        let blur = |json: &str| serde_json::from_str::<MotionBlur>(json).unwrap();
        assert!(blur(r#"{"shutter": 0}"#).is_off());
        assert!(blur(r#"{"shutter": [{"t": 0, "v": 0}, {"t": 1, "v": 0}]}"#).is_off());
        let ramp = blur(r#"{"shutter": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}"#);
        assert!(!ramp.is_off());
        assert_eq!(ramp.shutter_at(0.5), 0.5);
        assert_eq!(ramp.shutter_at(-1.0), 0.0, "held before the first key");
        let over = blur(r#"{"shutter": [{"t": 0, "v": 0, "ease": "out_back"}, {"t": 1, "v": 2}]}"#);
        assert!((0.0..=2.0).contains(&over.shutter_at(0.8)));
    }
}
