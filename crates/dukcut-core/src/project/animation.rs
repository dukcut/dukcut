//! Values that stay fixed or move through keyframes, and the eases between them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Color, is_default};

/// A value that either stays fixed or moves through keyframes:
/// `0.5`, or `[{"t": 0, "v": 0}, {"t": 1, "v": 1, "ease": "out"}]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Animated<T> {
    Fixed(T),
    /// Keyframes in increasing time order.
    Keys(Vec<Key<T>>),
}

/// Uniform (`1.5`) or per-axis (`[1.5, 0.5]`) size multiplier. Negative
/// values flip the picture across that axis (`[-1, 1]` mirrors horizontally,
/// `[1, -1]` flips vertically).
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Scale {
    Uniform(f64),
    Pair([f64; 2]),
}

impl Scale {
    /// Horizontal and vertical multipliers.
    pub fn xy(self) -> [f64; 2] {
        match self {
            Scale::Uniform(v) => [v, v],
            Scale::Pair(xy) => xy,
        }
    }

    /// The larger axis magnitude.
    pub fn max_abs(self) -> f64 {
        let [x, y] = self.xy();
        x.abs().max(y.abs())
    }

    /// Whether this leaves the picture at its unscaled, unflipped size.
    pub fn is_one(self) -> bool {
        self.xy() == [1.0, 1.0]
    }

    /// Multiplies both axes by `factor`, keeping a uniform scale uniform.
    pub fn mul_uniform(self, factor: f64) -> Self {
        match self {
            Scale::Uniform(v) => Scale::Uniform(v * factor),
            Scale::Pair([x, y]) => Scale::Pair([x * factor, y * factor]),
        }
    }
}

impl From<f64> for Scale {
    fn from(value: f64) -> Self {
        Scale::Uniform(value)
    }
}

impl Animated<Scale> {
    /// Evaluates `[sx, sy]` at `seconds`. When an overshooting ease (such as
    /// `in_back` or `elastic`) crosses zero between two keyframes on the same
    /// side of zero, that axis is held at `0` so the picture disappears rather
    /// than flashing mirrored; keyframes on opposite sides of zero cross it
    /// freely to perform a flip.
    pub fn scale_at(&self, seconds: f64) -> [f64; 2] {
        let mut xy = self.at(seconds).map_or([1.0, 1.0], Scale::xy);
        if let Animated::Keys(keys) = self
            && let Some(pair) = keys
                .windows(2)
                .find(|w| seconds >= w[0].t && seconds <= w[1].t)
        {
            let (a, b) = (pair[0].v.xy(), pair[1].v.xy());
            for axis in 0..2 {
                if (a[axis] > 0.0 && b[axis] > 0.0 && xy[axis] <= 0.0)
                    || (a[axis] < 0.0 && b[axis] < 0.0 && xy[axis] >= 0.0)
                {
                    xy[axis] = 0.0;
                }
            }
        }
        xy
    }
}

/// Written as the number itself for `Uniform` so existing cache keys stay the
/// same, and as `[x, y]` for non-uniform `Pair`.
impl std::fmt::Debug for Scale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Scale::Uniform(v) => v.fmt(f),
            Scale::Pair(xy) => xy.fmt(f),
        }
    }
}

/// The value an animated property has at one moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Key<T> {
    /// Seconds from the start of the clip. May be negative.
    pub t: f64,
    /// The value at that moment.
    pub v: T,
    /// How the value moves from this key to the next.
    #[serde(default, skip_serializing_if = "is_default")]
    pub ease: Ease,
}

/// The pace of the change between two keyframes: a named curve like
/// `"out_cubic"`, a cubic bezier `[x1, y1, x2, y2]` as in CSS
/// `cubic-bezier()`, a spring `{"kind": "spring", "bounce": 0.3}` or steps
/// `{"kind": "steps", "count": 4}`.
#[derive(Clone, Copy, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Ease {
    Curve(Curve),
    /// A cubic bezier from (0, 0) to (1, 1) through the control points
    /// (x1, y1) and (x2, y2), as CSS `cubic-bezier(x1, y1, x2, y2)`: x is
    /// the time between the keys, y how far the value has moved. x1 and x2
    /// are between 0 and 1; y1 and y2 below 0 or above 1 overshoot.
    Bezier([f64; 4]),
    Shaped(Shaped),
}

