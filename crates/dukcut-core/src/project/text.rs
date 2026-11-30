//! Text clips, word timings and karaoke.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::number::{Number, PLACEHOLDER};
use super::reveal::TextAnimate;
use super::{Animated, Color, black, is_black, is_default, is_white, is_zero, white};

/// Text drawn on the canvas, centered on the clip's `position`. The
/// fields as they apply: the clip's own, or where the clip leaves one out
/// and its `style` sets it, the style's (merged when the project is
/// resolved). Read and written as [`TextRepr`], which tells a field left
/// out from one set to its default value.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "TextRepr", into = "TextRepr")]
pub struct Text {
    /// Id of one of the project's `styles`, whose fields apply where this
    /// text does not set them.
    pub style: Option<String>,
    pub content: String,
    pub size: f64,
    pub color: Animated<Color>,
    pub font: Option<String>,
    pub align: Align,
    pub max_width: f64,
    pub background: Option<Color>,
    pub background_opacity: f64,
    pub outline: f64,
    pub outline_color: Color,
    pub highlight: Option<String>,
    pub highlight_color: Color,
    pub line_height: Option<f64>,
    pub words: Vec<Word>,
    pub karaoke: Option<Karaoke>,
    /// A number written where `content` says `{#}`, as it is on each frame.
    pub number: Option<Number>,
    /// Extra space between letters, as a fraction of `size`.
    pub letter_spacing: f64,
    /// A shadow under the letters and their outline.
    pub shadow: Option<TextShadow>,
    /// How digits are spaced; see [`Text::tabular`] when `None`.
    pub digits: Option<Digits>,
    /// How its letters, words or lines come in and go out.
    pub animate: Option<Box<TextAnimate>>,
    /// Which of the fields with a default value ([`own`]) the text was
    /// written with, so that a style does not take their place. Those that
    /// are an `Option` are the text's own when they are `Some`.
    pub(crate) own: u16,
}

/// The bits of [`Text::own`].
pub(crate) mod own {
    pub const SIZE: u16 = 1;
    pub const COLOR: u16 = 1 << 1;
    pub const ALIGN: u16 = 1 << 2;
    pub const MAX_WIDTH: u16 = 1 << 3;
    pub const BACKGROUND_OPACITY: u16 = 1 << 4;
    pub const OUTLINE: u16 = 1 << 5;
    pub const OUTLINE_COLOR: u16 = 1 << 6;
    pub const HIGHLIGHT_COLOR: u16 = 1 << 7;
    pub const LETTER_SPACING: u16 = 1 << 8;
    pub const SHADOW: u16 = 1 << 9;
}

/// Text drawn on the canvas, centered on the clip's `position`. With
/// `style`, the fields of that style apply wherever the text leaves them
/// out (or sets them to `null`); a field set here wins, `karaoke` whole.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Text")]
pub struct TextRepr {
    /// Id of one of the project's `styles`: its fields apply wherever this
    /// text leaves them out. A field set here wins over the style's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    style: Option<String>,
    /// The words to show. Line breaks are kept; long lines wrap. May be
    /// left out when `words` is given: the words are then shown one after
    /// the other, separated by a space (a line break after a word whose
    /// text ends with one).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    content: String,
    /// Letter height as a fraction of the canvas height. 0.06 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<f64>,
    /// Can be animated. White by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<Animated<Color>>,
    /// A family with a weight and style (`"Inter Bold"`, `"Inter 600
    /// Italic"`), found among the project's fonts then the installed ones,
    /// or a .ttf or .otf file, relative to the project file. A system sans-serif font when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    align: Option<Align>,
    /// Widest a line may be before wrapping, as a fraction of the canvas
    /// width. 0.9 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_width: Option<f64>,
    /// Color of a box drawn behind the text, for legibility over footage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<Color>,
    /// How opaque that box is, from 0 to 1. 0.6 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background_opacity: Option<f64>,
    /// Width of a contour around the letters, as a fraction of the letter
    /// height: `0.15` is a thick one. None when 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outline: Option<f64>,
    /// Black by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outline_color: Option<Color>,
    /// A part of `content` drawn in `highlight_color`, such as the key word
    /// of a title. Matched exactly, at its first occurrence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    highlight: Option<String>,
    /// `#ffd400` by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    highlight_color: Option<Color>,
    /// Distance from one line to the next as a multiple of `size`, like CSS
    /// `line-height`. The font's own spacing when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line_height: Option<f64>,
    /// Extra space between letters, as a fraction of `size`: `0.05` adds
    /// 5% of the letter height after each letter, a negative value
    /// tightens. Not inside a letter and its marks or an emoji, not after
    /// the last letter of a line, and not between the joined letters of
    /// Arabic and other cursive scripts. Ligatures are turned off while it
    /// is not 0. 0 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    letter_spacing: Option<f64>,
    /// A shadow under the letters and their outline: `true` (or `{}`) for
    /// a soft drop shadow, an object to set its look, `false` for none
    /// (over a style's). With `offset` `[0, 0]` it is a glow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shadow: Option<ShadowSetting>,
    /// `tabular` gives every digit 0-9 the same width, so a counting
    /// number or a timer does not jitter; `proportional` keeps the font's
    /// own widths. Tabular when the text has a `number`, proportional
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digits: Option<Digits>,
    /// How its letters, words or lines come in at the start of the clip
    /// and go out at its end, one after another: `{"in": "typewriter"}`,
    /// `{"in": "rise", "out": "fade"}`, or objects with their fields. The
    /// text is laid out once and each unit moves from its own place. `{}`
    /// turns off a style's. Cannot be used with `words` or `number`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    animate: Option<TextAnimate>,
    /// Parts of the text with a style of their own (font, color, size,
    /// box) and, for captions, the time each is said. Each word is found
    /// in `content` after the one before it, so they come in the order of
    /// the text; parts of `content` between them keep the text's own
    /// style. The text is still laid out as one paragraph. With times, every
    /// word must have both `start` and `end`, and `karaoke` styles them as
    /// they are said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    words: Vec<Word>,
    /// Styles the words by when they are said: the one being said, those
    /// already said and those still to come. Needs `words` with times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    karaoke: Option<Karaoke>,
    /// A number, fixed or animated, written into `content` where it says
    /// `{#}` (only there: other braces are shown as they are), as it is
    /// on each frame: a counter, a percentage, a countdown or a timer.
    /// `content` may be left out to show the number alone. A word of
    /// `words` may hold the whole `{#}` to style the number; not with
    /// words that have times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<Number>,
}

