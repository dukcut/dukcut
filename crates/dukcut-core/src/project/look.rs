//! A clip's look: blend modes, chroma key, color grading and effects.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::texture::{Displace, Glitch, Grain};
use super::{
    Animated, Color, fixed_one, fixed_origin, fixed_zero, is_fixed_one, is_fixed_origin,
    is_fixed_zero,
};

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
/// `curves`, then `lut`. Every number can be animated, the curves too, and
/// the defaults leave the picture as it is.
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
/// Each curve can be animated with keyframes whose values are whole
/// curves with the same number of points, mixed point by point.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Curves {
    /// Applies to R', G' and B' alike, before the curve of each.
    #[serde(default = "no_curve", skip_serializing_if = "is_no_curve")]
    pub master: Animated<Vec<[f64; 2]>>,
    #[serde(default = "no_curve", skip_serializing_if = "is_no_curve")]
    pub r: Animated<Vec<[f64; 2]>>,
    #[serde(default = "no_curve", skip_serializing_if = "is_no_curve")]
    pub g: Animated<Vec<[f64; 2]>>,
    #[serde(default = "no_curve", skip_serializing_if = "is_no_curve")]
    pub b: Animated<Vec<[f64; 2]>>,
}

impl Default for Animated<Vec<[f64; 2]>> {
    fn default() -> Self {
        no_curve()
    }
}

fn no_curve() -> Animated<Vec<[f64; 2]>> {
    Animated::Fixed(Vec::new())
}

fn is_no_curve(curve: &Animated<Vec<[f64; 2]>>) -> bool {
    matches!(curve, Animated::Fixed(points) if points.is_empty())
}

// Written by hand so that curves that do not move write their points as
// they did before they could be animated: piece keys stay valid.
impl std::fmt::Debug for Curves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Curves");
        for (name, curve) in self.all() {
            match curve {
                Animated::Fixed(points) => out.field(name, points),
                keys => out.field(name, keys),
            };
        }
        out.finish()
    }
}

impl Curves {
    /// Each curve by name.
    pub fn all(&self) -> [(&'static str, &Animated<Vec<[f64; 2]>>); 4] {
        [
            ("master", &self.master),
            ("r", &self.r),
            ("g", &self.g),
            ("b", &self.b),
        ]
    }

    pub(super) fn all_mut(&mut self) -> [&mut Animated<Vec<[f64; 2]>>; 4] {
        [&mut self.master, &mut self.r, &mut self.g, &mut self.b]
    }

    /// Whether no curve has any points.
    pub fn is_empty(&self) -> bool {
        self.all().iter().all(|(_, curve)| is_no_curve(curve))
    }

    /// Whether every curve maps each value to itself all along.
    pub fn is_identity(&self) -> bool {
        self.all().iter().all(|(_, curve)| {
            curve
                .values()
                .iter()
                .all(|points| is_identity_curve(points))
        })
    }

    /// Whether no curve is animated.
    pub fn is_fixed(&self) -> bool {
        self.all().iter().all(|(_, curve)| curve.fixed().is_some())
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
            && self.curves.is_fixed()
            && self
                .lut
                .as_ref()
                .is_none_or(|lut| lut.intensity.fixed().is_some())
    }
}

/// Filters over a clip's picture, applied after its color correction in
/// the order they are listed: `lens`, `displace`, `rgb_split`, `sharpen`, `glow`,
/// `vignette`, `blur`, `directional_blur`, `zoom_blur`, `spin_blur`,
/// `pixelate`, `posterize`, `glitch`, `scan_lines`, `grain`. Every
/// number can be animated, and the defaults leave the picture as it is:
/// an effect written as an object is off until it is given, and its own
/// defaults make a typical one.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// Bends the picture like a lens, from -1 to 1: positive bulges the
    /// middle out (barrel, a fisheye), negative pinches it in
    /// (pincushion). Footage keeps the frame covered: a bulge keeps the
    /// corners where they are, a pinch enlarges the picture until the
    /// middles of its shorter sides stay where they are. Text, shapes and
    /// other pictures with transparency are never cut: a bulge grows past
    /// their box, a pinch keeps its corners and draws the rest in.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub lens: Animated<f64>,
    /// Smooth 2D turbulent displacement: hand-drawn animation line boil,
    /// heat shimmer, or organic edge wobble.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub displace: Option<Displace>,
    /// Pulls red and blue apart, as a cheap lens does at its edges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgb_split: Option<RgbSplit>,
    /// Makes fine detail crisper, from 0 to 4: `0.5` is gentle, `1` strong.
    /// Works on the picture's own pixels, before it is scaled.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub sharpen: Animated<f64>,
    /// Makes the bright parts give off a soft light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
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
    /// Streaks the picture along one direction, like fast motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directional_blur: Option<DirectionalBlur>,
    /// Streaks the picture outward from a point, like a fast zoom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom_blur: Option<ZoomBlur>,
    /// Whirls the picture about a point, like a fast turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spin_blur: Option<SpinBlur>,
    /// Turns the picture into a mosaic of flat blocks, each the mean of
    /// what it covers: the side of a block, from 0 to 0.5, as a fraction
    /// of the canvas height at scale 1, like `blur`. The blocks are laid
    /// out from the middle of the clip's mask, or of its picture without
    /// one, so they move with it.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub pixelate: Animated<f64>,
    /// Reduces tonal gradation into discrete bands for a graphic, cel-shaded,
    /// or painterly illustration look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posterize: Option<Posterize>,
    /// Tears bands of the picture sideways and damages blocks of it, in a
    /// pattern that jumps every few frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glitch: Option<Glitch>,
    /// Darkens every other band of lines, as a CRT or a VHS tape shows
    /// them, from 0 to 1: 1 takes half the light out of the dark ones.
    /// The bands are as tall as 1/540 of the canvas height at scale 1,
    /// two pixels at 1080p, and never under one pixel.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub scan_lines: Animated<f64>,
    /// Film grain over the picture, different on every frame. Applies
    /// last, so nothing blurs or grades it away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<Grain>,
}

