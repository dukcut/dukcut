//! How a text's letters, words or lines come in and go out, one after
//! another: `text.animate`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Curve, Ease};

/// How a text comes in and goes out unit by unit: its letters, words or
/// lines move from where `in` says to their places, one after another,
/// and away to where `out` says at the end of the clip. The text is laid
/// out once, as it is without `animate`; each unit moves from its own
/// place, and the background box is there from the start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextAnimate {
    /// Continuous motion between entrance and exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave: Option<TextWave>,
    /// Draw a caret during a typewriter entrance.
    #[serde(default, skip_serializing_if = "super::is_default")]
    pub cursor: bool,
    /// How the units come in, from the start of the clip: a preset
    /// (`"typewriter"`, `"pop"`, `"rise"`, `"fade"`) or an object.
    #[serde(rename = "in", default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Reveal>,
    /// How they go out, ending on the clip's last frame: the same as
    /// `in`, played backward when written the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<Reveal>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextWave {
    #[serde(default)]
    pub by: Unit,
    pub period: f64,
    #[serde(default)]
    pub delay: f64,
    #[serde(default)]
    pub offset: [f64; 2],
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub scale: f64,
}

/// An entrance or an exit: a preset's name, or an object (which may start
/// from a `preset` and change some of its fields).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "TextReveal")]
pub enum Reveal {
    Preset(Preset),
    Custom(Motion),
}

/// Told apart by the JSON value's type, for the clearest error from each.
impl<'de> Deserialize<'de> for Reveal {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(_) => Preset::deserialize(value).map(Reveal::Preset),
            serde_json::Value::Object(_) => Motion::deserialize(value).map(Reveal::Custom),
            _ => {
                return Err(D::Error::custom(
                    r#"an entrance or exit is a preset ("typewriter", "pop", "rise" or "fade") or an object like {"by": "word", "offset": [0, 0.5]}"#,
                ));
            }
        }
        .map_err(D::Error::custom)
    }
}

/// Named entrances and exits, each a shorthand for the fields of a
/// [`Motion`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "TextRevealPreset")]
pub enum Preset {
    /// By letter, each simply appearing in turn: `{"by": "letter",
    /// "duration": 1, "stagger": 1, "ease": "linear", "opacity": 0}`.
    Typewriter,
    /// By word, each growing from nothing past its size and back:
    /// `{"by": "word", "duration": 0.6, "stagger": 0.5, "ease": "out_back",
    /// "opacity": 0, "scale": 0}`.
    Pop,
    /// By word, each rising half its height into place as it fades in:
    /// `{"by": "word", "duration": 0.8, "stagger": 0.5, "ease": "out_cubic",
    /// "opacity": 0, "offset": [0, 0.5]}`.
    Rise,
    /// By word, each fading in: `{"by": "word", "duration": 0.8,
    /// "stagger": 0.5, "ease": "out_cubic", "opacity": 0}`.
    Fade,
}

impl Preset {
    /// The fields it stands for.
    pub fn moves(self) -> Moves {
        let fade = Moves {
            by: Unit::Word,
            duration: 0.8,
            stagger: 0.5,
            order: None,
            seed: 0,
            ease: Ease::Curve(Curve::OutCubic),
            opacity: 0.0,
            offset: [0.0, 0.0],
            scale: 1.0,
            rotation: 0.0,
        };
        match self {
            Preset::Fade => fade,
            Preset::Rise => Moves {
                offset: [0.0, 0.5],
                ..fade
            },
            Preset::Pop => Moves {
                duration: 0.6,
                ease: Ease::Curve(Curve::OutBack),
                scale: 0.0,
                ..fade
            },
            Preset::Typewriter => Moves {
                by: Unit::Letter,
                duration: 1.0,
                stagger: 1.0,
                ease: Ease::Curve(Curve::Linear),
                ..fade
            },
        }
    }
}