impl From<TextRepr> for Text {
    fn from(repr: TextRepr) -> Self {
        let mut mine = 0;
        let mut take = |bit: u16, set: bool| {
            if set {
                mine |= bit;
            }
        };
        take(own::SIZE, repr.size.is_some());
        take(own::COLOR, repr.color.is_some());
        take(own::ALIGN, repr.align.is_some());
        take(own::MAX_WIDTH, repr.max_width.is_some());
        take(own::BACKGROUND_OPACITY, repr.background_opacity.is_some());
        take(own::OUTLINE, repr.outline.is_some());
        take(own::OUTLINE_COLOR, repr.outline_color.is_some());
        take(own::HIGHLIGHT_COLOR, repr.highlight_color.is_some());
        take(own::LETTER_SPACING, repr.letter_spacing.is_some());
        take(own::SHADOW, repr.shadow.is_some());
        Text {
            style: repr.style,
            content: repr.content,
            size: repr.size.unwrap_or_else(default_text_size),
            color: repr.color.unwrap_or_else(white),
            font: repr.font,
            align: repr.align.unwrap_or_default(),
            max_width: repr.max_width.unwrap_or_else(default_max_width),
            background: repr.background,
            background_opacity: repr
                .background_opacity
                .unwrap_or_else(default_background_opacity),
            outline: repr.outline.unwrap_or(0.0),
            outline_color: repr.outline_color.unwrap_or_else(black),
            highlight: repr.highlight,
            highlight_color: repr.highlight_color.unwrap_or_else(yellow),
            line_height: repr.line_height,
            words: repr.words,
            karaoke: repr.karaoke,
            number: repr.number,
            letter_spacing: repr.letter_spacing.unwrap_or(0.0),
            shadow: repr.shadow.and_then(ShadowSetting::shadow),
            digits: repr.digits,
            animate: repr.animate.map(Box::new),
            own: mine,
        }
    }
}

