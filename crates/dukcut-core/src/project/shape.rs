//! Shapes and masks.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Animated, Color, Gradient, black, fixed_one, fixed_origin, fixed_zero, is_black, is_default,
    is_fixed_one, is_fixed_origin, is_fixed_zero, is_white, white,
};

/// A filled shape: a rectangle, an ellipse, a regular polygon, a star, a
/// line, an arrow or an SVG path, in one color or a gradient.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: ShapeKind,
    /// Width and height as fractions of the canvas width and height:
    /// `[1, 0.2]` is a band across the whole picture. Required for `rect`,
    /// `ellipse`, `polygon`, `star` and `path`, which are centered on the
    /// clip's `position`; a `polygon`, a `star` and a `path` keep their
    /// proportions and are as large as fits. Can be animated.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub size: Animated<[f64; 2]>,
    /// Can be animated.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: Animated<Color>,
    /// Opacity of the shape's interior fill, `0` (clear, outline only) to
    /// `1` (opaque, default). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub fill_opacity: Animated<f64>,
    /// Fills the shape with a gradient instead of `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    /// Corner rounding of a rectangle, a polygon or a star, as a fraction
    /// of the canvas height. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub radius: Animated<f64>,
    /// Width of a border drawn inside the shape's edge, as a fraction of
    /// the canvas height. None when 0. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub outline: Animated<f64>,
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub outline_color: Color,
    /// The points a `line` or an `arrow` goes through, two or more, in the
    /// coordinates of `position`: `[-1, -1]` is the top-left corner of the
    /// canvas and `[1, 1]` the bottom-right one. The clip's `position`
    /// moves them all. An arrow points at the last one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    /// Thickness of a `line` or an `arrow`, as a fraction of the canvas
    /// height. Can be animated.
    #[serde(
        default = "default_line_width",
        skip_serializing_if = "is_default_line_width"
    )]
    pub width: Animated<f64>,
    /// Where along a `line`, `arrow`, or closed shape's `outline` the stroke
    /// starts, `0` (beginning, default) to `1` (end). Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub trim_start: Animated<f64>,
    /// Where along a `line`, `arrow`, or closed shape's `outline` the stroke
    /// ends, `0` (beginning) to `1` (end, default). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub trim_end: Animated<f64>,
    /// Shifts the trimmed stroke window along the path (wraps around closed
    /// outlines). Default `0`. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub trim_offset: Animated<f64>,
    /// What a `path` draws: SVG path data, the `d` of a `<path>`, filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Target SVG path and interpolation fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub morph_to: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub morph_auto: bool,
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub morph: Animated<f64>,
    /// Radius of a dot at the end of a line, in canvas heights.
    #[serde(default, skip_serializing_if = "is_default")]
    pub marker_radius: f64,
    /// The part of the path's own coordinates that `size` holds, as
    /// `[x, y, width, height]`, like the `viewBox` of an SVG. The box
    /// around the path when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<[f64; 4]>,
    /// Which parts of a `path` that overlaps itself are filled.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fill_rule: FillRule,
    /// How many sides a `polygon` has (default 6), or how many points a
    /// `star` has (default 5). 3 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<u32>,
    /// How far a `star`'s inner corners are from its middle, as a fraction
    /// of its points' distance: small is spiky. Default 0.4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<f64>,
}

/// Formats a fixed animated value as the value itself (matching the layout
/// before that field became animatable) so existing render cache keys stay
/// valid, and formats keyframes normally.
struct PlainOrKeys<'a, T>(&'a Animated<T>);

impl<T: std::fmt::Debug> std::fmt::Debug for PlainOrKeys<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Animated::Fixed(v) => v.fmt(f),
            keys @ Animated::Keys(_) => keys.fmt(f),
        }
    }
}

/// Written like the derived one, with newer fields only when set, and fixed
/// geometry written plainly, so shapes without them describe themselves as
/// they always have (render cache keys are made of it).
impl std::fmt::Debug for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Shape");
        out.field("kind", &self.kind)
            .field("size", &PlainOrKeys(&self.size))
            .field("color", &self.color)
            .field("radius", &PlainOrKeys(&self.radius))
            .field("outline", &PlainOrKeys(&self.outline))
            .field("outline_color", &self.outline_color)
            .field("points", &self.points)
            .field("width", &PlainOrKeys(&self.width))
            .field("path", &self.path)
            .field("view", &self.view)
            .field("fill_rule", &self.fill_rule);
        if let Some(target) = &self.morph_to {
            if self.morph_auto {
                out.field("morph_auto", &true);
            }
            out.field("morph_to", target).field("morph", &self.morph);
        }
        if self.marker_radius != 0.0 {
            out.field("marker_radius", &self.marker_radius);
        }
        if let Some(gradient) = &self.gradient {
            out.field("gradient", gradient);
        }
        if let Some(sides) = &self.sides {
            out.field("sides", sides);
        }
        if let Some(inner) = &self.inner {
            out.field("inner", inner);
        }
        if !is_fixed_one(&self.fill_opacity) {
            out.field("fill_opacity", &self.fill_opacity);
        }
        if !is_fixed_zero(&self.trim_start) {
            out.field("trim_start", &self.trim_start);
        }
        if !is_fixed_one(&self.trim_end) {
            out.field("trim_end", &self.trim_end);
        }
        if !is_fixed_zero(&self.trim_offset) {
            out.field("trim_offset", &self.trim_offset);
        }
        out.finish()
    }
}

