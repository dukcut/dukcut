//! Text clips, word timings and karaoke.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Animated, Color, black, is_black, is_default, is_white, is_zero, white};

/// Text drawn on the canvas, centered on the clip's `position`.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// The words to show. Line breaks are kept; long lines wrap. May be
    /// left out when `words` is given: the words are then shown one after
    /// the other, separated by a space (a line break after a word whose
    /// text ends with one).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    /// Letter height as a fraction of the canvas height.
    #[serde(
        default = "default_text_size",
        skip_serializing_if = "is_default_text_size"
    )]
    pub size: f64,
    /// Can be animated.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: Animated<Color>,
    /// A .ttf or .otf file, relative to the project file. A system sans-serif font when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub align: Align,
    /// Widest a line may be before wrapping, as a fraction of the canvas width.
    #[serde(
        default = "default_max_width",
        skip_serializing_if = "is_default_max_width"
    )]
    pub max_width: f64,
    /// Color of a box drawn behind the text, for legibility over footage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// How opaque that box is, from 0 to 1.
    #[serde(
        default = "default_background_opacity",
        skip_serializing_if = "is_default_background_opacity"
    )]
    pub background_opacity: f64,
    /// Width of a contour around the letters, as a fraction of the letter
    /// height: `0.15` is a thick one. None when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub outline: f64,
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub outline_color: Color,
    /// A part of `content` drawn in `highlight_color`, such as the key word
    /// of a title. Matched exactly, at its first occurrence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    #[serde(default = "yellow", skip_serializing_if = "is_yellow")]
    pub highlight_color: Color,
    /// Distance from one line to the next as a multiple of `size`, like CSS
    /// `line-height`. The font's own spacing when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f64>,
    /// Parts of the text with a style of their own and, for captions, the
    /// time each is said. Each word is found in `content` after the one
    /// before it, so they come in the order of the text; parts of
    /// `content` between them keep the text's own style. With times, every
    /// word must have both `start` and `end`, and `karaoke` styles them as
    /// they are said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
    /// Styles the words by when they are said: the one being said, those
    /// already said and those still to come. Needs `words` with times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub karaoke: Option<Karaoke>,
}

/// Written like the derived one, with `words` and `karaoke` only when set,
/// so text without them describes itself as it always has (render cache
/// keys are made of it).
impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Text");
        out.field("content", &self.content)
            .field("size", &self.size)
            .field("color", &self.color)
            .field("font", &self.font)
            .field("align", &self.align)
            .field("max_width", &self.max_width)
            .field("background", &self.background)
            .field("background_opacity", &self.background_opacity)
            .field("outline", &self.outline)
            .field("outline_color", &self.outline_color)
            .field("highlight", &self.highlight)
            .field("highlight_color", &self.highlight_color)
            .field("line_height", &self.line_height);
        if !self.words.is_empty() {
            out.field("words", &self.words);
        }
        if let Some(karaoke) = &self.karaoke {
            out.field("karaoke", karaoke);
        }
        out.finish()
    }
}

impl Text {
    /// Whether its words say when they are said.
    pub fn is_timed(&self) -> bool {
        self.words.iter().any(|word| word.start.is_some())
    }

    /// The text as drawn: `content`, or the words one after the other.
    pub fn shown(&self) -> std::borrow::Cow<'_, str> {
        match self.content.is_empty() && !self.words.is_empty() {
            true => joined(&self.words).into(),
            false => self.content.as_str().into(),
        }
    }

    /// Where each word is in [`Text::shown`], in order, or the index of the
    /// first word that is not there.
    pub fn word_ranges(&self) -> Result<Vec<std::ops::Range<usize>>, usize> {
        let shown = self.shown();
        let mut ranges = Vec::with_capacity(self.words.len());
        let mut from = 0;
        for (index, word) in self.words.iter().enumerate() {
            let wanted = word.text.trim();
            if wanted.is_empty() {
                return Err(index);
            }
            let at = shown[from..].find(wanted).ok_or(index)? + from;
            ranges.push(at..at + wanted.len());
            from = at + wanted.len();
        }
        Ok(ranges)
    }

    /// The part of the text each timed word stands for: from where it
    /// begins up to where the next begins, so punctuation and spaces after
    /// a word go with it; the first also takes anything before it.
    pub fn word_owners(&self) -> Vec<std::ops::Range<usize>> {
        let Ok(ranges) = self.word_ranges() else {
            return Vec::new();
        };
        let length = self.shown().len();
        (0..ranges.len())
            .map(|index| {
                let start = if index == 0 { 0 } else { ranges[index].start };
                let end = ranges.get(index + 1).map_or(length, |next| next.start);
                start..end
            })
            .collect()
    }

    /// After an edit made the clip `duration` seconds long, with the word
    /// times already moved: keeps the timed words whose middle is inside
    /// the clip (a word cut through goes with the part that has more of
    /// it), and cuts `content` to what they stand for. `false` when the
    /// text had timed words and none are left.
    pub fn keep_words_within(&mut self, duration: f64) -> bool {
        if !self.is_timed() {
            return true;
        }
        let inside = |word: &Word| {
            let middle = (word.start.unwrap_or(0.0) + word.end.unwrap_or(0.0)) / 2.0;
            (0.0..duration).contains(&middle)
        };
        let kept: Vec<usize> = (0..self.words.len())
            .filter(|&index| inside(&self.words[index]))
            .collect();
        if kept.len() == self.words.len() {
            return true;
        }
        if kept.is_empty() {
            return false;
        }
        if !self.content.is_empty() {
            let owners = self.word_owners();
            if let (Some(first), Some(last)) = (
                kept.first().and_then(|&i| owners.get(i)),
                kept.last().and_then(|&i| owners.get(i)),
            ) {
                // Not the part before the first word unless it is kept.
                let start = match kept[0] {
                    0 => first.start,
                    index => self.word_ranges().map_or(first.start, |r| r[index].start),
                };
                self.content = self.content[start..last.end].trim().to_string();
            }
        }
        let words = std::mem::take(&mut self.words);
        self.words = words
            .into_iter()
            .enumerate()
            .filter(|(index, _)| kept.contains(index))
            .map(|(_, word)| word)
            .collect();
        true
    }

    /// The same text with the times of its words left out: what it looks
    /// like, apart from how far its words have got.
    pub fn without_times(&self) -> Text {
        let mut text = self.clone();
        for word in &mut text.words {
            (word.start, word.end) = (None, None);
        }
        text
    }

    pub(super) fn shift_words(&mut self, seconds: f64) {
        let moved = |time: &mut Option<f64>| {
            if let Some(time) = time {
                *time = ((*time + seconds) * 1e6).round() / 1e6;
            }
        };
        for word in &mut self.words {
            moved(&mut word.start);
            moved(&mut word.end);
        }
    }
}