/// An entrance or an exit written field by field. Fields left out are
/// those of `preset`, or of `"fade"` without one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "TextMotion")]
pub struct Motion {
    /// The preset whose fields apply where this leaves them out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    /// What moves on its own: `letter` (a letter with its accents, an
    /// emoji, a ligature; a joined word of Arabic and other cursive
    /// scripts stays whole), `word` (what lies between spaces, with its
    /// punctuation) or `line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Unit>,
    /// Seconds the whole entrance (or exit) takes, from the first unit
    /// starting to move to the last arriving. Above 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// How much of `duration` goes to starting the units one after
    /// another, from 0 to 1: at 0 they all move together for the whole
    /// `duration`; at 1 each appears at once, in turn (a typewriter).
    /// Each unit moves for `duration × (1 − stagger)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stagger: Option<f64>,
    /// Which unit moves first: `forward` (reading order, so right-to-left
    /// text starts from the right), `backward`, `center` (from the middle
    /// out) or `random`. `forward` for `in`, `backward` for `out`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    /// Which `random` order: the same number gives the same order on
    /// every render. 0 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// How each unit moves over its time, as between two keyframes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<Ease>,
    /// The opacity a unit comes from (and goes to on the way out), from 0
    /// to 1; 1 to keep it opaque.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// How far right and down from its place a unit comes from, in
    /// multiples of the text's `size`, each from -4 to 4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 2]>,
    /// The size a unit grows (or shrinks) from, as a multiple of its own,
    /// about its middle, from 0 to 4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Degrees clockwise a unit turns from, about its middle, from -360
    /// to 360.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f64>,
}

/// What of a text moves on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "TextUnit")]
pub enum Unit {
    Letter,
    #[default]
    Word,
    Line,
}

/// Which unit moves first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "TextOrder")]
pub enum Order {
    Forward,
    Backward,
    Center,
    Random,
}

/// An entrance or an exit with every field set: what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Moves {
    pub by: Unit,
    pub duration: f64,
    pub stagger: f64,
    /// `None`: forward for an entrance, backward for an exit.
    pub order: Option<Order>,
    pub seed: u64,
    pub ease: Ease,
    pub opacity: f64,
    pub offset: [f64; 2],
    pub scale: f64,
    pub rotation: f64,
}

/// Where a unit is and how it looks, apart from its place in the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitPose {
    /// From 0 to 1.
    pub opacity: f64,
    /// Right and down, in multiples of the text's size.
    pub offset: [f64; 2],
    pub scale: f64,
    /// Degrees clockwise.
    pub rotation: f64,
}

impl UnitPose {
    /// In its place, as it is without animation.
    pub const REST: UnitPose = UnitPose {
        opacity: 1.0,
        offset: [0.0, 0.0],
        scale: 1.0,
        rotation: 0.0,
    };
}

/// Where a text's animation is on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Every unit in its place: the text as it is without animation.
    Rest,
    /// Seconds into the entrance.
    In(f64),
    /// Seconds before the clip's last frame, in the exit.
    Out(f64),
    /// Elapsed seconds after the entrance and the edge envelope.
    Wave(f64, f64),
}

impl Reveal {
    /// Every field, from what it says and its preset's.
    pub fn moves(&self) -> Moves {
        match self {
            Reveal::Preset(preset) => preset.moves(),
            Reveal::Custom(motion) => {
                let base = motion.preset.unwrap_or(Preset::Fade).moves();
                Moves {
                    by: motion.by.unwrap_or(base.by),
                    duration: motion.duration.unwrap_or(base.duration),
                    stagger: motion.stagger.unwrap_or(base.stagger),
                    order: motion.order.or(base.order),
                    seed: motion.seed.unwrap_or(base.seed),
                    ease: motion.ease.unwrap_or(base.ease),
                    opacity: motion.opacity.unwrap_or(base.opacity),
                    offset: motion.offset.unwrap_or(base.offset),
                    scale: motion.scale.unwrap_or(base.scale),
                    rotation: motion.rotation.unwrap_or(base.rotation),
                }
            }
        }
    }

