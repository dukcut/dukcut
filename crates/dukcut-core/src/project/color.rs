//! Colors, backgrounds and gradients.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, fixed_one, is_default, is_fixed_one};

/// An opaque color written as `"#rrggbb"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub [u8; 3]);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let hex = text
            .strip_prefix('#')
            .filter(|h| h.len() == 6 && h.is_ascii());
        let channel = |i: usize| hex.and_then(|h| u8::from_str_radix(&h[i..i + 2], 16).ok());
        match (channel(0), channel(2), channel(4)) {
            (Some(r), Some(g), Some(b)) => Ok(Color([r, g, b])),
            _ => Err(format!("invalid color {text:?}, expected \"#rrggbb\"")),
        }
    }
}

impl From<Color> for String {
    fn from(Color([r, g, b]): Color) -> String {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

impl JsonSchema for Color {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Color".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "string", "pattern": "^#[0-9a-fA-F]{6}$", "description": "An opaque color written as \"#rrggbb\"."})
    }
}

/// What the output shows where no clip covers the canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Background {
    /// One color.
    Color(Color),
    /// A gradient across the whole canvas. It cannot be animated; stops
    /// that are not opaque are drawn over black.
    Gradient(Gradient),
    /// `"transparent"`: nothing, for an overlay to put over other video.
    /// Rendered with its transparency into ProRes 4444 (`.mov`), VP9
    /// (`.webm`) and PNG frames; anything else shows black there.
    Transparent(Transparent),
}

/// The background `"transparent"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Transparent;

impl TryFrom<String> for Transparent {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match text.as_str() {
            "transparent" => Ok(Transparent),
            _ => Err(format!("expected \"transparent\", not {text:?}")),
        }
    }
}

impl From<Transparent> for String {
    fn from(_: Transparent) -> String {
        "transparent".into()
    }
}

impl JsonSchema for Transparent {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Transparent".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"const": "transparent", "description": "No background: the output is transparent where no clip covers it."})
    }
}

impl Default for Background {
    fn default() -> Self {
        Background::Color(Color::default())
    }
}

/// A fill that goes from one color to the next: `{"stops": ["#ff512f",
/// "#dd2476"]}` runs from top to bottom. Positions are fractions of the box
/// of what it fills. Every number and color in it can be animated; the
/// number of stops cannot.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: GradientKind,
    /// Direction of a `linear` gradient in degrees, as in CSS: the way it
    /// goes, clockwise from up. `180` (the default) runs from top to
    /// bottom, `90` from left to right, `0` from bottom to top. Can be
    /// animated.
    #[serde(
        default = "default_gradient_angle",
        skip_serializing_if = "is_default_gradient_angle"
    )]
    pub angle: Animated<f64>,
    /// Center of a `radial` gradient as fractions of the box: `[0, 0]` is
    /// its top-left corner, `[0.5, 0.5]` (the default) its middle. Can be
    /// animated.
    #[serde(
        default = "default_gradient_center",
        skip_serializing_if = "is_default_gradient_center"
    )]
    pub center: Animated<[f64; 2]>,
    /// Distance from `center` at which a `radial` gradient reaches its last
    /// stop, as a fraction of the box (stretched with it, so the circle is
    /// an ellipse in a box that is not square): `0.5` reaches the middle of
    /// the sides from the middle. The farthest corner when omitted. Can be
    /// animated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<Animated<f64>>,
    /// Two or more colors, from the start of the gradient to its end:
    /// `"#rrggbb"`, or `{"at": 0.5, "color": "#rrggbb", "opacity": 0.8}`.
    /// Stops without `at` are spread evenly between their neighbours, the
    /// first at 0 and the last at 1.
    pub stops: Vec<GradientStop>,
}

// Written by hand so that a gradient that does not move writes what it
// wrote before its center, radius and stops' places could be animated:
// the piece keys made of it stay valid.
impl std::fmt::Debug for Gradient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gradient")
            .field("kind", &self.kind)
            .field("angle", &self.angle)
            .field("center", &Plain(&self.center))
            .field("radius", &self.radius.as_ref().map(Plain))
            .field("stops", &self.stops)
            .finish()
    }
}

/// An animated value written as the value alone when it is fixed.
struct Plain<'a, T>(&'a Animated<T>);

impl<T: std::fmt::Debug> std::fmt::Debug for Plain<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Animated::Fixed(value) => value.fmt(f),
            keys => keys.fmt(f),
        }
    }
}

