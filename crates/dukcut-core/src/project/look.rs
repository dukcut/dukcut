//! A clip's look: blend modes, chroma key, color grading and effects.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, Color, fixed_one, fixed_zero, is_fixed_one, is_fixed_zero};

/// How a picture combines with what is beneath it. Every mode works on
/// R'G'B' from 0 to 1, each component on its own, with the picture as
/// the source and what is beneath as the backdrop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// The picture covers what is beneath it.
    #[default]
    Normal,
    /// Source × backdrop: darkens; white changes nothing, black gives black.
    Multiply,
    /// 1 − (1 − source) × (1 − backdrop): lightens; black changes nothing.
    Screen,
    /// Multiply where the backdrop is dark, screen where it is light:
    /// more contrast, the backdrop's lights and darks kept.
    Overlay,
    /// A gentler overlay led by the source, as in the W3C compositing spec.
    SoftLight,
    /// The darker of the two, component by component.
    Darken,
    /// The lighter of the two, component by component.
    Lighten,
    /// Source + backdrop, at most 1 (linear dodge).
    Add,
    /// |source − backdrop|.
    Difference,
}

impl BlendMode {
    /// `multiply`, `soft_light`, ….
    pub fn name(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::SoftLight => "soft_light",
            BlendMode::Darken => "darken",
            BlendMode::Lighten => "lighten",
            BlendMode::Add => "add",
            BlendMode::Difference => "difference",
        }
    }
}

/// Makes the parts of a picture whose color is close to `color`
/// transparent. Closeness is the distance between their chroma (Cb and
/// Cr, as fractions of their range), so a screen's shadows and highlights
/// go with it. Every number can be animated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChromaKey {
    /// The color of the screen, `"#rrggbb"`. Default `#00b140`, chroma key
    /// green; `#0047bb` is a usual blue.
    #[serde(default = "screen_green", skip_serializing_if = "is_screen_green")]
    pub color: Color,
    /// How far a color's chroma may be from the key's and still be
    /// removed entirely, from 0 to 1. Default 0.15.
    #[serde(
        default = "default_key_tolerance",
        skip_serializing_if = "is_default_key_tolerance"
    )]
    pub tolerance: Animated<f64>,
    /// How much farther than `tolerance` colors fade from transparent to
    /// opaque: the soft edge of the matte, from 0 (a hard edge) to 1.
    /// Default 0.1.
    #[serde(
        default = "default_key_softness",
        skip_serializing_if = "is_default_key_softness"
    )]
    pub softness: Animated<f64>,
    /// How much of the screen's color cast to take out of what is kept,
    /// from 0 (none) to 1 (all the chroma that leans toward the key).
    /// Default 0.5.
    #[serde(
        default = "default_key_spill",
        skip_serializing_if = "is_default_key_spill"
    )]
    pub spill: Animated<f64>,
}

impl ChromaKey {
    /// Each number by name.
    pub fn values(&self) -> [(&'static str, &Animated<f64>); 3] {
        [
            ("tolerance", &self.tolerance),
            ("softness", &self.softness),
            ("spill", &self.spill),
        ]
    }

    /// Whether no number is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value)| value.fixed().is_some())
    }
}

fn screen_green() -> Color {
    Color([0x00, 0xb1, 0x40])
}

fn is_screen_green(color: &Color) -> bool {
    *color == screen_green()
}

fn default_key_tolerance() -> Animated<f64> {
    Animated::Fixed(0.15)
}

fn is_default_key_tolerance(value: &Animated<f64>) -> bool {
    *value == default_key_tolerance()
}

fn default_key_softness() -> Animated<f64> {
    Animated::Fixed(0.1)
}

fn is_default_key_softness(value: &Animated<f64>) -> bool {
    *value == default_key_softness()
}

fn default_key_spill() -> Animated<f64> {
    Animated::Fixed(0.5)
}

fn is_default_key_spill(value: &Animated<f64>) -> bool {
    *value == default_key_spill()
}