impl Shape {
    /// Whether its color, gradient, geometry and trim stay fixed for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.color.fixed().is_some()
            && self.gradient.as_ref().is_none_or(Gradient::is_fixed)
            && self.size.fixed().is_some()
            && self.fill_opacity.fixed().is_some()
            && self.radius.fixed().is_some()
            && self.outline.fixed().is_some()
            && self.width.fixed().is_some()
            && self.trim_start.fixed().is_some()
            && self.trim_end.fixed().is_some()
            && self.morph.fixed().is_some()
            && self.trim_offset.fixed().is_some()
    }

    /// Whether any trim field differs from its untrimmed default (`0..1`, offset `0`).
    pub fn has_trim(&self) -> bool {
        !is_fixed_zero(&self.trim_start)
            || !is_fixed_one(&self.trim_end)
            || !is_fixed_zero(&self.trim_offset)
    }

    /// Shifts every keyframe of this shape by `seconds`.
    pub fn shift_keys(&mut self, seconds: f64) {
        self.size.shift(seconds);
        self.color.shift(seconds);
        self.fill_opacity.shift(seconds);
        if let Some(gradient) = &mut self.gradient {
            gradient.shift(seconds);
        }
        self.radius.shift(seconds);
        self.outline.shift(seconds);
        self.width.shift(seconds);
        self.trim_start.shift(seconds);
        self.trim_end.shift(seconds);
        self.trim_offset.shift(seconds);
        self.morph.shift(seconds);
    }

    /// Whether `color` was set to something other than its default.
    pub fn has_color(&self) -> bool {
        !is_white(&self.color)
    }

    /// The sides of a polygon or the points of a star.
    pub fn corners(&self) -> u32 {
        self.sides.unwrap_or(match self.kind {
            ShapeKind::Star => 5,
            _ => 6,
        })
    }

    /// A star's inner corners' distance from its middle, relative to its points'.
    pub fn inner_ratio(&self) -> f64 {
        self.inner.unwrap_or(0.4)
    }
}

fn default_line_width() -> Animated<f64> {
    Animated::Fixed(0.01)
}

fn is_default_line_width(width: &Animated<f64>) -> bool {
    *width == default_line_width()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    /// A stroke through `points`, with round ends and corners.
    Line,
    /// A line with a head at its last point.
    Arrow,
    /// The filled outline of `path`.
    Path,
    /// A regular polygon with `sides` sides, a corner at the top.
    Polygon,
    /// A star with `sides` points, one at the top.
    Star,
}

/// Which parts of a path that overlaps itself are inside it, as in SVG.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FillRule {
    /// An outline drawn the other way round inside another cuts a hole.
    #[default]
    Nonzero,
    /// Every outline inside another cuts a hole.
    Evenodd,
}

/// Shows only the part of a clip's picture that lies inside a shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: MaskKind,
    /// Width and height as fractions of the picture's: `[1, 1]`, the
    /// default, reaches its four sides. A `path` keeps its proportions and
    /// is as large as fits. Can be animated.
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub size: Animated<[f64; 2]>,
    /// Center offset from the picture's center: `[1, 1]` is its
    /// bottom-right corner. Can be animated.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub position: Animated<[f64; 2]>,
    /// Corner rounding of a `rect`, as a fraction of the picture's height.
    /// Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub radius: Animated<f64>,
    /// Width of a soft edge, as a fraction of the picture's height. The
    /// edge is sharp when 0. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub feather: Animated<f64>,
    /// The outline of a `path`: SVG path data, the `d` of a `<path>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The part of the path's own coordinates that `size` holds, as
    /// `[x, y, width, height]`. The box around the path when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fill_rule: FillRule,
    /// Shows what lies outside the shape instead: the shape cuts a hole.
    #[serde(default, skip_serializing_if = "is_default")]
    pub invert: bool,
}

impl Mask {
    /// Whether it stays as it is for the whole clip.
    pub fn is_fixed(&self) -> bool {
        self.size.fixed().is_some()
            && self.position.fixed().is_some()
            && self.radius.fixed().is_some()
            && self.feather.fixed().is_some()
    }
}

fn whole() -> Animated<[f64; 2]> {
    Animated::Fixed([1.0, 1.0])
}

fn is_whole(size: &Animated<[f64; 2]>) -> bool {
    *size == whole()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MaskKind {
    #[default]
    Rect,
    Ellipse,
    Path,
}
