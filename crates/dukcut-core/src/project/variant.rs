//! Variants: the same project at another size or aspect.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Animated, Background, is_default};
use crate::FrameRate;

/// The project at another size: its whole picture fitted into a canvas
/// of `width` × `height`, after its `ops` have changed it in memory. The
/// project file itself stays as it is. `render --variant NAME` and the
/// other commands that take `--variant` show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    /// Even number of pixels.
    pub width: u32,
    /// Even number of pixels.
    pub height: u32,
    /// Another frame rate; the project's when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<FrameRate>,
    /// How the project's picture goes into the variant's canvas: `cover`
    /// (the default) fills it and crops what is left over, `contain` shows
    /// all of it with `background` around it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: VariantFit,
    /// With `cover`, the point of the project's picture kept in view, as
    /// `[x, y]` fractions of it: `[0.5, 0.5]` (the default) crops evenly
    /// from both sides, `[0, 0.5]` keeps its left edge. It may move
    /// through keyframes, their `t` in timeline seconds: the `reframe`
    /// edit writes them to follow the subject.
    #[serde(default = "default_focus", skip_serializing_if = "is_default_focus")]
    pub focus: Animated<[f64; 2]>,
    /// Shown around the picture with `contain`, and wherever the project
    /// shows its own background; the project's background when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// Ids of the project's tracks drawn straight onto the variant's
    /// canvas, over the fitted picture and in the variant's own
    /// coordinates, instead of being fitted with the rest: captions kept
    /// whole and readable on a vertical canvas. Their `position` and text
    /// `size` are fractions of the variant's canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlay: Vec<String>,
    /// Edit operations (as `dukcut edit` takes them) applied in order to a
    /// copy of the project before it is fitted: to hide a track, move a
    /// caption or resize a title in this variant only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::edit::Op>")]
    pub ops: Vec<Value>,
    /// Free text about the variant. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How a variant fits the project's picture into its canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum VariantFit {
    /// Fills the canvas, cropping the picture where its aspect differs.
    #[default]
    Cover,
    /// Shows the whole picture, with `background` where it does not reach.
    Contain,
}

/// The middle of the picture: what `focus` is when not given.
pub const MIDDLE: [f64; 2] = [0.5, 0.5];

fn default_focus() -> Animated<[f64; 2]> {
    Animated::Fixed(MIDDLE)
}

fn is_default_focus(focus: &Animated<[f64; 2]>) -> bool {
    *focus == default_focus()
}