/// Color correction, in the order it applies: the basic corrections, then
/// `curves`, then `lut`. Every number can be animated, apart from the
/// points of the curves, and the defaults leave the picture as it is.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Grade {
    /// Added to every R'G'B' component, from -1 to 1: `0.1` lightens the
    /// whole picture by a tenth of the range from black to white.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub brightness: Animated<f64>,
    /// Spreads every R'G'B' component away from mid gray (above 1) or
    /// draws it in (below 1), from 0 to 4. `0` is flat gray.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub contrast: Animated<f64>,
    /// Lightens (above 1) or darkens (below 1) the mid tones and keeps black
    /// and white, from 0.1 to 10. Applies to brightness only.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub gamma: Animated<f64>,
    /// How colorful the picture is, from 0 to 4: `0` is black and white,
    /// `2` twice as vivid. Brightness stays.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub saturation: Animated<f64>,
    /// Turns every color around the color wheel, in degrees: `120` takes
    /// red toward green, green toward blue and blue toward red.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub hue: Animated<f64>,
    /// White balance from -1 (cooler, toward blue) to 1 (warmer, toward
    /// orange). Black stays black and the shift grows toward white.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub temperature: Animated<f64>,
    /// White balance from -1 (toward green) to 1 (toward magenta), the
    /// other axis to `temperature`.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub tint: Animated<f64>,
    /// Tone curves on R'G'B', after the settings above: a master curve on
    /// all three components, then one per component. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "Curves::is_empty")]
    pub curves: Curves,
    /// A 3D (or 1D) LUT from a `.cube` file, applied last, to full-range
    /// R'G'B' in BT.709.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut: Option<Lut>,
}

impl Default for Grade {
    fn default() -> Self {
        Grade {
            brightness: fixed_zero(),
            contrast: fixed_one(),
            gamma: fixed_one(),
            saturation: fixed_one(),
            hue: fixed_zero(),
            temperature: fixed_zero(),
            tint: fixed_zero(),
            curves: Curves::default(),
            lut: None,
        }
    }
}

// Written by hand so that `curves` and `lut` show only when set: piece
// keys made before they existed stay valid.
impl std::fmt::Debug for Grade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Grade");
        for (name, value, _) in self.values() {
            out.field(name, value);
        }
        if !self.curves.is_empty() {
            out.field("curves", &self.curves);
        }
        if let Some(lut) = &self.lut {
            out.field("lut", lut);
        }
        out.finish()
    }
}

/// Tone curves, each a list of `[input, output]` points from 0 to 1 with
/// inputs rising. Between points the curve is a smooth monotone cubic that
/// never overshoots them; before the first point and after the last it
/// stays level. An omitted or empty curve leaves its components alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Curves {
    /// Applies to R', G' and B' alike, before the curve of each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub master: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub r: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub g: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub b: Vec<[f64; 2]>,
}

impl Curves {
    /// Each curve by name.
    pub fn all(&self) -> [(&'static str, &Vec<[f64; 2]>); 4] {
        [
            ("master", &self.master),
            ("r", &self.r),
            ("g", &self.g),
            ("b", &self.b),
        ]
    }

    /// Whether no curve has any points.
    pub fn is_empty(&self) -> bool {
        self.all().iter().all(|(_, points)| points.is_empty())
    }

    /// Whether every curve maps each value to itself.
    pub fn is_identity(&self) -> bool {
        self.all()
            .iter()
            .all(|(_, points)| is_identity_curve(points))
    }
}

/// Whether a curve through `points` maps every value from 0 to 1 to itself.
pub fn is_identity_curve(points: &[[f64; 2]]) -> bool {
    points.is_empty()
        || (points.iter().all(|[x, y]| x == y)
            && points.first().is_some_and(|p| p[0] == 0.0)
            && points.last().is_some_and(|p| p[0] == 1.0))
}

/// A LUT read from a `.cube` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lut {
    /// The `.cube` file, relative to the project file.
    pub path: String,
    /// How much of the LUT's change to apply, from 0 (none) to 1 (all of
    /// it, the default). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub intensity: Animated<f64>,
}