impl Default for Effects {
    fn default() -> Self {
        Effects {
            lens: fixed_zero(),
            displace: None,
            rgb_split: None,
            sharpen: fixed_zero(),
            glow: None,
            vignette: fixed_zero(),
            blur: fixed_zero(),
            directional_blur: None,
            zoom_blur: None,
            spin_blur: None,
            pixelate: fixed_zero(),
            posterize: None,
            glitch: None,
            scan_lines: fixed_zero(),
            grain: None,
        }
    }
}

// Written by hand so that the effects added after the first three show
// only when set: piece keys made before they existed stay valid.
impl std::fmt::Debug for Effects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Effects");
        out.field("sharpen", &self.sharpen)
            .field("vignette", &self.vignette)
            .field("blur", &self.blur);
        if !is_fixed_zero(&self.lens) {
            out.field("lens", &self.lens);
        }
        let on = |amount: &Animated<f64>| amount.values().iter().any(|v| *v != 0.0);
        if let Some(displace) = self.displace.as_ref().filter(|d| on(&d.amount)) {
            out.field("displace", displace);
        }
        if let Some(split) = &self.rgb_split {
            out.field("rgb_split", split);
        }
        if let Some(glow) = &self.glow {
            out.field("glow", glow);
        }
        if let Some(blur) = &self.directional_blur {
            out.field("directional_blur", blur);
        }
        if let Some(blur) = &self.zoom_blur {
            out.field("zoom_blur", blur);
        }
        if let Some(blur) = &self.spin_blur {
            out.field("spin_blur", blur);
        }
        if !is_fixed_zero(&self.pixelate) {
            out.field("pixelate", &self.pixelate);
        }
        if let Some(posterize) = self.posterize.as_ref().filter(|p| on(&p.amount)) {
            out.field("posterize", posterize);
        }
        // Grain and a glitch that are off draw nothing, so they do not
        // change keys either.
        if let Some(glitch) = self.glitch.as_ref().filter(|g| on(&g.amount)) {
            out.field("glitch", glitch);
        }
        if !is_fixed_zero(&self.scan_lines) {
            out.field("scan_lines", &self.scan_lines);
        }
        if let Some(grain) = self.grain.as_ref().filter(|g| on(&g.amount)) {
            out.field("grain", grain);
        }
        out.finish()
    }
}

/// Red and blue moved apart: red along `angle`, blue the opposite way,
/// green where it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RgbSplit {
    /// How far each moves, from 0 to 0.1, as a fraction of the canvas
    /// height at scale 1. Default 0.005.
    #[serde(default = "default_split", skip_serializing_if = "is_default_split")]
    pub amount: Animated<f64>,
    /// The direction red moves, in degrees clockwise from pointing right.
    /// Default 0.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub angle: Animated<f64>,
}