impl From<Text> for TextRepr {
    /// A field is written when it is not its default, or when the text was
    /// written with it: a default set on purpose stays, as it wins over a
    /// style.
    fn from(text: Text) -> Self {
        let kept = |bit: u16, default: bool| text.own & bit != 0 || !default;
        TextRepr {
            size: kept(own::SIZE, is_default_text_size(&text.size)).then_some(text.size),
            color: kept(own::COLOR, is_white(&text.color)).then(|| text.color.clone()),
            align: kept(own::ALIGN, is_default(&text.align)).then_some(text.align),
            max_width: kept(own::MAX_WIDTH, is_default_max_width(&text.max_width))
                .then_some(text.max_width),
            background_opacity: kept(
                own::BACKGROUND_OPACITY,
                is_default_background_opacity(&text.background_opacity),
            )
            .then_some(text.background_opacity),
            outline: kept(own::OUTLINE, is_zero(&text.outline)).then_some(text.outline),
            outline_color: kept(own::OUTLINE_COLOR, is_black(&text.outline_color))
                .then_some(text.outline_color),
            highlight_color: kept(own::HIGHLIGHT_COLOR, is_yellow(&text.highlight_color))
                .then_some(text.highlight_color),
            letter_spacing: kept(own::LETTER_SPACING, is_zero(&text.letter_spacing))
                .then_some(text.letter_spacing),
            shadow: kept(own::SHADOW, text.shadow.is_none())
                .then(|| ShadowSetting::from(text.shadow)),
            digits: text.digits,
            animate: text.animate.map(|animate| *animate),
            style: text.style,
            content: text.content,
            font: text.font,
            background: text.background,
            highlight: text.highlight,
            line_height: text.line_height,
            words: text.words,
            karaoke: text.karaoke,
            number: text.number,
        }
    }
}

impl JsonSchema for Text {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Text".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        TextRepr::json_schema(generator)
    }
}

impl Default for Text {
    /// Empty text with every field at its default.
    fn default() -> Self {
        TextRepr::default().into()
    }
}

/// A look for text clips, defined once in the project's `styles` and used
/// by `text.style`: any of the fields of `text` that say how it looks
/// rather than what it says. A clip's text takes those it does not set
/// itself; `karaoke` is taken whole, and only by clips whose words have
/// times.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    /// Letter height as a fraction of the canvas height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// Can be animated: keyframe times are seconds of each clip that uses
    /// the style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Animated<Color>>,
    /// A family with a weight and style (`"Inter Bold"`, `"Inter 600
    /// Italic"`), found among the project's fonts then the installed ones,
    /// or a .ttf or .otf file, relative to the project file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    /// Widest a line may be before wrapping, as a fraction of the canvas width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f64>,
    /// Color of a box drawn behind the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// How opaque that box is, from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_opacity: Option<f64>,
    /// Width of a contour around the letters, as a fraction of the letter height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_color: Option<Color>,
    /// Color of the part of a clip's text its `highlight` names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_color: Option<Color>,
    /// Distance from one line to the next as a multiple of `size`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f64>,
    /// Extra space between letters, as a fraction of the letter height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter_spacing: Option<f64>,
    /// A shadow under the letters: `true` or an object; `false` for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ShadowSetting>,
    /// `tabular` or `proportional` digits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digits: Option<Digits>,
    /// How the letters, words or lines of its clips come in and go out.
    /// Taken whole by the clips with no `animate` of their own (`{}` on a
    /// clip turns it off) and without `words` or `number`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animate: Option<TextAnimate>,
    /// How a caption's words look as they are said. Taken whole by the
    /// clips whose words have times and that have no `karaoke` of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub karaoke: Option<Karaoke>,
}

impl Text {
    /// `style`'s fields where the text does not set them itself. Its
    /// `karaoke` only when the text has none and its words have times.
    pub fn apply_style(&mut self, style: &TextStyle) {
        fn take<T: Clone>(own: u16, bit: u16, field: &mut T, value: &Option<T>) {
            if let Some(value) = value.as_ref().filter(|_| own & bit == 0) {
                *field = value.clone();
            }
        }
        fn fill<T: Clone>(field: &mut Option<T>, value: &Option<T>) {
            if field.is_none() {
                field.clone_from(value);
            }
        }
        let mine = self.own;
        take(mine, own::SIZE, &mut self.size, &style.size);
        take(mine, own::COLOR, &mut self.color, &style.color);
        take(mine, own::ALIGN, &mut self.align, &style.align);
        take(mine, own::MAX_WIDTH, &mut self.max_width, &style.max_width);
        take(
            mine,
            own::BACKGROUND_OPACITY,
            &mut self.background_opacity,
            &style.background_opacity,
        );
        take(mine, own::OUTLINE, &mut self.outline, &style.outline);
        take(
            mine,
            own::OUTLINE_COLOR,
            &mut self.outline_color,
            &style.outline_color,
        );
        take(
            mine,
            own::HIGHLIGHT_COLOR,
            &mut self.highlight_color,
            &style.highlight_color,
        );
        take(
            mine,
            own::LETTER_SPACING,
            &mut self.letter_spacing,
            &style.letter_spacing,
        );
        take(
            mine,
            own::SHADOW,
            &mut self.shadow,
            &style.shadow.clone().map(ShadowSetting::shadow),
        );
        fill(&mut self.digits, &style.digits);
        fill(&mut self.font, &style.font);
        fill(&mut self.background, &style.background);
        fill(&mut self.line_height, &style.line_height);
        if self.is_timed() {
            fill(&mut self.karaoke, &style.karaoke);
        }
        if self.words.is_empty() && self.number.is_none() && self.animate.is_none() {
            self.animate = style.animate.clone().map(Box::new);
        }
    }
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
        if let Some(number) = &self.number {
            out.field("number", number);
        }
        // Only when they change how it looks, so other text keeps its keys.
        if self.letter_spacing != 0.0 {
            out.field("letter_spacing", &self.letter_spacing);
        }
        if let Some(shadow) = &self.shadow {
            out.field("shadow", shadow);
        }
        if self.tabular() {
            out.field("digits", &Digits::Tabular);
        }
        if let Some(animate) = &self.animate {
            out.field("animate", animate);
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

    /// The text as drawn `seconds` into its clip: [`Text::shown`] with its
    /// number, as it is then, where it says `{#}`.
    pub fn shown_at(&self, seconds: f64) -> std::borrow::Cow<'_, str> {
        match &self.number {
            Some(number) => self.with_number(&number.at(seconds)).into(),
            None => self.shown(),
        }
    }