impl Grade {
    /// Each setting by name, with the value that leaves the picture as it is.
    pub fn values(&self) -> [(&'static str, &Animated<f64>, f64); 7] {
        [
            ("brightness", &self.brightness, 0.0),
            ("contrast", &self.contrast, 1.0),
            ("gamma", &self.gamma, 1.0),
            ("saturation", &self.saturation, 1.0),
            ("hue", &self.hue, 0.0),
            ("temperature", &self.temperature, 0.0),
            ("tint", &self.tint, 0.0),
        ]
    }

    pub(super) fn values_mut(&mut self) -> [(&'static str, &mut Animated<f64>); 7] {
        [
            ("brightness", &mut self.brightness),
            ("contrast", &mut self.contrast),
            ("gamma", &mut self.gamma),
            ("saturation", &mut self.saturation),
            ("hue", &mut self.hue),
            ("temperature", &mut self.temperature),
            ("tint", &mut self.tint),
        ]
    }

    /// Whether it never changes the picture.
    pub fn is_neutral(&self) -> bool {
        all_neutral(&self.values())
            && self.curves.is_identity()
            && self
                .lut
                .as_ref()
                .is_none_or(|lut| lut.intensity.values().iter().all(|v| *v == 0.0))
    }

    /// Whether no setting is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value, _)| value.fixed().is_some())
            && self
                .lut
                .as_ref()
                .is_none_or(|lut| lut.intensity.fixed().is_some())
    }
}

/// Filters over a clip's picture, applied after its color correction in
/// the order they are listed. Every value can be animated, and the defaults
/// leave the picture as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// Makes fine detail crisper, from 0 to 4: `0.5` is gentle, `1` strong.
    /// Works on the picture's own pixels, before it is scaled.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub sharpen: Animated<f64>,
    /// Darkens the picture toward its corners, from 0 to 1: `1` turns them
    /// black.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub vignette: Animated<f64>,
    /// Softens the picture like a lens out of focus, from 0 to 0.5: a
    /// fraction of the canvas height at scale 1, in the same units as
    /// `shadow.blur`. A picture without transparency keeps its edges;
    /// text, shapes and pictures with transparency or rounded corners
    /// soften their outline too.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub blur: Animated<f64>,
}

impl Default for Effects {
    fn default() -> Self {
        Effects {
            sharpen: fixed_zero(),
            vignette: fixed_zero(),
            blur: fixed_zero(),
        }
    }
}

impl Effects {
    /// Each effect by name, with the value that leaves the picture as it is.
    pub fn values(&self) -> [(&'static str, &Animated<f64>, f64); 3] {
        [
            ("sharpen", &self.sharpen, 0.0),
            ("vignette", &self.vignette, 0.0),
            ("blur", &self.blur, 0.0),
        ]
    }

    pub(super) fn values_mut(&mut self) -> [(&'static str, &mut Animated<f64>); 3] {
        [
            ("sharpen", &mut self.sharpen),
            ("vignette", &mut self.vignette),
            ("blur", &mut self.blur),
        ]
    }

    /// Whether it never changes the picture.
    pub fn is_neutral(&self) -> bool {
        all_neutral(&self.values())
    }

    /// Whether no effect is animated.
    pub fn is_fixed(&self) -> bool {
        self.values()
            .iter()
            .all(|(_, value, _)| value.fixed().is_some())
    }
}

/// Whether every value, keyframes included, is the neutral one: then the
/// value is neutral at every moment.
fn all_neutral(values: &[(&'static str, &Animated<f64>, f64)]) -> bool {
    values
        .iter()
        .all(|(_, value, neutral)| value.values().iter().all(|v| v == neutral))
}
