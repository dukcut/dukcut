//! An animated number shown in a text clip: a counter, a percentage, a
//! countdown or a timer.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, Key, is_default};

/// Where in a text's `content` its number is written.
pub const PLACEHOLDER: &str = "{#}";

/// Most `decimals` a number may have.
pub const MOST_DECIMALS: u8 = 6;
/// Most digits `pad` may ask for.
pub const MOST_PAD: u8 = 12;
/// Largest value a number may be set to, either way: past it a value no
/// longer has a whole number of hundred-thousandths.
pub const LARGEST: f64 = 1e15;

/// A number written into a text's `content` where it says `{#}`, as it is
/// on each frame: counted up, down or held, through keyframes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Number {
    /// The value: fixed, or keyframes with eases like any animated
    /// property. With `form` `mm:ss` or `h:mm:ss`, seconds.
    pub value: Animated<f64>,
    /// Digits after the decimal mark, always all written: `2` shows
    /// `3.50`. 0 by default, at most 6. In `compact` form, the digits of
    /// the shortened value (`1.2K`); in a time form, of the seconds.
    #[serde(default, skip_serializing_if = "is_default")]
    pub decimals: u8,
    /// Written between groups of three digits of the whole part:
    /// `","` for `12,500`, `"."` for `12.500`, `" "` for `12 500`. None by
    /// default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub separator: String,
    /// Written before the decimals. `"."` by default; `","` for `12,5`.
    #[serde(default = "point", skip_serializing_if = "is_point")]
    pub decimal_mark: String,
    /// The fewest digits of the whole part (in a time form, of its first
    /// field), with zeros in front: `3` shows `7` as `007`. At most 12.
    #[serde(default, skip_serializing_if = "is_default")]
    pub pad: u8,
    /// `auto` writes a minus before a value below zero; `always` also a
    /// plus before one above zero. Zero has no sign.
    #[serde(default, skip_serializing_if = "is_default")]
    pub sign: Sign,
    /// How the value is written. `plain` by default.
    #[serde(default, skip_serializing_if = "is_default")]
    pub form: Form,
    /// How the value is brought to the digits shown: `nearest` (halves away
    /// from zero, the default), `down` or `up` (toward lower or higher
    /// values). Between two keys whose ease does not overshoot, the value
    /// shown never leaves the range of the two keys.
    #[serde(default, skip_serializing_if = "is_default")]
    pub round: Round,
}

/// How a number's sign is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Sign {
    /// A minus before a value below zero.
    #[default]
    Auto,
    /// A minus below zero, a plus above it.
    Always,
}

/// How a number is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Form {
    /// Digits, grouped by `separator`: `12,500.5`.
    #[default]
    #[serde(rename = "plain")]
    Plain,
    /// From a thousand on, shortened with `K`, `M`, `B` or `T`, with
    /// `decimals` digits after the mark: `1.2K`, `3.4M`. Below a thousand,
    /// the whole value: `950`.
    #[serde(rename = "compact")]
    Compact,
    /// The value is seconds, written as minutes and seconds: `01:30`. The
    /// minutes have two digits at least and are not cut at an hour.
    #[serde(rename = "mm:ss")]
    MinutesSeconds,
    /// The value is seconds, written as hours, minutes and seconds: `1:05:00`.
    #[serde(rename = "h:mm:ss")]
    HoursMinutesSeconds,
}

/// How a number is brought to the digits shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Round {
    /// To the nearest, halves away from zero.
    #[default]
    Nearest,
    /// Toward lower values.
    Down,
    /// Toward higher values.
    Up,
}

fn point() -> String {
    ".".into()
}

fn is_point(mark: &String) -> bool {
    mark == "."
}

/// The suffixes of the compact form, from a thousand up.
const UNITS: [&str; 4] = ["K", "M", "B", "T"];

impl Number {
    /// A number fixed at `value`, written plainly.
    pub fn fixed(value: f64) -> Number {
        Number {
            value: Animated::Fixed(value),
            decimals: 0,
            separator: String::new(),
            decimal_mark: point(),
            pad: 0,
            sign: Sign::Auto,
            form: Form::Plain,
            round: Round::Nearest,
        }
    }