impl Default for Ease {
    fn default() -> Self {
        Ease::Curve(Curve::Linear)
    }
}

/// Written as the named curves always were (`Linear`, `InOut`, …) so that
/// cache keys made from it stay the same.
impl std::fmt::Debug for Ease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ease::Curve(curve) => curve.fmt(f),
            Ease::Bezier(points) => write!(f, "Bezier({points:?})"),
            Ease::Shaped(shaped) => shaped.fmt(f),
        }
    }
}

/// Told apart by the JSON value's type, for the clearest error from each.
impl<'de> Deserialize<'de> for Ease {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(_) => Curve::deserialize(value).map(Ease::Curve),
            serde_json::Value::Array(_) => <[f64; 4]>::deserialize(value).map(Ease::Bezier),
            serde_json::Value::Object(_) => Shaped::deserialize(value).map(Ease::Shaped),
            _ => {
                return Err(D::Error::custom(
                    r#"an ease is a name like "out_cubic", a cubic bezier [x1, y1, x2, y2], {"kind": "spring", "bounce": 0.3} or {"kind": "steps", "count": 4}"#,
                ));
            }
        }
        .map_err(D::Error::custom)
    }
}

/// A named easing curve. `in`, `out` and `in_out` are the cubic ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    /// Constant speed.
    #[default]
    Linear,
    /// Starts slowly (the same as `in_cubic`).
    In,
    /// Ends slowly (the same as `out_cubic`).
    Out,
    /// Starts and ends slowly (the same as `in_out_cubic`).
    InOut,
    /// Stays at this key's value, then jumps at the next key.
    Hold,
    InSine,
    OutSine,
    InOutSine,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    InQuart,
    OutQuart,
    InOutQuart,
    InQuint,
    OutQuint,
    InOutQuint,
    InExpo,
    OutExpo,
    InOutExpo,
    InCirc,
    OutCirc,
    InOutCirc,
    /// Pulls back a little before it starts: overshoots below the first key.
    InBack,
    /// Goes a little past the next key and comes back to it.
    OutBack,
    InOutBack,
    /// Winds up with growing oscillations: overshoots.
    InElastic,
    /// Springs past the next key and oscillates into it: overshoots.
    OutElastic,
    InOutElastic,
    /// Bounces off the first key's value, never past it.
    InBounce,
    /// Falls onto the next key's value and bounces on it, never past it.
    OutBounce,
    InOutBounce,
}

/// An ease with parameters, told apart by `kind`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shaped {
    /// A damped spring that arrives at the next key exactly at its time.
    Spring {
        /// From 0 (no overshoot: it glides in, critically damped) to 0.9
        /// (rings many times). 0.3 when left out.
        #[serde(default = "default_bounce", skip_serializing_if = "is_default_bounce")]
        bounce: f64,
    },
    /// Moves in `count` equal jumps, like CSS `steps(count)`, for
    /// stop-motion: it holds this key's value for the first 1/count of
    /// the time, then jumps 1/count of the way, and so on; the last jump
    /// lands on the next key at its time. `1` is `hold`.
    Steps { count: u32 },
}

fn default_bounce() -> f64 {
    0.3
}

fn is_default_bounce(value: &f64) -> bool {
    *value == default_bounce()
}

/// `ln(1000)`: a spring's motion decays by a factor of 1000 between its two keys.
const SPRING_SETTLE: f64 = 6.907_755_278_982_137;

/// Constants of the Penner / easings.net formulas.
const BACK: f64 = 1.70158;
const BACK_IN_OUT: f64 = BACK * 1.525;
const ELASTIC: f64 = 2.0 * std::f64::consts::PI / 3.0;
const ELASTIC_IN_OUT: f64 = 2.0 * std::f64::consts::PI / 4.5;

/// How a family of curves is laid out from its `in` curve.
#[derive(Clone, Copy)]
enum Side {
    In,
    /// `1 - in(1 - u)`.
    Out,
    /// `in(2u) / 2`, then `1 - in(2 - 2u) / 2`.
    InOut,
}

