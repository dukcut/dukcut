//! Transitions between clips.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Color, black, is_black, is_default};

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