    /// The number as it is written `seconds` into the clip.
    pub fn at(&self, seconds: f64) -> String {
        let value = self.value.at(seconds).unwrap_or(0.0);
        // The range the value is kept in: the keys either side, unless the
        // ease between them goes past them.
        let range = match &self.value {
            Animated::Fixed(value) => Some((*value, *value)),
            Animated::Keys(keys) => around(keys, seconds),
        };
        let mut steps = self.steps(value, self.round);
        if let Some((low, high)) = range {
            // The keys themselves are shown as `round` has them; nothing
            // between them is shown past them.
            let (low, high) = (self.steps(low, self.round), self.steps(high, self.round));
            if self.amount(steps) > self.amount(high) {
                steps = high;
            } else if self.amount(steps) < self.amount(low) {
                steps = low;
            }
        }
        self.write(steps)
    }

    /// What the number may be written as anywhere in its clip, with each
    /// of its digits replaced by each digit in turn: among these is the
    /// widest it is ever drawn.
    pub fn widest(&self) -> Vec<String> {
        let mut values = self.value.swept();
        // Between keys of different signs, a value just short of zero
        // has the most digits after the mark.
        if values.iter().any(|v| *v < 0.0) && values.iter().any(|v| *v > 0.0) {
            values.push(0.0);
        }
        let mut written: Vec<String> = values
            .into_iter()
            .flat_map(|value| {
                // Both ways, so a value that rounds up to one more digit is seen.
                [Round::Down, Round::Up].map(|round| self.write(self.steps(value, round)))
            })
            .flat_map(|shown| {
                (b'0'..=b'9').map(move |digit| {
                    shown
                        .chars()
                        .map(|c| match c.is_ascii_digit() {
                            true => digit as char,
                            false => c,
                        })
                        .collect::<String>()
                })
            })
            .collect();
        written.sort();
        written.dedup();
        written
    }

    /// Why the number cannot be shown, with the field it is about.
    pub fn problem(&self) -> Option<(&'static str, String)> {
        if let Some(problem) = self.value.problem() {
            return Some(("value", format!("number value {problem}")));
        }
        if self
            .value
            .swept()
            .iter()
            .any(|v| !v.is_finite() || v.abs() > LARGEST)
        {
            return Some((
                "value",
                format!("number value must be finite and at most {LARGEST:e} either way"),
            ));
        }
        if self.decimals > MOST_DECIMALS {
            return Some((
                "decimals",
                format!(
                    "number decimals is {}, at most {MOST_DECIMALS}",
                    self.decimals
                ),
            ));
        }
        if self.pad > MOST_PAD {
            return Some((
                "pad",
                format!("number pad is {}, at most {MOST_PAD}", self.pad),
            ));
        }
        if self.decimals > 0 && self.decimal_mark.is_empty() {
            return Some((
                "decimal_mark",
                "number decimal_mark is empty but decimals are shown".into(),
            ));
        }
        if self.separator.chars().any(|c| c.is_ascii_digit())
            || self.decimal_mark.chars().any(|c| c.is_ascii_digit())
        {
            return Some((
                "separator",
                "number separator and decimal_mark cannot hold digits".into(),
            ));
        }
        None
    }

    pub(super) fn shift(&mut self, seconds: f64) {
        self.value.shift(seconds);
    }

    /// The size of one step of the digits shown in `unit` (always 0 but
    /// in the compact form).
    fn step(&self, unit: u8) -> f64 {
        match unit {
            0 if self.form == Form::Compact => 1.0,
            unit => 1000f64.powi(i32::from(unit)) * 10f64.powi(-i32::from(self.decimals)),
        }
    }

    /// The value `steps` stand for.
    fn amount(&self, steps: Steps) -> f64 {
        steps.count as f64 * self.step(steps.unit)
    }