impl Curve {
    fn apply(self, progress: f64) -> f64 {
        use std::f64::consts::PI;
        let u = progress.clamp(0.0, 1.0);
        match self {
            Curve::Linear => return u,
            Curve::In | Curve::InCubic => return u * u * u,
            Curve::Out | Curve::OutCubic => return 1.0 - (1.0 - u).powi(3),
            Curve::InOut | Curve::InOutCubic if u < 0.5 => return 4.0 * u * u * u,
            Curve::InOut | Curve::InOutCubic => return 1.0 - (-2.0 * u + 2.0).powi(3) / 2.0,
            Curve::Hold => return 0.0,
            _ => {}
        }
        // The formulas below are a hair off at their ends.
        if u <= 0.0 {
            return 0.0;
        }
        if u >= 1.0 {
            return 1.0;
        }
        let half = u < 0.5;
        match self {
            Curve::InSine => 1.0 - (u * PI / 2.0).cos(),
            Curve::OutSine => (u * PI / 2.0).sin(),
            Curve::InOutSine => -((PI * u).cos() - 1.0) / 2.0,
            Curve::InQuad => u * u,
            Curve::OutQuad => 1.0 - (1.0 - u) * (1.0 - u),
            Curve::InOutQuad if half => 2.0 * u * u,
            Curve::InOutQuad => 1.0 - (-2.0 * u + 2.0).powi(2) / 2.0,
            Curve::InQuart => u.powi(4),
            Curve::OutQuart => 1.0 - (1.0 - u).powi(4),
            Curve::InOutQuart if half => 8.0 * u.powi(4),
            Curve::InOutQuart => 1.0 - (-2.0 * u + 2.0).powi(4) / 2.0,
            Curve::InQuint => u.powi(5),
            Curve::OutQuint => 1.0 - (1.0 - u).powi(5),
            Curve::InOutQuint if half => 16.0 * u.powi(5),
            Curve::InOutQuint => 1.0 - (-2.0 * u + 2.0).powi(5) / 2.0,
            Curve::InExpo => 2f64.powf(10.0 * u - 10.0),
            Curve::OutExpo => 1.0 - 2f64.powf(-10.0 * u),
            Curve::InOutExpo if half => 2f64.powf(20.0 * u - 10.0) / 2.0,
            Curve::InOutExpo => (2.0 - 2f64.powf(-20.0 * u + 10.0)) / 2.0,
            Curve::InCirc => 1.0 - (1.0 - u * u).sqrt(),
            Curve::OutCirc => (1.0 - (u - 1.0).powi(2)).sqrt(),
            Curve::InOutCirc if half => (1.0 - (1.0 - (2.0 * u).powi(2)).sqrt()) / 2.0,
            Curve::InOutCirc => ((1.0 - (-2.0 * u + 2.0).powi(2)).sqrt() + 1.0) / 2.0,
            Curve::InBack => (BACK + 1.0) * u * u * u - BACK * u * u,
            Curve::OutBack => 1.0 + (BACK + 1.0) * (u - 1.0).powi(3) + BACK * (u - 1.0).powi(2),
            Curve::InOutBack if half => {
                (2.0 * u).powi(2) * ((BACK_IN_OUT + 1.0) * 2.0 * u - BACK_IN_OUT) / 2.0
            }
            Curve::InOutBack => {
                ((2.0 * u - 2.0).powi(2) * ((BACK_IN_OUT + 1.0) * (u * 2.0 - 2.0) + BACK_IN_OUT)
                    + 2.0)
                    / 2.0
            }
            Curve::InElastic => -2f64.powf(10.0 * u - 10.0) * ((u * 10.0 - 10.75) * ELASTIC).sin(),
            Curve::OutElastic => 2f64.powf(-10.0 * u) * ((u * 10.0 - 0.75) * ELASTIC).sin() + 1.0,
            Curve::InOutElastic if half => {
                -(2f64.powf(20.0 * u - 10.0) * ((20.0 * u - 11.125) * ELASTIC_IN_OUT).sin()) / 2.0
            }
            Curve::InOutElastic => {
                2f64.powf(-20.0 * u + 10.0) * ((20.0 * u - 11.125) * ELASTIC_IN_OUT).sin() / 2.0
                    + 1.0
            }
            Curve::InBounce => 1.0 - out_bounce(1.0 - u),
            Curve::OutBounce => out_bounce(u),
            Curve::InOutBounce if half => (1.0 - out_bounce(1.0 - 2.0 * u)) / 2.0,
            Curve::InOutBounce => (1.0 + out_bounce(2.0 * u - 1.0)) / 2.0,
            Curve::Linear
            | Curve::In
            | Curve::Out
            | Curve::InOut
            | Curve::Hold
            | Curve::InCubic
            | Curve::OutCubic
            | Curve::InOutCubic => unreachable!(),
        }
    }

