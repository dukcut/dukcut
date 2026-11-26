//! The rhythm of a sound, as data: its tempo, beats, bars and onsets,
//! in seconds of the media file. `dukcut-engine` finds them; this module
//! places them on a timeline where a clip plays the file.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::project::{Animated, Clip, Project};

/// What the engine found in one media file's sound. Times are seconds of
/// the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rhythm {
    /// Seconds of sound analyzed.
    pub duration: f64,
    /// Beats per minute: the median pace of the beats. `None` when there
    /// is no steady pulse (silence, speech, ambient or rubato music).
    pub tempo: Option<f64>,
    /// How clearly the sound repeats at that tempo, `0` to `1`: around
    /// `0.5` and up for music with a clear pulse, under `0.2` for none.
    pub confidence: f64,
    /// Slowest and fastest local tempo when it changes along the file by
    /// more than a few percent.
    pub tempo_range: Option<[f64; 2]>,
    /// Beats in a bar when bars could be told apart (a stronger beat
    /// every 3 or 4); `None` when they could not.
    pub meter: Option<u32>,
    pub beats: Vec<Beat>,
    pub onsets: Vec<Onset>,
}

/// One beat, in seconds of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Beat {
    pub time: f64,
    /// How strong the sound's attack is there, `0` to `1` (the strongest
    /// onset of the file is `1`).
    pub strength: f64,
    /// With bars: the bar it is in, from `1` at the first downbeat (`0`
    /// for beats before it), and its place in that bar from `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
}

impl Beat {
    /// The first beat of a bar.
    pub fn downbeat(&self) -> bool {
        self.position == Some(1)
    }
}

/// One onset: where a sound starts (a hit, a note, a clap).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Onset {
    pub time: f64,
    /// `0` to `1`, the strongest onset of the file being `1`.
    pub strength: f64,
    /// Much stronger than the onsets around it: a hit, a drop, an accent.
    pub accent: bool,
}

/// Which moments of a rhythm an edit uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// Every beat.
    #[default]
    Beats,
    /// The first beat of each bar (only when bars were told apart).
    Bars,
    /// Onsets where the music gets much louder: drops, new sections.
    Accents,
    /// Every onset: each hit, note or clap.
    Onsets,
}

impl Pick {
    pub fn name(self) -> &'static str {
        match self {
            Pick::Beats => "beats",
            Pick::Bars => "bars",
            Pick::Accents => "accents",
            Pick::Onsets => "onsets",
        }
    }

    /// The marker id prefix for this kind: `beat`, `bar`, `accent`, `onset`.
    pub fn prefix(self) -> &'static str {
        match self {
            Pick::Beats => "beat",
            Pick::Bars => "bar",
            Pick::Accents => "accent",
            Pick::Onsets => "onset",
        }
    }
}

/// A beat or onset of a clip's sound where the clip plays it.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Placed {
    /// Seconds on the clip's timeline (the project's, or the
    /// composition's the clip is in).
    pub time: f64,
    /// Seconds of the media file.
    pub source: f64,
    /// Its number in the file, from 1: the beat's among the beats, the
    /// bar's for a bar, the onset's among onsets (or accents).
    pub number: u32,
    pub strength: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub accent: bool,
}

/// The timeline seconds at which `clip` plays second `source` of its
/// media, when it plays it (a freeze frame plays none). Like a clip's
/// marker: through its `in`, `speed`, ramp and direction.
pub fn shown(clip: &Clip, source: f64) -> Option<f64> {
    if clip.speed == Animated::Fixed(0.0) {
        return None;
    }
    let offset = clip.seconds_showing(source);
    (offset >= -EPSILON && offset < clip.duration - EPSILON)
        .then(|| tidy(clip.start + offset.max(0.0)))
}

const EPSILON: f64 = 1e-9;

fn tidy(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

/// The moments of `rhythm` that `pick` names, every `every`th of them
/// (counted in the file, so the same ones whatever the clip shows: beats
/// 1, 5, 9 … for 4), where `clip` plays them, in timeline order.
pub fn place(clip: &Clip, rhythm: &Rhythm, pick: Pick, every: u32) -> Vec<Placed> {
    let every = every.max(1);
    let mut out: Vec<Placed> = match pick {
        Pick::Beats | Pick::Bars => rhythm
            .beats
            .iter()
            .enumerate()
            .filter(|(_, beat)| pick == Pick::Beats || beat.downbeat())
            .filter_map(|(index, beat)| {
                let number = match pick {
                    Pick::Bars => beat.bar.unwrap_or(0),
                    _ => index as u32 + 1,
                };
                (number.max(1) - 1)
                    .is_multiple_of(every)
                    .then_some((number, beat))
            })
            .filter_map(|(number, beat)| {
                Some(Placed {
                    time: shown(clip, beat.time)?,
                    source: beat.time,
                    number,
                    strength: beat.strength,
                    bar: beat.bar,
                    position: beat.position,
                    accent: false,
                })
            })
            .collect(),
        Pick::Accents | Pick::Onsets => rhythm
            .onsets
            .iter()
            .filter(|onset| pick == Pick::Onsets || onset.accent)
            .enumerate()
            .filter(|(index, _)| (*index as u32).is_multiple_of(every))
            .filter_map(|(index, onset)| {
                Some(Placed {
                    time: shown(clip, onset.time)?,
                    source: onset.time,
                    number: index as u32 + 1,
                    strength: onset.strength,
                    bar: None,
                    position: None,
                    accent: onset.accent,
                })
            })
            .collect(),
    };
    out.sort_by(|a, b| a.time.total_cmp(&b.time));
    out
}

/// Why `pick` finds nothing to place in `rhythm` at all, when that is so.
pub fn missing(rhythm: &Rhythm, pick: Pick) -> Option<String> {
    match pick {
        Pick::Beats | Pick::Bars if rhythm.tempo.is_none() => Some(format!(
            "no steady pulse was found (confidence {:.2}), so there are no beats; onsets and accents are still there",
            rhythm.confidence
        )),
        Pick::Bars if rhythm.meter.is_none() => Some(
            "the bars could not be told apart (no beat in every 4 or 3 is clearly stronger); use beats with every 4"
                .into(),
        ),
        Pick::Accents if !rhythm.onsets.iter().any(|o| o.accent) => {
            Some("no accents were found: the sound never gets much louder".into())
        }
        Pick::Onsets if rhythm.onsets.is_empty() => Some("no onsets were found: it is silent".into()),
        _ => None,
    }
}

/// The clip named `id` anywhere in the project, with the composition it
/// is in (`None` for the project's own tracks).
pub fn find_clip<'a>(project: &'a Project, id: &str) -> Option<(Option<&'a str>, &'a Clip)> {
    let own = project.tracks.iter().map(|track| (None, track));
    let nested = project.compositions.iter().flat_map(|(name, c)| {
        c.tracks
            .iter()
            .map(move |track| (Some(name.as_str()), track))
    });
    own.chain(nested).find_map(|(scope, track)| {
        track
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .map(|clip| (scope, clip))
    })
}