/// Light bleeding from the bright parts of the picture: what is brighter
/// than `threshold`, blurred by `radius` and screened back on by `amount`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Glow {
    /// How strong the light is, from 0 to 4. Default 0.6.
    #[serde(
        default = "default_glow_amount",
        skip_serializing_if = "is_default_glow_amount"
    )]
    pub amount: Animated<f64>,
    /// How far it spreads, from 0 to 0.5, as a fraction of the canvas
    /// height at scale 1, like `blur`. Default 0.03.
    #[serde(
        default = "default_glow_radius",
        skip_serializing_if = "is_default_glow_radius"
    )]
    pub radius: Animated<f64>,
    /// How bright a pixel's brightest R'G'B' component must be to give off
    /// light, from 0 to 1. Default 0.6.
    #[serde(
        default = "default_glow_threshold",
        skip_serializing_if = "is_default_glow_threshold"
    )]
    pub threshold: Animated<f64>,
}

/// A blur along one direction: each point streaks over `amount`, half
/// each way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectionalBlur {
    /// The length of the streak, from 0 to 0.5, as a fraction of the
    /// canvas height at scale 1. Default 0.05.
    #[serde(default = "default_streak", skip_serializing_if = "is_default_streak")]
    pub amount: Animated<f64>,
    /// Its direction, in degrees clockwise from pointing right: `0` and
    /// `180` streak across, `90` up and down. Default 0.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub angle: Animated<f64>,
}

/// A blur along lines through `center`: each point streaks toward it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoomBlur {
    /// How far toward the center each point streaks, as a fraction of its
    /// distance from it, from 0 to 1. Default 0.2.
    #[serde(default = "default_zoom", skip_serializing_if = "is_default_zoom")]
    pub amount: Animated<f64>,
    /// Offset from the picture's center, from -1 to 1 each way, as
    /// `mask.position`: `[1, 1]` is its bottom-right corner. Default
    /// `[0, 0]`.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub center: Animated<[f64; 2]>,
}

/// Reduces each R'G'B' channel to `levels` tonal steps, optionally softened
/// across band boundaries for a painterly gouache/illustration look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Posterize {
    /// Number of tonal steps per channel, from 2 to 64. Default 6.
    #[serde(
        default = "default_posterize_levels",
        skip_serializing_if = "is_default_posterize_levels"
    )]
    pub levels: Animated<f64>,
    /// Smoothness of transitions between adjacent bands, from 0 (crisp graphic
    /// cel steps, default) to 1 (soft painterly gouache transitions).
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub softness: Animated<f64>,
    /// Mix with the original picture, from 0 (off) to 1 (full effect, default).
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub amount: Animated<f64>,
}

/// A blur along circles about `center`: each point sweeps an arc.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpinBlur {
    /// Degrees of arc each point sweeps, half each way, from 0 to 90.
    /// Default 8.
    #[serde(default = "default_spin", skip_serializing_if = "is_default_spin")]
    pub angle: Animated<f64>,
    /// Offset from the picture's center, from -1 to 1 each way, as
    /// `mask.position`: `[1, 1]` is its bottom-right corner. Default
    /// `[0, 0]`.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub center: Animated<[f64; 2]>,
}

macro_rules! default_value {
    ($default:ident, $is_default:ident, $value:expr) => {
        fn $default() -> Animated<f64> {
            Animated::Fixed($value)
        }

        fn $is_default(value: &Animated<f64>) -> bool {
            *value == $default()
        }
    };
}

default_value!(default_split, is_default_split, 0.005);
default_value!(default_glow_amount, is_default_glow_amount, 0.6);
default_value!(default_glow_radius, is_default_glow_radius, 0.03);
default_value!(default_glow_threshold, is_default_glow_threshold, 0.6);
default_value!(default_streak, is_default_streak, 0.05);
default_value!(default_zoom, is_default_zoom, 0.2);
default_value!(default_spin, is_default_spin, 8.0);
default_value!(default_posterize_levels, is_default_posterize_levels, 6.0);