    fn area(self, progress: f64) -> f64 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Curve::Linear => return u * u / 2.0,
            Curve::In | Curve::InCubic => return u.powi(4) / 4.0,
            Curve::Out | Curve::OutCubic => return u - (1.0 - (1.0 - u).powi(4)) / 4.0,
            Curve::InOut | Curve::InOutCubic if u < 0.5 => return u.powi(4),
            Curve::InOut | Curve::InOutCubic => return u - 0.5 + (2.0 - 2.0 * u).powi(4) / 16.0,
            Curve::Hold => return 0.0,
            Curve::InElastic | Curve::OutElastic | Curve::InOutElastic => {
                return integrate(|s| self.apply(s), u);
            }
            _ => {}
        }
        // The area under each family's `in` curve from 0 to `x`.
        let (side, of_in): (Side, fn(f64) -> f64) = match self {
            Curve::InSine => (Side::In, |x| {
                x - 2.0 / std::f64::consts::PI * (x * std::f64::consts::PI / 2.0).sin()
            }),
            Curve::OutSine => (Side::Out, |x| {
                x - 2.0 / std::f64::consts::PI * (x * std::f64::consts::PI / 2.0).sin()
            }),
            Curve::InOutSine => (Side::InOut, |x| {
                x - 2.0 / std::f64::consts::PI * (x * std::f64::consts::PI / 2.0).sin()
            }),
            Curve::InQuad => (Side::In, |x| x.powi(3) / 3.0),
            Curve::OutQuad => (Side::Out, |x| x.powi(3) / 3.0),
            Curve::InOutQuad => (Side::InOut, |x| x.powi(3) / 3.0),
            Curve::InQuart => (Side::In, |x| x.powi(5) / 5.0),
            Curve::OutQuart => (Side::Out, |x| x.powi(5) / 5.0),
            Curve::InOutQuart => (Side::InOut, |x| x.powi(5) / 5.0),
            Curve::InQuint => (Side::In, |x| x.powi(6) / 6.0),
            Curve::OutQuint => (Side::Out, |x| x.powi(6) / 6.0),
            Curve::InOutQuint => (Side::InOut, |x| x.powi(6) / 6.0),
            Curve::InExpo => (Side::In, area_in_expo),
            Curve::OutExpo => (Side::Out, area_in_expo),
            Curve::InOutExpo => (Side::InOut, area_in_expo),
            Curve::InCirc => (Side::In, area_in_circ),
            Curve::OutCirc => (Side::Out, area_in_circ),
            Curve::InOutCirc => (Side::InOut, area_in_circ),
            Curve::InBack => (Side::In, |x| area_in_back(BACK, x)),
            Curve::OutBack => (Side::Out, |x| area_in_back(BACK, x)),
            Curve::InOutBack => (Side::InOut, |x| area_in_back(BACK_IN_OUT, x)),
            Curve::InBounce => (Side::In, area_in_bounce),
            Curve::OutBounce => (Side::Out, area_in_bounce),
            Curve::InOutBounce => (Side::InOut, area_in_bounce),
            _ => unreachable!(),
        };
        match side {
            Side::In => of_in(u),
            Side::Out => u - (of_in(1.0) - of_in(1.0 - u)),
            Side::InOut if u < 0.5 => of_in(2.0 * u) / 4.0,
            Side::InOut => u - 0.5 + of_in(2.0 - 2.0 * u) / 4.0,
        }
    }

    fn overshoots(self) -> bool {
        matches!(
            self,
            Curve::InBack
                | Curve::OutBack
                | Curve::InOutBack
                | Curve::InElastic
                | Curve::OutElastic
                | Curve::InOutElastic
        )
    }
}

/// easings.net's `easeOutBounce`.
fn out_bounce(x: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if x < 1.0 / D {
        N * x * x
    } else if x < 2.0 / D {
        N * (x - 1.5 / D).powi(2) + 0.75
    } else if x < 2.5 / D {
        N * (x - 2.25 / D).powi(2) + 0.9375
    } else {
        N * (x - 2.625 / D).powi(2) + 0.984375
    }
}