    /// The field that is out of range and why, if one is.
    pub fn problem(&self) -> Option<(&'static str, String)> {
        let moves = self.moves();
        if !(moves.duration > 0.0 && moves.duration <= 60.0) {
            return Some((
                "duration",
                format!(
                    "duration is {}, must be above 0 and at most 60 seconds",
                    moves.duration
                ),
            ));
        }
        let checks: [(&str, f64, std::ops::RangeInclusive<f64>); 5] = [
            ("stagger", moves.stagger, 0.0..=1.0),
            ("opacity", moves.opacity, 0.0..=1.0),
            ("scale", moves.scale, 0.0..=4.0),
            ("rotation", moves.rotation, -360.0..=360.0),
            (
                "offset",
                moves.offset[0].abs().max(moves.offset[1].abs()),
                0.0..=4.0,
            ),
        ];
        for (field, value, range) in checks {
            if !range.contains(&value) {
                let shown = match field {
                    "offset" => format!("{:?}", moves.offset),
                    _ => value.to_string(),
                };
                let limit = match field {
                    "offset" => "each from -4 to 4 (multiples of the size)".to_string(),
                    _ => format!("from {} to {}", range.start(), range.end()),
                };
                return Some((field, format!("{field} is {shown}, must be {limit}")));
            }
        }
        None
    }

    /// `rise`, or `custom by letter 1.2s` and the like: how `describe`
    /// shows it.
    pub fn summary(&self) -> String {
        match self {
            Reveal::Preset(preset) => format!("{preset:?}").to_lowercase(),
            Reveal::Custom(_) => {
                let moves = self.moves();
                format!(
                    "{} by {} {}s",
                    match self {
                        Reveal::Custom(Motion {
                            preset: Some(preset),
                            ..
                        }) => format!("{preset:?}").to_lowercase(),
                        _ => "custom".into(),
                    },
                    format!("{:?}", moves.by).to_lowercase(),
                    moves.duration
                )
            }
        }
    }
}

impl Moves {
    /// The place in the order each of `count` units (in reading order)
    /// moves at: 0 first; units at the same place move together.
    pub fn places(&self, count: usize, exit: bool) -> Vec<usize> {
        let order = self.order.unwrap_or(match exit {
            false => Order::Forward,
            true => Order::Backward,
        });
        match order {
            Order::Forward => (0..count).collect(),
            Order::Backward => (0..count).rev().collect(),
            Order::Center => {
                let middle = (count as f64 - 1.0) / 2.0;
                (0..count)
                    .map(|index| (index as f64 - middle).abs().floor() as usize)
                    .collect()
            }
            Order::Random => {
                // Splitmix64: the same seed shuffles the same way everywhere.
                let mut state = self.seed;
                let mut next = || {
                    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
                    let mut z = state;
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                    z ^ (z >> 31)
                };
                let mut turns: Vec<usize> = (0..count).collect();
                for index in (1..count).rev() {
                    turns.swap(index, (next() % (index as u64 + 1)) as usize);
                }
                let mut places = vec![0; count];
                for (place, &unit) in turns.iter().enumerate() {
                    places[unit] = place;
                }
                places
            }
        }
    }

    /// How a unit at `place` of an order whose last is `last` looks
    /// `seconds` into the entrance.
    pub fn pose(&self, place: usize, last: usize, seconds: f64) -> UnitPose {
        let each = self.duration * (1.0 - self.stagger);
        let step = match last {
            0 => 0.0,
            _ => self.stagger * self.duration / last as f64,
        };
        let since = seconds - place as f64 * step;
        let progress = match each > 1e-9 {
            true => since / each,
            false if since >= -1e-9 => 1.0,
            false => 0.0,
        };
        if progress >= 1.0 - 1e-9 {
            return UnitPose::REST;
        }
        let eased = match progress <= 0.0 {
            true => 0.0,
            false => self.ease.apply(progress),
        };
        let toward = |from: f64, to: f64| from + (to - from) * eased;
        UnitPose {
            opacity: toward(self.opacity, 1.0).clamp(0.0, 1.0),
            offset: self.offset.map(|from| toward(from, 0.0)),
            scale: toward(self.scale, 1.0),
            rotation: toward(self.rotation, 0.0),
        }
    }
}