impl Effects {
    /// Each number by name (`glow/radius` for one inside an effect that is
    /// set), with its default: for the effects that are numbers, the value
    /// that leaves the picture as it is.
    pub fn values(&self) -> Vec<(&'static str, &Animated<f64>, f64)> {
        let mut values = vec![("lens", &self.lens, 0.0)];
        if let Some(displace) = &self.displace {
            values.push(("displace/amount", &displace.amount, 0.008));
            values.push(("displace/size", &displace.size, 0.06));
        }
        if let Some(split) = &self.rgb_split {
            values.push(("rgb_split/amount", &split.amount, 0.005));
            values.push(("rgb_split/angle", &split.angle, 0.0));
        }
        values.push(("sharpen", &self.sharpen, 0.0));
        if let Some(glow) = &self.glow {
            values.push(("glow/amount", &glow.amount, 0.6));
            values.push(("glow/radius", &glow.radius, 0.03));
            values.push(("glow/threshold", &glow.threshold, 0.6));
        }
        values.push(("vignette", &self.vignette, 0.0));
        values.push(("blur", &self.blur, 0.0));
        if let Some(blur) = &self.directional_blur {
            values.push(("directional_blur/amount", &blur.amount, 0.05));
            values.push(("directional_blur/angle", &blur.angle, 0.0));
        }
        if let Some(blur) = &self.zoom_blur {
            values.push(("zoom_blur/amount", &blur.amount, 0.2));
        }
        if let Some(blur) = &self.spin_blur {
            values.push(("spin_blur/angle", &blur.angle, 8.0));
        }
        values.push(("pixelate", &self.pixelate, 0.0));
        if let Some(posterize) = &self.posterize {
            values.push(("posterize/levels", &posterize.levels, 6.0));
            values.push(("posterize/softness", &posterize.softness, 0.0));
            values.push(("posterize/amount", &posterize.amount, 1.0));
        }
        if let Some(glitch) = &self.glitch {
            values.push(("glitch/amount", &glitch.amount, 0.5));
            values.push(("glitch/split", &glitch.split, 0.5));
            values.push(("glitch/blocks", &glitch.blocks, 0.5));
        }
        values.push(("scan_lines", &self.scan_lines, 0.0));
        if let Some(grain) = &self.grain {
            values.push(("grain/amount", &grain.amount, 0.3));
            values.push(("grain/size", &grain.size, 0.002));
            values.push(("grain/chroma", &grain.chroma, 0.0));
            values.push(("grain/response", &grain.response, 0.8));
        }
        values
    }

    pub(super) fn values_mut(&mut self) -> Vec<(&'static str, &mut Animated<f64>)> {
        let mut values = vec![("lens", &mut self.lens)];
        if let Some(displace) = &mut self.displace {
            values.push(("displace/amount", &mut displace.amount));
            values.push(("displace/size", &mut displace.size));
        }
        if let Some(split) = &mut self.rgb_split {
            values.push(("rgb_split/amount", &mut split.amount));
            values.push(("rgb_split/angle", &mut split.angle));
        }
        values.push(("sharpen", &mut self.sharpen));
        if let Some(glow) = &mut self.glow {
            values.push(("glow/amount", &mut glow.amount));
            values.push(("glow/radius", &mut glow.radius));
            values.push(("glow/threshold", &mut glow.threshold));
        }
        values.push(("vignette", &mut self.vignette));
        values.push(("blur", &mut self.blur));
        if let Some(blur) = &mut self.directional_blur {
            values.push(("directional_blur/amount", &mut blur.amount));
            values.push(("directional_blur/angle", &mut blur.angle));
        }
        if let Some(blur) = &mut self.zoom_blur {
            values.push(("zoom_blur/amount", &mut blur.amount));
        }
        if let Some(blur) = &mut self.spin_blur {
            values.push(("spin_blur/angle", &mut blur.angle));
        }
        values.push(("pixelate", &mut self.pixelate));
        if let Some(posterize) = &mut self.posterize {
            values.push(("posterize/levels", &mut posterize.levels));
            values.push(("posterize/softness", &mut posterize.softness));
            values.push(("posterize/amount", &mut posterize.amount));
        }
        if let Some(glitch) = &mut self.glitch {
            values.push(("glitch/amount", &mut glitch.amount));
            values.push(("glitch/split", &mut glitch.split));
            values.push(("glitch/blocks", &mut glitch.blocks));
        }
        values.push(("scan_lines", &mut self.scan_lines));
        if let Some(grain) = &mut self.grain {
            values.push(("grain/amount", &mut grain.amount));
            values.push(("grain/size", &mut grain.size));
            values.push(("grain/chroma", &mut grain.chroma));
            values.push(("grain/response", &mut grain.response));
        }
        values
    }