/// The area under [`out_bounce`] from 0 to `x`, parabola by parabola.
fn area_out_bounce(x: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    // Each piece: where it starts, its vertex and its height there.
    let pieces = [
        (0.0, 0.0, 0.0),
        (1.0 / D, 1.5 / D, 0.75),
        (2.0 / D, 2.25 / D, 0.9375),
        (2.5 / D, 2.625 / D, 0.984375),
    ];
    let mut area = 0.0;
    for (i, &(from, vertex, height)) in pieces.iter().enumerate() {
        let to = pieces.get(i + 1).map_or(1.0, |next| next.0).min(x);
        if to <= from {
            break;
        }
        area += N / 3.0 * ((to - vertex).powi(3) - (from - vertex).powi(3)) + height * (to - from);
    }
    area
}

fn area_in_bounce(x: f64) -> f64 {
    x - (area_out_bounce(1.0) - area_out_bounce(1.0 - x))
}

fn area_in_expo(x: f64) -> f64 {
    (2f64.powf(10.0 * x - 10.0) - 2f64.powi(-10)) / (10.0 * std::f64::consts::LN_2)
}

fn area_in_circ(x: f64) -> f64 {
    x - (x * (1.0 - x * x).max(0.0).sqrt() + x.asin()) / 2.0
}

fn area_in_back(c: f64, x: f64) -> f64 {
    (c + 1.0) * x.powi(4) / 4.0 - c * x.powi(3) / 3.0
}