impl TextAnimate {
    /// Where it is `local` seconds into its clip, `before_end` seconds
    /// before the clip's last frame. The entrance wins where the two
    /// overlap.
    pub fn phase(&self, local: f64, before_end: f64) -> Phase {
        if let Some(enter) = &self.enter
            && local < enter.moves().duration - 1e-9
        {
            return Phase::In(local.max(0.0));
        }
        if let Some(out) = &self.out
            && before_end < out.moves().duration - 1e-9
        {
            return Phase::Out(before_end.max(0.0));
        }
        if let Some(w) = &self.wave {
            let (enter, out) = self.durations();
            let elapsed = (local - enter).max(0.);
            let ramp = (w.period * 0.25).min(0.15);
            let mut gain = 1_f64;
            if self.enter.is_some() {
                gain = gain.min(elapsed / ramp);
            }
            if self.out.is_some() {
                gain = gain.min((before_end - out).max(0.) / ramp);
            }
            return Phase::Wave(elapsed, gain);
        }
        Phase::Rest
    }

    /// Unit grouping and maximum displacement for sprite allocation.
    pub fn moves_for(&self, phase: Phase) -> Option<Moves> {
        match phase {
            Phase::Rest => None,
            Phase::In(_) => self.enter.as_ref().map(Reveal::moves),
            Phase::Out(_) => self.out.as_ref().map(Reveal::moves),
            Phase::Wave(..) => {
                let w = self.wave.as_ref()?;
                Some(Moves {
                    by: w.by,
                    offset: w.offset,
                    rotation: w.rotation,
                    scale: 1. + w.scale,
                    ease: Ease::Curve(Curve::Linear),
                    ..Preset::Fade.moves()
                })
            }
        }
    }

    /// How each of `count` units of the entrance or the exit `phase` is
    /// in, by reading order, with what they are: `None` at rest.
    pub fn poses(
        &self,
        phase: Phase,
        count: impl Fn(Unit) -> usize,
    ) -> Option<(Unit, Vec<UnitPose>)> {
        let (reveal, seconds, exit) = match phase {
            Phase::Rest => return None,
            Phase::Wave(t, gain) => {
                let w = self.wave.as_ref()?;
                let poses = (0..count(w.by))
                    .map(|i| {
                        let s = gain
                            * (std::f64::consts::TAU * (t - i as f64 * w.delay) / w.period).sin();
                        UnitPose {
                            offset: w.offset.map(|v| v * s),
                            rotation: w.rotation * s,
                            scale: 1. + w.scale * s,
                            opacity: 1.,
                        }
                    })
                    .collect();
                return Some((w.by, poses));
            }
            Phase::In(seconds) => (self.enter.as_ref()?, seconds, false),
            Phase::Out(seconds) => (self.out.as_ref()?, seconds, true),
        };
        let moves = reveal.moves();
        let count = count(moves.by);
        let places = moves.places(count, exit);
        let last = places.iter().copied().max().unwrap_or(0);
        let poses = places
            .iter()
            // Leaving first is arriving last, played backward.
            .map(|&place| match exit {
                false => moves.pose(place, last, seconds),
                true => moves.pose(last - place, last, seconds),
            })
            .collect();
        Some((moves.by, poses))
    }

    /// Seconds the entrance and the exit take.
    pub fn durations(&self) -> (f64, f64) {
        let of = |reveal: &Option<Reveal>| reveal.as_ref().map_or(0.0, |r| r.moves().duration);
        (of(&self.enter), of(&self.out))
    }

    /// Whether anything moves at all.
    pub fn moves_anything(&self) -> bool {
        self.enter.is_some() || self.out.is_some() || self.wave.is_some()
    }