    /// The text as drawn with its number written `number`: `content`
    /// with `{#}` replaced, or the number alone when there is no content.
    pub fn with_number(&self, number: &str) -> String {
        match self.content.is_empty() {
            true => number.to_string(),
            false => self.content.replace(PLACEHOLDER, number),
        }
    }

    /// What the text may be drawn as over its clip, among which is the
    /// widest it gets: the text itself without a number.
    pub fn widest(&self) -> Vec<String> {
        match &self.number {
            Some(number) => number
                .widest()
                .iter()
                .map(|written| self.with_number(written))
                .collect(),
            None => vec![self.shown().into_owned()],
        }
    }

    /// Its animation, when it moves anything.
    pub fn animation(&self) -> Option<&TextAnimate> {
        self.animate
            .as_deref()
            .filter(|animate| animate.moves_anything())
    }

    /// The same text without `animate`: how it looks when every unit is
    /// in its place.
    pub fn at_rest(&self) -> Text {
        Text {
            animate: None,
            ..self.clone()
        }
    }

    /// The same text without its number, as it looks apart from what it
    /// shows of it (its digits spaced as they are with the number).
    pub fn without_number(&self) -> Text {
        Text {
            number: None,
            digits: Some(match self.tabular() {
                true => Digits::Tabular,
                false => Digits::Proportional,
            }),
            ..self.clone()
        }
    }

    /// Whether its digits all have the same width: as `digits` says, or
    /// when it does not say, when the text has a number.
    pub fn tabular(&self) -> bool {
        match self.digits {
            Some(digits) => digits == Digits::Tabular,
            None => self.number.is_some(),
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

    /// Moves the times of its number's keys and of its words by `seconds`.
    pub(super) fn shift_keys(&mut self, seconds: f64) {
        if let Some(number) = &mut self.number {
            number.shift(seconds);
        }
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
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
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
    /// Its own font, named like the text's `font`: a family with a weight
    /// and style (`"Inter Black"`, `"DejaVu Serif Italic"`), or a font
    /// file relative to the project file. The text's font when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

/// Written like the derived one, with `font` only when set, so the words
/// of text written before it describe themselves as they always have
/// (render cache keys are made of them).
impl std::fmt::Debug for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Word");
        out.field("text", &self.text)
            .field("start", &self.start)
            .field("end", &self.end)
            .field("color", &self.color)
            .field("size", &self.size)
            .field("background", &self.background);
        if let Some(font) = &self.font {
            out.field("font", font);
        }
        out.finish()
    }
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

/// A shadow under a text's letters and their outline, not under its
/// `background` box. Its measures are fractions of the text's `size`, like
/// `outline`, so it can be part of a style. (A clip's own `shadow` is cast
/// by its whole picture, box included, in fractions of the canvas.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextShadow {
    /// Black by default.
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub color: Color,
    /// From 0 to 1. 0.6 by default.
    #[serde(
        default = "default_text_shadow_opacity",
        skip_serializing_if = "is_default_text_shadow_opacity"
    )]
    pub opacity: f64,
    /// How far right and down it falls, as fractions of the letter height
    /// (rounded to whole pixels), each from -1 to 1. `[0.05, 0.05]` by
    /// default; `[0, 0]` makes a glow.
    #[serde(
        default = "default_text_shadow_offset",
        skip_serializing_if = "is_default_text_shadow_offset"
    )]
    pub offset: [f64; 2],
    /// How far its edge fades out, as a fraction of the letter height,
    /// from 0 (a hard edge) to 1. 0.1 by default.
    #[serde(
        default = "default_text_shadow_blur",
        skip_serializing_if = "is_default_text_shadow_blur"
    )]
    pub blur: f64,
}