/// The integral of `f` from 0 to `u` (0 to 1) by five-point Gauss–Legendre
/// on panels of 1/64 laid from 0, the last one cut short at `u`: a fixed
/// scheme, so it gives the same sum everywhere, exact to about 1e-12 for
/// smooth curves; the kink of an `in_out` curve falls on a panel's edge.
fn integrate(f: impl Fn(f64) -> f64, u: f64) -> f64 {
    const PANELS: f64 = 64.0;
    const NODES: [(f64, f64); 5] = [
        (0.0, 0.568_888_888_888_888_9),
        (-0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (-0.906_179_845_938_664, 0.236_926_885_056_189_1),
        (0.906_179_845_938_664, 0.236_926_885_056_189_1),
    ];
    let panel = |from: f64, to: f64| {
        let (middle, half) = ((from + to) / 2.0, (to - from) / 2.0);
        half * NODES
            .iter()
            .map(|&(x, weight)| weight * f(middle + half * x))
            .sum::<f64>()
    };
    let whole = (u * PANELS).floor().clamp(0.0, PANELS) as usize;
    let mut area: f64 = (0..whole)
        .map(|k| panel(k as f64 / PANELS, (k + 1) as f64 / PANELS))
        .sum();
    let start = whole as f64 / PANELS;
    if u > start {
        area += panel(start, u);
    }
    area
}

/// The `t` at which the bezier's x reaches `x`: Newton's method from `x`,
/// and bisection when that does not settle. Only arithmetic, so it gives
/// the same answer on every machine.
fn bezier_t([x1, _, x2, _]: [f64; 4], x: f64) -> f64 {
    let c = 3.0 * x1;
    let b = 3.0 * (x2 - x1) - c;
    let a = 1.0 - c - b;
    let at = |t: f64| ((a * t + b) * t + c) * t;
    let mut t = x;
    for _ in 0..8 {
        let error = at(t) - x;
        if error.abs() < 1e-14 {
            return t;
        }
        let slope = (3.0 * a * t + 2.0 * b) * t + c;
        if slope.abs() < 1e-9 {
            break;
        }
        t -= error / slope;
        if !(0.0..=1.0).contains(&t) {
            break;
        }
    }
    // x rises with t, since x1 and x2 are between 0 and 1.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..80 {
        let middle = (low + high) / 2.0;
        if at(middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

fn bezier_y([_, y1, _, y2]: [f64; 4], t: f64) -> f64 {
    let c = 3.0 * y1;
    let b = 3.0 * (y2 - y1) - c;
    let a = 1.0 - c - b;
    ((a * t + b) * t + c) * t
}

fn bezier(points: [f64; 4], u: f64) -> f64 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    bezier_y(points, bezier_t(points, u))
}

/// The area under a bezier up to `u`: ∫ y dx = ∫ y(t) x'(t) dt up to the
/// `t` of `u`, a polynomial of degree 5, which three-point Gauss–Legendre
/// integrates exactly.
fn bezier_area(points: [f64; 4], u: f64) -> f64 {
    let [x1, _, x2, _] = points;
    let end = if u >= 1.0 { 1.0 } else { bezier_t(points, u) };
    let c = 3.0 * x1;
    let b = 3.0 * (x2 - x1) - c;
    let a = 1.0 - c - b;
    let slope = |t: f64| (3.0 * a * t + 2.0 * b) * t + c;
    let half = end / 2.0;
    let node = (0.6f64).sqrt();
    let f = |t: f64| bezier_y(points, t) * slope(t);
    half * (5.0 / 9.0 * f(half - half * node)
        + 8.0 / 9.0 * f(half)
        + 5.0 / 9.0 * f(half + half * node))
}

/// A spring released from the first key toward the next with no speed,
/// critically damped at bounce 0 and less damped above (damping ratio
/// `1 - bounce`). Its stiffness is set so that its motion has decayed by a
/// factor of 1000 at the next key; what little is left is spread evenly
/// over the segment, so it arrives exactly then.
fn spring(bounce: f64, u: f64) -> f64 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let free = |u: f64| {
        let damping = 1.0 - bounce;
        // damping × natural frequency is the decay rate.
        let omega = SPRING_SETTLE / damping;
        if bounce <= 0.0 {
            1.0 - (1.0 + omega * u) * (-omega * u).exp()
        } else {
            let ringing = omega * (1.0 - damping * damping).sqrt();
            1.0 - (-SPRING_SETTLE * u).exp()
                * ((ringing * u).cos() + SPRING_SETTLE / ringing * (ringing * u).sin())
        }
    };
    free(u) + u * (1.0 - free(1.0))
}

impl Ease {
    /// Maps progress between two keys (0–1) to how far the value has moved:
    /// 0 at the first key, 1 at the next (0 for `hold`).
    pub fn apply(self, progress: f64) -> f64 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Ease::Curve(curve) => curve.apply(progress),
            Ease::Bezier(points) => bezier(points, u),
            Ease::Shaped(Shaped::Spring { bounce }) => spring(bounce, u),
            Ease::Shaped(Shaped::Steps { count }) => {
                let count = count.max(1) as f64;
                (u * count).floor() / count
            }
        }
    }

    /// The area under the curve from 0 to `progress`.
    fn area(self, progress: f64) -> f64 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Ease::Curve(curve) => curve.area(progress),
            Ease::Bezier(points) => bezier_area(points, u),
            Ease::Shaped(Shaped::Spring { bounce }) => integrate(|s| spring(bounce, s), u),
            Ease::Shaped(Shaped::Steps { count }) => {
                let count = count.max(1) as f64;
                let k = (u * count).floor().min(count);
                k * (k - 1.0) / (2.0 * count * count) + k / count * (u - k / count)
            }
        }
    }

    /// How it is written in short: `out_back`, `bezier(0.2,0.8,0.2,1)`,
    /// `spring(0.3)` or `steps(4)`.
    pub fn name(self) -> String {
        match self {
            Ease::Curve(curve) => match serde_json::to_value(curve) {
                Ok(serde_json::Value::String(name)) => name,
                _ => unreachable!("a curve is written as its name"),
            },
            Ease::Bezier(points) => format!("bezier({})", points.map(|v| v.to_string()).join(",")),
            Ease::Shaped(Shaped::Spring { bounce }) => format!("spring({bounce})"),
            Ease::Shaped(Shaped::Steps { count }) => format!("steps({count})"),
        }
    }

    /// Whether the value can go beyond the two keys it moves between.
    pub fn overshoots(self) -> bool {
        match self {
            Ease::Curve(curve) => curve.overshoots(),
            Ease::Bezier([_, y1, _, y2]) => {
                !((0.0..=1.0).contains(&y1) && (0.0..=1.0).contains(&y2))
            }
            Ease::Shaped(Shaped::Spring { bounce }) => bounce > 0.0,
            Ease::Shaped(Shaped::Steps { .. }) => false,
        }
    }

    /// Why the ease is unusable, if it is.
    pub(crate) fn problem(self) -> Option<&'static str> {
        match self {
            Ease::Curve(_) => None,
            Ease::Bezier(points) if points.iter().any(|v| !v.is_finite()) => {
                Some("has a cubic bezier ease with a number that is not finite")
            }
            Ease::Bezier([x1, _, x2, _])
                if !((0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2)) =>
            {
                Some("has a cubic bezier ease [x1, y1, x2, y2] whose x1 or x2 is outside 0 to 1")
            }
            Ease::Bezier(_) => None,
            Ease::Shaped(Shaped::Spring { bounce }) if !(0.0..=0.9).contains(&bounce) => {
                Some("has a spring ease whose bounce is not between 0 and 0.9")
            }
            Ease::Shaped(Shaped::Steps { count: 0 }) => {
                Some("has a steps ease with a count of 0; use 1 or more")
            }
            Ease::Shaped(_) => None,
        }
    }
}

