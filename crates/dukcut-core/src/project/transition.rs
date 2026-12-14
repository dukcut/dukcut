//! Transitions between clips.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Color, black, is_black, is_default, is_zero};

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
    /// An edge moving in `direction` uncovers the second picture. With
    /// `softness` above 0, the edge is feathered across that fraction of the
    /// travel axis.
    Wipe {
        duration: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        direction: Direction,
        /// Feather width as a fraction of the travel axis, from 0 (hard edge,
        /// default) to 1.
        #[serde(default, skip_serializing_if = "is_zero")]
        softness: f64,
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
    /// The first picture zooms in (or `out`) ever faster, blurred along its
    /// motion; at the cut the second takes over mid-zoom and slows to rest.
    Zoom {
        duration: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        zoom: Zoom,
        /// How long the shutter of the move's motion blur is open, as a
        /// fraction of the time between two frames, centred on each frame:
        /// from 0 (no blur, a hard cut in the middle) to 2. Default 1.5:
        /// the frames around the cut each see a little of the other
        /// picture.
        #[serde(
            default = "default_shutter",
            skip_serializing_if = "is_default_shutter"
        )]
        shutter: f64,
    },
    /// A whip pan: the first picture flies off in `direction` ever faster,
    /// streaked by its motion; the second arrives still moving and slows to
    /// rest.
    Whip {
        duration: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        direction: Direction,
        /// As for `zoom`.
        #[serde(
            default = "default_shutter",
            skip_serializing_if = "is_default_shutter"
        )]
        shutter: f64,
    },
    /// Both pictures turn about the center, the first ever faster, the
    /// second slowing to rest, blurred along the turn.
    Spin {
        duration: f64,
        /// Degrees turned in all, half by the cut: clockwise, or
        /// counter-clockwise when negative. Default 360.
        #[serde(default = "full_turn", skip_serializing_if = "is_full_turn")]
        angle: f64,
        /// As for `zoom`.
        #[serde(
            default = "default_shutter",
            skip_serializing_if = "is_default_shutter"
        )]
        shutter: f64,
    },
}

fn default_shutter() -> f64 {
    TRANSITION_SHUTTER
}

fn is_default_shutter(value: &f64) -> bool {
    *value == default_shutter()
}

fn full_turn() -> f64 {
    360.0
}

fn is_full_turn(value: &f64) -> bool {
    *value == full_turn()
}

/// The shutter of a `zoom`, `whip` or `spin` unless it says otherwise: a
/// frame and a half, so that the frames either side of the cut each see a
/// little of the other picture.
pub const TRANSITION_SHUTTER: f64 = 1.5;

/// The values a montage transition's `shutter` may take, and how to say it.
pub const TRANSITION_SHUTTER_RANGE: (f64, f64, &str) = (0.0, 2.0, "between 0 and 2");

/// How far a `spin` may turn either way, in degrees.
pub const MOST_SPIN: f64 = 1440.0;

/// The values a `wipe` transition's `softness` may take, and how to say it.
pub const WIPE_SOFTNESS_RANGE: (f64, f64, &str) = (0.0, 1.0, "between 0 and 1");

impl Transition {
    pub fn duration(&self) -> f64 {
        match self {
            Transition::Dissolve { duration }
            | Transition::Dip { duration, .. }
            | Transition::Wipe { duration, .. }
            | Transition::Slide { duration, .. }
            | Transition::Push { duration, .. }
            | Transition::Zoom { duration, .. }
            | Transition::Whip { duration, .. }
            | Transition::Spin { duration, .. } => *duration,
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
            Transition::Zoom { .. } => "zoom",
            Transition::Whip { .. } => "whip",
            Transition::Spin { .. } => "spin",
        }
    }

    /// The shutter of a `zoom`, `whip` or `spin`, which blur the move
    /// they make; `None` for the others.
    pub fn shutter(&self) -> Option<f64> {
        match self {
            Transition::Zoom { shutter, .. }
            | Transition::Whip { shutter, .. }
            | Transition::Spin { shutter, .. } => Some(*shutter),
            _ => None,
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

/// Which way a `zoom` goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Zoom {
    /// Toward the middle of the picture: it grows.
    #[default]
    In,
    /// Away from it: the picture shrinks, mirrored copies of it around it.
    Out,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Transition {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn montage_kinds_round_trip_with_their_defaults_left_out() {
        for (json, expected) in [
            (
                r#"{"kind":"zoom","duration":0.3}"#,
                Transition::Zoom {
                    duration: 0.3,
                    zoom: Zoom::In,
                    shutter: 1.5,
                },
            ),
            (
                r#"{"kind":"zoom","duration":0.3,"zoom":"out","shutter":0.5}"#,
                Transition::Zoom {
                    duration: 0.3,
                    zoom: Zoom::Out,
                    shutter: 0.5,
                },
            ),
            (
                r#"{"kind":"whip","duration":0.4,"direction":"up"}"#,
                Transition::Whip {
                    duration: 0.4,
                    direction: Direction::Up,
                    shutter: 1.5,
                },
            ),
            (
                r#"{"kind":"spin","duration":0.4,"angle":-180.0,"shutter":0.0}"#,
                Transition::Spin {
                    duration: 0.4,
                    angle: -180.0,
                    shutter: 0.0,
                },
            ),
        ] {
            let parsed = parse(json);
            assert_eq!(parsed, expected, "{json}");
            assert_eq!(serde_json::to_string(&parsed).unwrap(), json);
        }
        let spin = parse(r#"{"kind": "spin", "duration": 0.3}"#);
        assert_eq!(spin.shutter(), Some(1.5));
        assert_eq!(spin.name(), "spin");
        assert_eq!(parse(r#"{"kind": "push", "duration": 1}"#).shutter(), None);
        // A field of another kind is refused.
        assert!(
            serde_json::from_str::<Transition>(r#"{"kind": "whip", "duration": 1, "zoom": "in"}"#)
                .is_err()
        );
    }
}