    /// `value` as a whole number of steps of the digits shown, brought there
    /// by `round`.
    fn steps(&self, value: f64, round: Round) -> Steps {
        let unit = match self.form {
            Form::Compact => unit(value),
            _ => 0,
        };
        let scaled = value / self.step(unit);
        // Values a hair off a step, from adding up floats, are on it.
        let count = match round {
            Round::Nearest => scaled.round(),
            Round::Down => (scaled + 1e-9).floor(),
            Round::Up => (scaled - 1e-9).ceil(),
        };
        let mut steps = Steps {
            count: count as i64,
            unit,
        };
        // 999.96K at one decimal is 1000.0K: written 1.0M.
        if self.form == Form::Compact {
            let whole = 1000 * 10i64.pow(u32::from(self.decimals));
            let limit = if steps.unit == 0 { 1000 } else { whole };
            if steps.count.abs() >= limit && (steps.unit as usize) < UNITS.len() {
                let up = steps.unit + 1;
                steps = Steps {
                    count: round_div(
                        steps.count * if steps.unit == 0 { whole / 1000 } else { 1 },
                        1000,
                    ),
                    unit: up,
                };
            }
        }
        steps
    }

    /// The text for a value of `steps`.
    fn write(&self, steps: Steps) -> String {
        let decimals = match (self.form, steps.unit) {
            (Form::Compact, 0) => 0,
            _ => u32::from(self.decimals),
        };
        let size = 10u64.pow(decimals);
        let magnitude = steps.count.unsigned_abs();
        let (whole, fraction) = (magnitude / size, magnitude % size);
        let mut out = String::new();
        if steps.count < 0 {
            out.push('-');
        } else if steps.count > 0 && self.sign == Sign::Always {
            out.push('+');
        }
        let pad = usize::from(self.pad);
        match self.form {
            Form::Plain | Form::Compact => {
                out.push_str(&grouped(&format!("{whole:0pad$}"), &self.separator))
            }
            Form::MinutesSeconds => {
                let width = pad.max(2);
                out.push_str(&format!("{:0width$}:{:02}", whole / 60, whole % 60));
            }
            Form::HoursMinutesSeconds => {
                let width = pad.max(1);
                out.push_str(&format!(
                    "{:0width$}:{:02}:{:02}",
                    whole / 3600,
                    whole / 60 % 60,
                    whole % 60
                ));
            }
        }
        if decimals > 0 {
            out.push_str(&self.decimal_mark);
            out.push_str(&format!("{fraction:0width$}", width = decimals as usize));
        }
        if self.form == Form::Compact && steps.unit > 0 {
            out.push_str(UNITS[steps.unit as usize - 1]);
        }
        out
    }
}

/// A value as a whole number of steps of the digits shown, and in the
/// compact form the unit it is counted in (0 for ones, 1 for thousands…).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Steps {
    count: i64,
    unit: u8,
}

/// The compact unit a value is counted in.
fn unit(value: f64) -> u8 {
    let mut unit = 0;
    let mut magnitude = value.abs();
    while magnitude >= 1000.0 && (unit as usize) < UNITS.len() {
        magnitude /= 1000.0;
        unit += 1;
    }
    unit
}

/// `a / b` to the nearest, halves away from zero.
fn round_div(a: i64, b: i64) -> i64 {
    let half = b / 2;
    match a < 0 {
        true => -((-a + half) / b),
        false => (a + half) / b,
    }
}

/// `digits` with `separator` between groups of three, from the right.
fn grouped(digits: &str, separator: &str) -> String {
    if separator.is_empty() {
        return digits.to_string();
    }
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push_str(separator);
        }
        out.push(digit);
    }
    out
}

/// The values of the keys either side of `seconds`, lower first, unless
/// the ease between them overshoots; the one key's value before the first
/// and after the last.
fn around(keys: &[Key<f64>], seconds: f64) -> Option<(f64, f64)> {
    let next = keys.partition_point(|key| key.t <= seconds);
    match (next.checked_sub(1).map(|i| &keys[i]), keys.get(next)) {
        (Some(from), Some(to)) => {
            (!from.ease.overshoots()).then(|| (from.v.min(to.v), from.v.max(to.v)))
        }
        (Some(only), None) | (None, Some(only)) => Some((only.v, only.v)),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests;