/// Values that can be interpolated.
pub trait Blend: Clone {
    fn blend(self, other: Self, amount: f64) -> Self;
    /// The numbers that make up the value.
    fn components(&self) -> Vec<f64>;
}

impl Blend for f64 {
    fn blend(self, other: f64, amount: f64) -> f64 {
        self + (other - self) * amount
    }

    fn components(&self) -> Vec<f64> {
        vec![*self]
    }
}

impl Blend for [f64; 2] {
    fn blend(self, other: [f64; 2], amount: f64) -> [f64; 2] {
        [
            self[0].blend(other[0], amount),
            self[1].blend(other[1], amount),
        ]
    }

    fn components(&self) -> Vec<f64> {
        self.to_vec()
    }
}

impl Blend for Scale {
    fn blend(self, other: Scale, amount: f64) -> Scale {
        match (self, other) {
            (Scale::Uniform(a), Scale::Uniform(b)) => Scale::Uniform(a.blend(b, amount)),
            _ => Scale::Pair(self.xy().blend(other.xy(), amount)),
        }
    }

    fn components(&self) -> Vec<f64> {
        match self {
            Scale::Uniform(v) => vec![*v],
            Scale::Pair(xy) => xy.to_vec(),
        }
    }
}

impl Blend for [f64; 4] {
    fn blend(self, other: [f64; 4], amount: f64) -> [f64; 4] {
        std::array::from_fn(|i| self[i].blend(other[i], amount))
    }

    fn components(&self) -> Vec<f64> {
        self.to_vec()
    }
}

/// Channel by channel, on the `#rrggbb` values as they are written; an
/// ease that overshoots stops each channel at 0 and 255.
impl Blend for Color {
    fn blend(self, other: Color, amount: f64) -> Color {
        Color(std::array::from_fn(|i| {
            (self.0[i] as f64)
                .blend(other.0[i] as f64, amount)
                .round()
                .clamp(0.0, 255.0) as u8
        }))
    }

    fn components(&self) -> Vec<f64> {
        self.0.iter().map(|&channel| channel as f64).collect()
    }
}

/// A tone curve, point by point; curves with different numbers of points
/// do not mix, and the first holds until the second takes over.
impl Blend for Vec<[f64; 2]> {
    fn blend(self, other: Vec<[f64; 2]>, amount: f64) -> Vec<[f64; 2]> {
        if self.len() != other.len() {
            return if amount < 1.0 { self } else { other };
        }
        self.into_iter()
            .zip(other)
            .map(|(a, b)| a.blend(b, amount))
            .collect()
    }

    fn components(&self) -> Vec<f64> {
        self.iter().flatten().copied().collect()
    }
}

impl Animated<f64> {
    /// The value added up from the start of the clip to `seconds` after it
    /// (negative before): for a speed, the seconds of source played.
    pub fn integral(&self, seconds: f64) -> f64 {
        let keys = match self {
            Animated::Fixed(value) => return value * seconds,
            Animated::Keys(keys) => keys,
        };
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return 0.0;
        };
        // From the first key to `t`.
        let upto = |t: f64| {
            if t <= first.t {
                return (t - first.t) * first.v;
            }
            let mut area = 0.0;
            for pair in keys.windows(2) {
                let (from, to) = (&pair[0], &pair[1]);
                let span = to.t - from.t;
                let progress = ((t - from.t) / span).clamp(0.0, 1.0);
                area += span * (from.v * progress + (to.v - from.v) * from.ease.area(progress));
                if t <= to.t {
                    return area;
                }
            }
            area + (t - last.t) * last.v
        };
        upto(seconds) - upto(0.0)
    }

    /// Whether a speed plays its source backwards: its values are below 0.
    pub fn reverses(&self) -> bool {
        match self {
            Animated::Fixed(value) => *value < 0.0,
            Animated::Keys(keys) => keys.iter().any(|key| key.v < 0.0),
        }
    }

    /// The same animation with every value made positive: for a speed,
    /// how fast it goes through its source whichever way it goes.
    pub fn magnitude(&self) -> Self {
        match self {
            Animated::Fixed(value) => Animated::Fixed(value.abs()),
            Animated::Keys(keys) => Animated::Keys(
                keys.iter()
                    .map(|key| Key {
                        v: key.v.abs(),
                        ..key.clone()
                    })
                    .collect(),
            ),
        }
    }

    /// The seconds from the start of the clip at which [`Self::integral`]
    /// reaches `total`. Every value must be above 0.
    pub fn seconds_for(&self, total: f64) -> f64 {
        if let Animated::Fixed(value) = self {
            return total / value;
        }
        let values = self.values();
        let slowest = values.iter().copied().fold(f64::INFINITY, f64::min);
        let fastest = values.iter().copied().fold(0.0, f64::max);
        let (mut low, mut high) = match total >= 0.0 {
            true => (total / fastest, total / slowest),
            false => (total / slowest, total / fastest),
        };
        for _ in 0..64 {
            let middle = (low + high) / 2.0;
            match self.integral(middle) < total {
                true => low = middle,
                false => high = middle,
            }
        }
        (low + high) / 2.0
    }
}