    /// What it does, for render cache keys: every field of each, so a
    /// preset and the same written out share their pieces.
    pub fn key(&self) -> String {
        format!(
            "{}in {:?} out {:?}{}",
            if self.cursor { "cursor " } else { "" },
            self.enter.as_ref().map(Reveal::moves),
            self.out.as_ref().map(Reveal::moves),
            self.wave
                .as_ref()
                .map_or_else(String::new, |w| format!(" wave {w:?}"))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn animate(json: &str) -> TextAnimate {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn presets_expand_and_objects_start_from_them() {
        let rise = animate(r#"{"in": "rise"}"#);
        let written = animate(
            r#"{"in": {"by": "word", "duration": 0.8, "stagger": 0.5, "ease": "out_cubic", "opacity": 0, "offset": [0, 0.5]}}"#,
        );
        assert_eq!(rise.key(), written.key());
        let lines = animate(r#"{"in": {"preset": "rise", "by": "line"}}"#);
        assert_eq!(lines.enter.as_ref().unwrap().moves().by, Unit::Line);
        assert_eq!(lines.enter.as_ref().unwrap().moves().offset, [0.0, 0.5]);
        // Written back as read.
        for json in [
            r#"{"in":"typewriter","out":"fade"}"#,
            r#"{"in":{"preset":"pop","by":"letter"}}"#,
        ] {
            assert_eq!(serde_json::to_string(&animate(json)).unwrap(), json);
        }
        let wrong = serde_json::from_str::<TextAnimate>(r#"{"in": "spin"}"#).unwrap_err();
        assert!(wrong.to_string().contains("unknown variant"), "{wrong}");
        assert!(serde_json::from_str::<TextAnimate>(r#"{"in": 3}"#).is_err());
        assert!(
            serde_json::from_str::<TextAnimate>(r#"{"in": {"by": "letter", "speed": 2}}"#).is_err()
        );
    }

    #[test]
    fn units_arrive_in_turn_and_rest_when_done() {
        let typewriter = animate(r#"{"in": "typewriter", "out": "typewriter"}"#);
        let shown = |phase| {
            let (by, poses) = typewriter.poses(phase, |_| 5).unwrap();
            assert_eq!(by, Unit::Letter);
            poses.iter().map(|p| p.opacity == 1.0).collect::<Vec<_>>()
        };
        // Five letters over one second: one every quarter.
        assert_eq!(shown(Phase::In(0.0)), [true, false, false, false, false]);
        assert_eq!(shown(Phase::In(0.5)), [true, true, true, false, false]);
        assert_eq!(shown(Phase::In(0.99)), [true, true, true, true, false]);
        assert_eq!(typewriter.phase(1.0, 5.0), Phase::Rest);
        // The exit is the entrance backward: the last letter leaves first.
        assert_eq!(shown(Phase::Out(0.5)), [true, true, true, false, false]);
        assert_eq!(typewriter.phase(5.0, 0.25), Phase::Out(0.25));

        // Moving units ease toward their place and are there at the end.
        let rise = animate(r#"{"in": {"preset": "rise", "stagger": 0, "ease": "linear"}}"#);
        let (_, poses) = rise.poses(Phase::In(0.4), |_| 2).unwrap();
        assert_eq!(poses[0], poses[1]);
        assert!((poses[0].offset[1] - 0.25).abs() < 1e-9 && (poses[0].opacity - 0.5).abs() < 1e-9);
        assert_eq!(rise.phase(0.8, 9.0), Phase::Rest);

        // Orders.
        let moves = Preset::Fade.moves();
        assert_eq!(moves.places(4, false), [0, 1, 2, 3]);
        assert_eq!(moves.places(4, true), [3, 2, 1, 0]);
        let center = Moves {
            order: Some(Order::Center),
            ..moves.clone()
        };
        assert_eq!(center.places(5, false), [2, 1, 0, 1, 2]);
        assert_eq!(center.places(4, false), [1, 0, 0, 1]);
        let random = |seed| Moves {
            order: Some(Order::Random),
            seed,
            ..moves.clone()
        };
        let shuffled = random(7).places(8, false);
        assert_eq!(shuffled, random(7).places(8, false));
        assert_ne!(shuffled, random(8).places(8, false));
        let mut sorted = shuffled.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..8).collect::<Vec<_>>());
    }
}