    /// The centers of the zoom and spin blurs that are set, by name.
    pub fn centers(&self) -> Vec<(&'static str, &Animated<[f64; 2]>)> {
        let zoom = self
            .zoom_blur
            .iter()
            .map(|b| ("zoom_blur/center", &b.center));
        let spin = self
            .spin_blur
            .iter()
            .map(|b| ("spin_blur/center", &b.center));
        zoom.chain(spin).collect()
    }

    pub(super) fn centers_mut(&mut self) -> Vec<&mut Animated<[f64; 2]>> {
        let zoom = self.zoom_blur.iter_mut().map(|b| &mut b.center);
        let spin = self.spin_blur.iter_mut().map(|b| &mut b.center);
        zoom.chain(spin).collect()
    }

    /// Each effect that is set and does something at some moment, by
    /// name, with how strong it is: the number that turns it off at 0.
    pub fn active(&self) -> Vec<(&'static str, &Animated<f64>)> {
        let mut found = vec![("lens", &self.lens)];
        found.extend(self.displace.iter().map(|d| ("displace", &d.amount)));
        found.extend(self.rgb_split.iter().map(|s| ("rgb_split", &s.amount)));
        found.push(("sharpen", &self.sharpen));
        found.extend(self.glow.iter().map(|g| ("glow", &g.amount)));
        found.push(("vignette", &self.vignette));
        found.push(("blur", &self.blur));
        found.extend((self.directional_blur.iter()).map(|b| ("directional_blur", &b.amount)));
        found.extend(self.zoom_blur.iter().map(|b| ("zoom_blur", &b.amount)));
        found.extend(self.spin_blur.iter().map(|b| ("spin_blur", &b.angle)));
        found.push(("pixelate", &self.pixelate));
        found.extend(self.posterize.iter().map(|p| ("posterize", &p.amount)));
        found.extend(self.glitch.iter().map(|g| ("glitch", &g.amount)));
        found.push(("scan_lines", &self.scan_lines));
        found.extend(self.grain.iter().map(|g| ("grain", &g.amount)));
        found.retain(|(_, value)| value.values().iter().any(|v| *v != 0.0));
        found
    }

    /// Whether it never changes the picture.
    pub fn is_neutral(&self) -> bool {
        self.active().is_empty()
    }

    /// Whether any blur, or the mosaic, softens the picture at some moment.
    pub fn softens(&self) -> bool {
        (self.active().iter()).any(|(name, _)| name.ends_with("blur") || *name == "pixelate")
    }

    /// Whether an effect that is on shows other noise on every frame (or
    /// every few): animated grain, glitch, or changing displacement.
    pub fn is_noisy(&self) -> bool {
        let on = |amount: &Animated<f64>| amount.values().iter().any(|v| *v != 0.0);
        self.glitch.as_ref().is_some_and(|g| on(&g.amount))
            || self
                .grain
                .as_ref()
                .is_some_and(|g| g.hold != 0 && on(&g.amount))
            || self
                .displace
                .as_ref()
                .is_some_and(|d| d.is_changing() && on(&d.amount))
    }

    /// Whether no effect is animated or noisy (see [`Effects::is_noisy`]).
    pub fn is_fixed(&self) -> bool {
        !self.is_noisy()
            && self
                .values()
                .iter()
                .all(|(_, value, _)| value.fixed().is_some())
            && self
                .centers()
                .iter()
                .all(|(_, value)| value.fixed().is_some())
    }

    /// Moves every keyframe `seconds` later.
    pub(super) fn shift(&mut self, seconds: f64) {
        for (_, value) in self.values_mut() {
            value.shift(seconds);
        }
        for center in self.centers_mut() {
            center.shift(seconds);
        }
        if let Some(displace) = &mut self.displace {
            displace.shift(seconds);
        }
        if let Some(glitch) = &mut self.glitch {
            glitch.shift(seconds);
        }
        if let Some(grain) = &mut self.grain {
            grain.shift(seconds);
        }
    }
}

/// Whether every value, keyframes included, is the neutral one: then the
/// value is neutral at every moment.
fn all_neutral(values: &[(&'static str, &Animated<f64>, f64)]) -> bool {
    values
        .iter()
        .all(|(_, value, neutral)| value.values().iter().all(|v| v == neutral))
}