impl<T: Blend> Animated<T> {
    /// The value `seconds` after the start of the clip. Before the first key
    /// and after the last, the value holds. `None` only without any key.
    pub fn at(&self, seconds: f64) -> Option<T> {
        let keys = match self {
            Animated::Fixed(value) => return Some(value.clone()),
            Animated::Keys(keys) => keys,
        };
        let next = keys.partition_point(|key| key.t <= seconds);
        match (
            next.checked_sub(1).map(|index| &keys[index]),
            keys.get(next),
        ) {
            (Some(from), Some(to)) => Some(from.v.clone().blend(
                to.v.clone(),
                from.ease.apply((seconds - from.t) / (to.t - from.t)),
            )),
            (Some(only), None) | (None, Some(only)) => Some(only.v.clone()),
            (None, None) => None,
        }
    }

    /// The value, when it never changes.
    pub fn fixed(&self) -> Option<T> {
        match self {
            Animated::Fixed(value) => Some(value.clone()),
            Animated::Keys(_) => None,
        }
    }

    /// Every value the property is set to.
    pub fn values(&self) -> Vec<T> {
        match self {
            Animated::Fixed(value) => vec![value.clone()],
            Animated::Keys(keys) => keys.iter().map(|key| key.v.clone()).collect(),
        }
    }

    /// Why the animation is unusable, if it is.
    pub fn problem(&self) -> Option<&'static str> {
        let Animated::Keys(keys) = self else {
            return None;
        };
        if keys.is_empty() {
            Some("needs at least one keyframe")
        } else if keys.iter().any(|key| !key.t.is_finite()) {
            Some("has a keyframe without a finite time")
        } else if keys.windows(2).any(|pair| pair[1].t <= pair[0].t) {
            Some("keyframes must be in increasing time order")
        } else {
            keys.iter().find_map(|key| key.ease.problem())
        }
    }

    /// Whether the value can go beyond its keys somewhere: some key eases
    /// into the next with an overshooting curve.
    pub fn overshoots(&self) -> bool {
        match self {
            Animated::Fixed(_) => false,
            Animated::Keys(keys) => keys.windows(2).any(|pair| pair[0].ease.overshoots()),
        }
    }

    /// Every value the property is set to and, between keys whose ease
    /// overshoots, 63 more along the way, closely enough to find how far
    /// it goes.
    pub fn swept(&self) -> Vec<T> {
        let Animated::Keys(keys) = self else {
            return self.values();
        };
        let mut out = Vec::new();
        for (index, key) in keys.iter().enumerate() {
            out.push(key.v.clone());
            if let Some(next) = keys.get(index + 1)
                && key.ease.overshoots()
            {
                out.extend((1..64).map(|n| {
                    key.v
                        .clone()
                        .blend(next.v.clone(), key.ease.apply(n as f64 / 64.0))
                }));
            }
        }
        out
    }

    pub(super) fn shift(&mut self, seconds: f64) {
        if let Animated::Keys(keys) = self {
            keys.iter_mut()
                .for_each(|key| key.t = ((key.t + seconds) * 1e6).round() / 1e6);
        }
    }
}

#[cfg(test)]
mod tests;
