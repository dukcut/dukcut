//! Track mattes and the luma key: a clip's picture shown only where another
//! track's picture says, or where it is bright (or dark) enough.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, is_default};

/// Shows a clip's picture only where what a video track draws at the same
/// moment says: through the letters of a text, a shape, a logo, a brush
/// stroke. The track is the matte and is not drawn itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Matte {
    /// Id of a video track of the same timeline (the project's, or the
    /// composition the clip is in). Its clips are drawn only as this
    /// clip's matte, never by themselves; where it draws nothing the clip
    /// is hidden.
    pub track: String,
    /// What of the track's picture lets the clip through: `alpha`, where
    /// it covers (the default), or `luma`, how bright it is, times where
    /// it covers.
    #[serde(default, skip_serializing_if = "is_default")]
    pub from: MatteFrom,
    /// Shows the clip where the matte does not let it through instead: the
    /// matte cuts a hole.
    #[serde(default, skip_serializing_if = "is_default")]
    pub invert: bool,
}

/// What of a matte's picture lets the clip through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MatteFrom {
    /// How much of each pixel the matte covers.
    #[default]
    Alpha,
    /// How bright the matte is, from black (hidden) to white (shown),
    /// times how much of each pixel it covers.
    Luma,
}

impl MatteFrom {
    pub fn name(self) -> &'static str {
        match self {
            MatteFrom::Alpha => "alpha",
            MatteFrom::Luma => "luma",
        }
    }
}

/// Makes the dark (or bright) parts of a picture transparent: stock
/// elements shot on black (smoke, sparks, light leaks), or a white
/// background. Brightness is the picture's luma from black (0) to white
/// (1). Every number can be animated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LumaKey {
    /// What is kept: `bright` (the default) removes what is dark, `dark`
    /// removes what is bright.
    #[serde(default, skip_serializing_if = "is_default")]
    pub keep: LumaKeep,
    /// How close to black (with `keep: dark`, to white) a pixel may be and
    /// still be removed entirely, from 0 to 1. Default 0.1.
    #[serde(
        default = "default_threshold",
        skip_serializing_if = "is_default_threshold"
    )]
    pub threshold: Animated<f64>,
    /// How much farther than `threshold` pixels fade from transparent to
    /// opaque, from 0 (a hard edge) to 1. Default 0.2.
    #[serde(
        default = "default_softness",
        skip_serializing_if = "is_default_softness"
    )]
    pub softness: Animated<f64>,
    /// Takes the black (with `keep: dark`, the white) out of the colors of
    /// what is left partly transparent, so a spark keyed from black has no
    /// dark fringe. Default `true`.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub unmultiply: bool,
}

/// What a luma key keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LumaKeep {
    /// Removes what is dark: elements shot on black.
    #[default]
    Bright,
    /// Removes what is bright: a white background.
    Dark,
}

impl LumaKey {
    /// Each number by name.
    pub fn values(&self) -> [(&'static str, &Animated<f64>); 2] {
        [("threshold", &self.threshold), ("softness", &self.softness)]
    }

    /// Whether no number is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value)| value.fixed().is_some())
    }

    /// Moves its animation keys by `seconds`.
    pub fn shift(&mut self, seconds: f64) {
        self.threshold.shift(seconds);
        self.softness.shift(seconds);
    }
}

fn default_threshold() -> Animated<f64> {
    Animated::Fixed(0.1)
}

fn is_default_threshold(value: &Animated<f64>) -> bool {
    *value == default_threshold()
}

fn default_softness() -> Animated<f64> {
    Animated::Fixed(0.2)
}

fn is_default_softness(value: &Animated<f64>) -> bool {
    *value == default_softness()
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}