impl Default for TextShadow {
    fn default() -> Self {
        TextShadow {
            color: black(),
            opacity: default_text_shadow_opacity(),
            offset: default_text_shadow_offset(),
            blur: default_text_shadow_blur(),
        }
    }
}

fn default_text_shadow_opacity() -> f64 {
    0.6
}

fn is_default_text_shadow_opacity(value: &f64) -> bool {
    *value == default_text_shadow_opacity()
}

fn default_text_shadow_offset() -> [f64; 2] {
    [0.05, 0.05]
}

fn is_default_text_shadow_offset(value: &[f64; 2]) -> bool {
    *value == default_text_shadow_offset()
}

fn default_text_shadow_blur() -> f64 {
    0.1
}

fn is_default_text_shadow_blur(value: &f64) -> bool {
    *value == default_text_shadow_blur()
}

/// A text's `shadow` as written: `true` for the default one, `false` for
/// none, or its fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ShadowSetting {
    /// `true`: a soft drop shadow; `false`: none.
    On(bool),
    Shadow(TextShadow),
}

impl ShadowSetting {
    /// The shadow it stands for, if any.
    pub fn shadow(self) -> Option<TextShadow> {
        match self {
            ShadowSetting::On(true) => Some(TextShadow::default()),
            ShadowSetting::On(false) => None,
            ShadowSetting::Shadow(shadow) => Some(shadow),
        }
    }
}

impl From<Option<TextShadow>> for ShadowSetting {
    fn from(shadow: Option<TextShadow>) -> Self {
        match shadow {
            None => ShadowSetting::On(false),
            Some(shadow) if shadow == TextShadow::default() => ShadowSetting::On(true),
            Some(shadow) => ShadowSetting::Shadow(shadow),
        }
    }
}

/// How a text's digits are spaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Digits {
    /// The font's own widths: a 1 narrower than an 8 in most fonts.
    Proportional,
    /// Every digit 0-9 as wide as the widest, so numbers do not jitter as
    /// they change.
    Tabular,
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

#[cfg(test)]
mod typography_tests {
    use super::*;

    fn text(json: &str) -> Text {
        serde_json::from_str(json).unwrap()
    }

    fn written(text: &Text) -> String {
        serde_json::to_string(text).unwrap()
    }

    #[test]
    fn spacing_shadow_and_digits_are_written_back_and_styles_give_them() {
        // Written as they were read; `true` stays `true`, `false` stays.
        for json in [
            r#"{"content":"a","letter_spacing":0.05,"shadow":true,"digits":"tabular"}"#,
            r#"{"content":"a","shadow":false}"#,
            r##"{"content":"a","shadow":{"color":"#ff0000","offset":[0.0,0.0],"blur":0.3}}"##,
            r#"{"content":"a","letter_spacing":0.0}"#,
        ] {
            assert_eq!(written(&text(json)), json);
        }
        assert_eq!(
            text(r#"{"shadow": {}}"#).shadow,
            Some(TextShadow::default())
        );

        let style: TextStyle =
            serde_json::from_str(r#"{"letter_spacing": 0.1, "shadow": true, "digits": "tabular"}"#)
                .unwrap();
        let styled = |json: &str| {
            let mut text = text(json);
            text.apply_style(&style);
            text
        };
        let all = styled(r#"{"content": "1"}"#);
        assert_eq!(all.letter_spacing, 0.1);
        assert_eq!(all.shadow, Some(TextShadow::default()));
        assert!(all.tabular());
        // A clip clears what it sets, even to the default.
        let own = styled(
            r#"{"content": "1", "letter_spacing": 0, "shadow": false, "digits": "proportional"}"#,
        );
        assert_eq!((own.letter_spacing, own.shadow.clone()), (0.0, None));
        assert!(!own.tabular());

        // Tabular by default with a number only, and it says so in its key.
        assert!(!text(r#"{"content": "12"}"#).tabular());
        let counter = text(r#"{"content": "{#}", "number": {"value": 1}}"#);
        assert!(counter.tabular());
        assert!(format!("{:?}", counter.without_number()).contains("digits: Tabular"));
        assert!(!format!("{:?}", text(r#"{"content": "12"}"#)).contains("digits"));
    }
}