impl Gradient {
    /// Whether it stays as it is for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.angle.fixed().is_some()
            && self.center.fixed().is_some()
            && self.radius.as_ref().is_none_or(|r| r.fixed().is_some())
            && self.stops.iter().all(GradientStop::is_fixed)
    }

    /// Where each stop lies `seconds` into the clip, from 0 to 1, missing
    /// ones filled in as in CSS: the first at 0, the last at 1, others
    /// evenly between their neighbours. As in CSS too, a stop that has
    /// moved before the one ahead of it is held at that one's place.
    pub fn positions(&self, seconds: f64) -> Vec<f64> {
        let mut at: Vec<Option<f64>> = self
            .stops
            .iter()
            .map(|stop| stop.at(seconds).map(|at| at.clamp(0.0, 1.0)))
            .collect();
        if let Some(first) = at.first_mut() {
            first.get_or_insert(0.0);
        }
        if let Some(last) = at.last_mut() {
            last.get_or_insert(1.0);
        }
        // Held at the largest place ahead of it.
        let mut ahead = 0.0f64;
        for value in at.iter_mut().flatten() {
            ahead = ahead.max(*value);
            *value = ahead;
        }
        let mut out: Vec<f64> = Vec::with_capacity(at.len());
        for index in 0..at.len() {
            let value = match at[index] {
                Some(value) => value,
                None => {
                    // Between the one before and the next one that says.
                    let from = out[index - 1];
                    let (ahead, to) = (index + 1..at.len())
                        .find_map(|next| at[next].map(|to| (next - index + 1, to)))
                        .unwrap_or((1, from));
                    from + (to - from) / ahead as f64
                }
            };
            out.push(value);
        }
        out
    }

    pub(super) fn shift(&mut self, seconds: f64) {
        self.angle.shift(seconds);
        self.center.shift(seconds);
        if let Some(radius) = &mut self.radius {
            radius.shift(seconds);
        }
        for stop in &mut self.stops {
            if let GradientStop::At(stop) = stop {
                if let Some(at) = &mut stop.at {
                    at.shift(seconds);
                }
                stop.color.shift(seconds);
                stop.opacity.shift(seconds);
            }
        }
    }
}

fn default_gradient_angle() -> Animated<f64> {
    Animated::Fixed(180.0)
}

fn is_default_gradient_angle(angle: &Animated<f64>) -> bool {
    *angle == default_gradient_angle()
}

fn default_gradient_center() -> Animated<[f64; 2]> {
    Animated::Fixed([0.5, 0.5])
}

fn is_default_gradient_center(center: &Animated<[f64; 2]>) -> bool {
    *center == default_gradient_center()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GradientKind {
    /// Along a straight line, in the direction of `angle`.
    #[default]
    Linear,
    /// Outwards from `center`.
    Radial,
}

/// One color of a gradient: `"#rrggbb"`, or an object with its place and
/// opacity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GradientStop {
    /// Opaque, spread evenly with the other stops that have no `at`.
    Color(Color),
    At(ColorStop),
}

impl GradientStop {
    /// Where it lies `seconds` into the clip, if it says.
    pub fn at(&self, seconds: f64) -> Option<f64> {
        match self {
            GradientStop::Color(_) => None,
            GradientStop::At(stop) => stop.at.as_ref().and_then(|at| at.at(seconds)),
        }
    }

    /// Its color `seconds` into the clip.
    pub fn color_at(&self, seconds: f64) -> Color {
        match self {
            GradientStop::Color(color) => *color,
            GradientStop::At(stop) => stop.color.at(seconds).unwrap_or_default(),
        }
    }

    /// Its opacity `seconds` into the clip.
    pub fn opacity_at(&self, seconds: f64) -> f64 {
        match self {
            GradientStop::Color(_) => 1.0,
            GradientStop::At(stop) => stop.opacity.at(seconds).unwrap_or(1.0).clamp(0.0, 1.0),
        }
    }

    pub fn is_fixed(&self) -> bool {
        match self {
            GradientStop::Color(_) => true,
            GradientStop::At(stop) => {
                stop.at.as_ref().is_none_or(|at| at.fixed().is_some())
                    && stop.color.fixed().is_some()
                    && stop.opacity.fixed().is_some()
            }
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColorStop {
    /// Where the stop lies along the gradient, from 0 to 1. Spread evenly
    /// between its neighbours when omitted. Can be animated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Animated<f64>>,
    /// `"#rrggbb"`. Can be animated.
    pub color: Animated<Color>,
    /// From 0 (clear) to 1 (opaque, the default). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub opacity: Animated<f64>,
}

// By hand, as [`Gradient`]'s: a fixed `at` writes the number alone.
impl std::fmt::Debug for ColorStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColorStop")
            .field("at", &self.at.as_ref().map(Plain))
            .field("color", &self.color)
            .field("opacity", &self.opacity)
            .finish()
    }
}