/// The words one after the other: a space between two, or a line break
/// when the first ends with one.
pub fn joined(words: &[Word]) -> String {
    let mut out = String::new();
    for word in words {
        let text = word.text.trim();
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push(' ');
        }
        out.push_str(text);
        if word.text.trim_start().ends_with('\n') {
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// A part of a text clip's words: one word of a caption with the time it
/// is said, or any part with a style of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Word {
    /// As it is written in `content`, matched exactly. A text that ends
    /// with a line break (`"world\n"`) ends its line when `content` is
    /// left out.
    pub text: String,
    /// Seconds from the start of the clip when it begins to be said, like
    /// the time of a keyframe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    /// Seconds from the start of the clip when it has been said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// Its letters' color instead of the text's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Its letter height as a multiple of the text's `size`.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub size: f64,
    /// Color of a rounded box behind just this part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
}

/// How a caption's words look as they are said. `{}` draws the word being
/// said in yellow and the others in the text's color.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Karaoke {
    /// Letters of the word being said, over any color of its own.
    #[serde(default = "yellow", skip_serializing_if = "is_yellow")]
    pub active_color: Color,
    /// Color of a rounded box behind the word being said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_background: Option<Color>,
    /// Size of the word being said, as a multiple of its own, from 0.5 to
    /// 2. It grows about its middle without moving the other words.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub active_scale: f64,
    /// Letters of the words already said; the text's color when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken_color: Option<Color>,
    /// Letters of the words still to come; the text's color when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unspoken_color: Option<Color>,
    /// Opacity of the words still to come, from 0 (hidden: the line builds
    /// up word by word) to 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub unspoken_opacity: f64,
    /// How each word comes in when it starts to be said: `pop` grows it
    /// from half its size with a little overshoot, `fade` fades it in.
    /// Words with an entrance are hidden until then.
    #[serde(default, skip_serializing_if = "is_default")]
    pub entrance: Entrance,
    /// Seconds the entrance takes.
    #[serde(
        default = "default_entrance_duration",
        skip_serializing_if = "is_default_entrance_duration"
    )]
    pub entrance_duration: f64,
}

impl Default for Karaoke {
    fn default() -> Self {
        Karaoke {
            active_color: yellow(),
            active_background: None,
            active_scale: 1.0,
            spoken_color: None,
            unspoken_color: None,
            unspoken_opacity: 1.0,
            entrance: Entrance::None,
            entrance_duration: default_entrance_duration(),
        }
    }
}

/// How a caption's word comes in when it starts to be said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Entrance {
    /// It is simply there.
    #[default]
    None,
    /// Grows from half its size, a little past its own and back.
    Pop,
    /// Fades in.
    Fade,
}

fn default_entrance_duration() -> f64 {
    0.15
}

fn is_default_entrance_duration(seconds: &f64) -> bool {
    *seconds == default_entrance_duration()
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn yellow() -> Color {
    Color([0xff, 0xd4, 0x00])
}

fn is_yellow(color: &Color) -> bool {
    *color == yellow()
}

fn default_text_size() -> f64 {
    0.06
}

fn is_default_text_size(size: &f64) -> bool {
    *size == default_text_size()
}

fn default_max_width() -> f64 {
    0.9
}

fn is_default_max_width(width: &f64) -> bool {
    *width == default_max_width()
}

fn default_background_opacity() -> f64 {
    0.6
}

fn is_default_background_opacity(opacity: &f64) -> bool {
    *opacity == default_background_opacity()
}

/// How lines of text line up with each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}
