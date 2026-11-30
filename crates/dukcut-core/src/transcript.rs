//! Transcripts: what is said in a media file, word by word, in the file's
//! own time. dukcut writes them with `dukcut transcribe` (from its own
//! speech recognition, or converted from another tool's output) and reads
//! them for the assets that name one.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::{srt, words};

/// The transcript format version this build reads and writes.
pub const VERSION: u32 = 1;

/// What is said in one media file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    /// Format version. Always 1.
    pub version: u32,
    /// The language spoken, as the tool that made the transcript names it
    /// (usually a code such as `en`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// What made the transcript, e.g. `whisper.cpp ggml-base.en.bin` or
    /// `imported from SRT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The people who speak, by the id segments name them with in
    /// `speaker`: a display name, and how captions show them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub speakers: BTreeMap<String, Speaker>,
    /// Stretches of speech, in the order they are said.
    pub segments: Vec<Segment>,
}

/// Someone who speaks in a transcript.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    /// How subtitles and `dukcut words --dialogue` name them; the id
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The color of their captions, `#rrggbb`, unless a style says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The project's text style their captions use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

/// A stretch of speech: a sentence or a subtitle's worth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// Seconds from the start of the media file.
    pub start: f64,
    pub end: f64,
    /// What is said, as one line.
    pub text: String,
    /// Who says it: an id of `speakers`, or any id when it has no entry
    /// there. Unknown when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// The speaker is a guess: two people may speak at once here, or the
    /// channels they were told apart by were too close.
    #[serde(default, skip_serializing_if = "is_false")]
    pub speaker_unsure: bool,
    /// Its words, in order. Their text joined with spaces is `text`.
    #[serde(default)]
    pub words: Vec<Word>,
}

/// One word, with the punctuation that follows it (`Americans,`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub text: String,
    /// Seconds from the start of the media file.
    pub start: f64,
    pub end: f64,
    /// How sure the recognizer was of the word, from 0 to 1, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probability: Option<f64>,
    /// The times are a guess, spread over the segment by the length of
    /// its words, because the source gave none for the word (a subtitle
    /// file, for one).
    #[serde(default, skip_serializing_if = "is_false")]
    pub estimated: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Transcript {
    /// Reads a transcript and checks it, or says what is wrong with it.
    pub fn parse(text: &str) -> Result<Transcript, String> {
        let transcript: Transcript = serde_json::from_str(text).map_err(|error| {
            match serde_json::from_str::<Value>(text) {
                Ok(_) => format!("not a dukcut transcript: {error}"),
                Err(_) => format!("not valid JSON: {error}"),
            }
        })?;
        match transcript.problems().into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(transcript),
        }
    }

    /// Everything wrong with it, each problem led by where it is.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.version != VERSION {
            problems.push(format!(
                "version {} is not supported; this dukcut reads version {VERSION}",
                self.version
            ));
        }
        let times = |at: &str, start: f64, end: f64, problems: &mut Vec<String>| {
            if !(start.is_finite() && end.is_finite()) || start < 0.0 {
                problems.push(format!("{at}: times must be 0 or more seconds"));
            } else if end < start {
                problems.push(format!("{at}: ends at {end} before it starts at {start}"));
            }
        };
        for (id, speaker) in &self.speakers {
            if id.trim().is_empty() {
                problems.push("speakers: an id is empty".into());
            }
            if let Some(color) = &speaker.color
                && crate::project::Color::try_from(color.clone()).is_err()
            {
                problems.push(format!(
                    "speakers/{id}/color: {color:?} is not a color like #ff3366"
                ));
            }
        }
        for (s, segment) in self.segments.iter().enumerate() {
            let at = format!("segments/{s}");
            times(&at, segment.start, segment.end, &mut problems);
            if segment
                .speaker
                .as_ref()
                .is_some_and(|id| id.trim().is_empty())
            {
                problems.push(format!("{at}/speaker: is empty"));
            }
            for (w, word) in segment.words.iter().enumerate() {
                let at = format!("{at}/words/{w}");
                times(&at, word.start, word.end, &mut problems);
                if word.text.trim().is_empty() {
                    problems.push(format!("{at}: text is empty"));
                }
                if let Some(p) = word.probability.filter(|p| !(0.0..=1.0).contains(p)) {
                    problems.push(format!("{at}: probability {p} is not between 0 and 1"));
                }
            }
        }
        problems
    }

    /// Every word, in the order said.
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.segments.iter().flat_map(|segment| &segment.words)
    }

    /// The transcript as a JSON file, pretty-printed.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a transcript serializes") + "\n"
    }

    /// Writes `rule.to` wherever `rule.from` is said, as `dukcut words
    /// --find` finds it (case and punctuation aside, words in a row, across
    /// segments too), and says what it replaced, in order. Matches do not
    /// overlap: the earlier one wins.
    ///
    /// The new words take the times of those they replace: one each when
    /// there are as many, the whole stretch for a single word, and a share
    /// of it as long as its text each otherwise, marked estimated. They
    /// have no probability: the recognizer did not give them. The
    /// punctuation around the old words stays around the new ones, unless
    /// `to` has its own. An empty `to` removes the words. New words go to
    /// the segment of the first word they replace; a segment left without
    /// words is removed.
    pub fn replace(&mut self, rule: &Replacement) -> Vec<Corrected> {
        let mut flat: Vec<(usize, Word)> = Vec::new();
        let had: Vec<bool> = self.segments.iter().map(|s| !s.words.is_empty()).collect();
        for (index, segment) in self.segments.iter_mut().enumerate() {
            flat.extend(
                std::mem::take(&mut segment.words)
                    .into_iter()
                    .map(|w| (index, w)),
            );
        }
        let texts: Vec<&str> = flat.iter().map(|(_, word)| word.text.as_str()).collect();
        let mut found: Vec<std::ops::Range<usize>> = Vec::new();
        for range in words::find_in(&texts, &rule.from) {
            if found.last().is_none_or(|last| range.start >= last.end) {
                found.push(range);
            }
        }
        let mut touched = vec![false; self.segments.len()];
        let mut made = Vec::new();
        let mut kept: Vec<(usize, Word)> = Vec::with_capacity(flat.len());
        let mut at = 0;
        for range in found {
            kept.extend(flat[at..range.start].iter().cloned());
            let old: Vec<&Word> = flat[range.clone()].iter().map(|(_, w)| w).collect();
            let segment = flat[range.start].0;
            flat[range.clone()]
                .iter()
                .for_each(|(s, _)| touched[*s] = true);
            let new = replacement(&old, &rule.to);
            made.push(Corrected {
                start: old[0].start,
                end: old[old.len() - 1].end,
                from: joined(old.iter().copied()),
                to: joined(new.iter()),
            });
            kept.extend(new.into_iter().map(|word| (segment, word)));
            at = range.end;
        }
        kept.extend(flat[at..].iter().cloned());
        for (index, word) in kept {
            self.segments[index].words.push(word);
        }
        let mut previous_end: Option<f64> = None;
        for (index, segment) in self.segments.iter_mut().enumerate() {
            if let (true, Some(first), Some(last)) =
                (touched[index], segment.words.first(), segment.words.last())
            {
                segment.text = joined(segment.words.iter());
                // It holds its words, and starts after the segment before
                // it, which may now hold words that were its own.
                segment.start = segment.start.min(first.start);
                if let Some(end) = previous_end {
                    segment.start = segment.start.max(end).min(first.start);
                }
                segment.end = segment.end.max(last.end);
            }
            previous_end = Some(segment.end);
        }
        let mut index = 0;
        self.segments.retain(|segment| {
            let emptied = had[index] && touched[index] && segment.words.is_empty();
            index += 1;
            !emptied
        });
        made
    }

    /// The words the recognizer was less sure of than `below` (a
    /// probability), in order, with a few words of context.
    pub fn unsure(&self, below: f64) -> Vec<Unsure> {
        let all: Vec<&Word> = self.words().collect();
        let around = |range: std::ops::Range<usize>| joined(all[range].iter().copied());
        all.iter()
            .enumerate()
            .filter(|(_, word)| word.probability.is_some_and(|p| p < below))
            .map(|(index, word)| Unsure {
                word: (*word).clone(),
                before: around(index.saturating_sub(CONTEXT)..index),
                after: around(index + 1..(index + 1 + CONTEXT).min(all.len())),
            })
            .collect()
    }
}

/// The text of words, joined with spaces, as a segment's `text` is.
fn joined<'a>(words: impl Iterator<Item = &'a Word>) -> String {
    words
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Words of context on each side of an unsure word.
const CONTEXT: usize = 3;

/// A word the recognizer was unsure of, with the words around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Unsure {
    pub word: Word,
    /// Up to three words said before it, and after it.
    pub before: String,
    pub after: String,
}

/// A correction of a transcript: words said in a row, as `dukcut words
/// --find` matches them, and the words to write instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pub from: String,
    /// Written as given; empty to remove the words.
    pub to: String,
}

impl Replacement {
    /// Reads `FROM=TO`, split at the first `=`.
    pub fn parse(rule: &str) -> Result<Replacement, String> {
        let Some((from, to)) = rule.split_once('=') else {
            return Err(format!("{rule:?} has no `=`: write FROM=TO"));
        };
        if words::phrase_words(from).is_empty() {
            return Err(format!("{rule:?}: FROM has no word to look for"));
        }
        Ok(Replacement {
            from: from.split_whitespace().collect::<Vec<_>>().join(" "),
            to: to.split_whitespace().collect::<Vec<_>>().join(" "),
        })
    }
}

/// One replacement made in a transcript.
#[derive(Clone, Debug, PartialEq)]
pub struct Corrected {
    /// Seconds in the media file, from the first old word's start to the
    /// last one's end.
    pub start: f64,
    pub end: f64,
    /// The old words and the new ones, joined with spaces; `to` is empty
    /// when they were removed.
    pub from: String,
    pub to: String,
}

/// The words that replace `old` (words in a row, starting and ending with
/// one that has a letter or digit): see [`Transcript::replace`].
fn replacement(old: &[&Word], to: &str) -> Vec<Word> {
    let mut texts: Vec<String> = to.split_whitespace().map(String::from).collect();
    let (Some(first), Some(last)) = (old.first(), old.last()) else {
        return Vec::new();
    };
    if texts.is_empty() {
        return Vec::new();
    }
    let lead: String = first
        .text
        .chars()
        .take_while(|c| !c.is_alphanumeric())
        .collect();
    let trail: String = {
        let mut trail: Vec<char> = last
            .text
            .chars()
            .rev()
            .take_while(|c| !c.is_alphanumeric())
            .collect();
        trail.reverse();
        trail.into_iter().collect()
    };
    if texts[0].starts_with(char::is_alphanumeric) {
        texts[0].insert_str(0, &lead);
    }
    let end = texts.len() - 1;
    if texts[end].ends_with(char::is_alphanumeric) {
        texts[end].push_str(&trail);
    }
    if texts.len() == old.len() {
        return texts
            .into_iter()
            .zip(old)
            .map(|(text, word)| Word {
                text,
                probability: None,
                ..(*word).clone()
            })
            .collect();
    }
    if let [text] = texts.as_slice() {
        return vec![Word {
            text: text.clone(),
            start: first.start,
            end: last.end,
            probability: None,
            estimated: old.iter().any(|word| word.estimated),
        }];
    }
    spread(first.start, last.end.max(first.start), &texts.join(" "))
}

/// The transcript formats dukcut converts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// dukcut's own.
    Dukcut,
    /// whisper.cpp's `whisper-cli -oj` or `-ojf` JSON.
    WhisperCpp,
    /// OpenAI Whisper JSON: the API's `verbose_json` or the `whisper`
    /// command's `--output_format json`, also faster-whisper and WhisperX.
    OpenAi,
    Srt,
    Vtt,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Dukcut => "dukcut transcript",
            Format::WhisperCpp => "whisper.cpp JSON",
            Format::OpenAi => "OpenAI Whisper JSON",
            Format::Srt => "SRT",
            Format::Vtt => "WebVTT",
        }
    }

    /// Tells the format from the file's extension and, for JSON, its fields.
    pub fn detect(file_name: &str, text: &str) -> Result<Format, String> {
        let lower = file_name.to_lowercase();
        if lower.ends_with(".srt") {
            return Ok(Format::Srt);
        }
        if lower.ends_with(".vtt") || text.trim_start_matches('\u{feff}').starts_with("WEBVTT") {
            return Ok(Format::Vtt);
        }
        let Ok(Value::Object(json)) = serde_json::from_str::<Value>(text) else {
            // Subtitles under another extension still have their arrows.
            if text.contains("-->") {
                return Ok(Format::Srt);
            }
            return Err("cannot tell the format: expected .srt, .vtt, or a JSON transcript".into());
        };
        if json.contains_key("transcription") {
            Ok(Format::WhisperCpp)
        } else if json.contains_key("version") && json.contains_key("segments") {
            Ok(Format::Dukcut)
        } else if json.contains_key("segments") || json.contains_key("words") {
            Ok(Format::OpenAi)
        } else {
            Err("a JSON file without \"transcription\" (whisper.cpp) or \"segments\" (OpenAI Whisper, dukcut)".into())
        }
    }
}

/// Converts another tool's transcript into dukcut's.
pub fn import(text: &str, format: Format) -> Result<Transcript, String> {
    let transcript = match format {
        Format::Dukcut => return Transcript::parse(text),
        Format::WhisperCpp => whisper_cpp(&json(text)?)?,
        Format::OpenAi => openai(&json(text)?)?,
        Format::Srt => subtitles(srt::parse(text)?, Format::Srt),
        Format::Vtt => subtitles(srt::parse_vtt(text)?, Format::Vtt),
    };
    match transcript.problems().into_iter().next() {
        Some(problem) => Err(problem),
        None => Ok(transcript),
    }
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("not valid JSON: {error}"))
}

/// Seconds rounded to the millisecond, which is finer than any tool gives.
fn ms(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// Whether `text` has no letter or digit, like `,` or ` -`.
fn is_punctuation(text: &str) -> bool {
    !text.chars().any(char::is_alphanumeric)
}

/// Words with times guessed for a stretch `start..end`: each gets a share
/// of it as long as its text.
pub fn spread(start: f64, end: f64, text: &str) -> Vec<Word> {
    let pieces: Vec<&str> = text.split_whitespace().collect();
    let weight = |piece: &str| piece.chars().count() as f64 + 1.0;
    let total: f64 = pieces.iter().map(|piece| weight(piece)).sum();
    let mut at = start;
    pieces
        .iter()
        .map(|piece| {
            let length = (end - start) * weight(piece) / total;
            let word = Word {
                text: piece.to_string(),
                start: ms(at),
                end: ms(at + length),
                probability: None,
                estimated: true,
            };
            at += length;
            word
        })
        .collect()
}

/// A segment's text: its words joined, or what the tool gave when it gave
/// no words.
fn segment(start: f64, end: f64, text: &str, words: Vec<Word>) -> Segment {
    let text = match words.is_empty() {
        true => text.split_whitespace().collect::<Vec<_>>().join(" "),
        false => words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    };
    Segment {
        start: ms(start),
        end: ms(end),
        text,
        speaker: None,
        speaker_unsure: false,
        words,
    }
}

/// Words for a segment that came without any: exact when it holds one
/// word (whisper.cpp with `-ml 1` makes one segment per word), spread over
/// it otherwise.
fn words_of_segment(start: f64, end: f64, text: &str) -> Vec<Word> {
    let mut words = spread(start, end, text);
    if let [word] = words.as_mut_slice() {
        word.estimated = false;
        (word.start, word.end) = (ms(start), ms(end));
    }
    words
}

/// Appends a word, or adds a piece of punctuation to the word before it
/// (keeping that word's times).
fn push_word(words: &mut Vec<Word>, word: Word) {
    match words.last_mut() {
        Some(last) if is_punctuation(&word.text) => last.text.push_str(&word.text),
        // Punctuation with no word before it to go with says nothing.
        None if is_punctuation(&word.text) => {}
        _ => words.push(word),
    }
}

/// A piece of a word as a speech recognizer gives it: whisper's tokens
/// start a word with a space, and the rest of a word follows without one.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub text: String,
    /// Seconds from the start of the media file.
    pub times: Option<(f64, f64)>,
    pub probability: Option<f64>,
}

/// Joins tokens (special ones left out) into the words of the segment
/// `start..end`. A word runs from its first piece's start to its last
/// piece's end; punctuation goes with the word before it, but not its
/// times, as a full stop is often stamped late; opening marks such as `¿`
/// start the word they belong to. Its probability is its pieces' mean.
/// Words with no timed piece share out the segment, marked as estimated.
pub fn words_from_tokens(tokens: &[Token], start: f64, end: f64) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let finish = |pieces: &mut Vec<&Token>, words: &mut Vec<Word>| {
        if pieces.is_empty() {
            return;
        }
        let text: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
        let timed: Vec<(f64, f64)> = pieces
            .iter()
            .filter(|piece| !is_punctuation(&piece.text))
            .filter_map(|piece| piece.times)
            .collect();
        let chances: Vec<f64> = pieces
            .iter()
            .filter_map(|piece| piece.probability)
            .collect();
        let (from, to, estimated) = match (timed.first(), timed.last()) {
            (Some(first), Some(last)) => (first.0, last.1, false),
            _ => (start, end, true),
        };
        push_word(
            words,
            Word {
                text: text.trim().to_string(),
                start: ms(from),
                end: ms(to.max(from)),
                probability: (!chances.is_empty()).then(|| {
                    let mean = chances.iter().sum::<f64>() / chances.len() as f64;
                    (mean.clamp(0.0, 1.0) * 1000.0).round() / 1000.0
                }),
                estimated,
            },
        );
        pieces.clear();
    };
    let mut pieces: Vec<&Token> = Vec::new();
    for token in tokens.iter().filter(|token| !token.text.is_empty()) {
        let punctuation = is_punctuation(&token.text);
        let opening = token
            .text
            .trim_start()
            .starts_with(['¿', '¡', '(', '[', '"', '“', '‘', '«']);
        if token.text.starts_with(' ') && (!punctuation || opening) {
            finish(&mut pieces, &mut words);
        }
        pieces.push(token);
    }
    finish(&mut pieces, &mut words);
    fill_gaps(&mut words, start, end);
    words
}

/// Gives each run of estimated words the time between the timed words
/// around it (or the segment's edges), shared out by their length.
fn fill_gaps(words: &mut [Word], start: f64, end: f64) {
    let mut index = 0;
    while index < words.len() {
        if !words[index].estimated {
            index += 1;
            continue;
        }
        let run = index
            ..(index..words.len())
                .find(|&i| !words[i].estimated)
                .unwrap_or(words.len());
        let from = index.checked_sub(1).map_or(start, |i| words[i].end);
        let to = words.get(run.end).map_or(end, |word| word.start).max(from);
        let line: Vec<&str> = words[run.clone()].iter().map(|w| w.text.as_str()).collect();
        let guesses = spread(from, to, &line.join(" "));
        for (word, guess) in words[run.clone()].iter_mut().zip(guesses) {
            (word.start, word.end) = (guess.start, guess.end);
        }
        index = run.end;
    }
}

/// whisper.cpp's JSON: `transcription` is a list of segments with
/// `offsets` in milliseconds; with `-ojf` each holds its `tokens`, pieces
/// of words that a leading space starts, among special tokens such as
/// `[_BEG_]` and `[_TT_150]`.
fn whisper_cpp(json: &Value) -> Result<Transcript, String> {
    let list = json["transcription"]
        .as_array()
        .ok_or("\"transcription\" is not a list")?;
    let offsets = |item: &Value| -> Option<(f64, f64)> {
        let from = item["offsets"]["from"].as_f64()?;
        let to = item["offsets"]["to"].as_f64()?;
        Some((from / 1000.0, to / 1000.0))
    };
    let mut segments = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let (start, end) = offsets(item).ok_or(format!("transcription {index} has no offsets"))?;
        let text = item["text"].as_str().unwrap_or_default();
        let words = match item["tokens"].as_array() {
            Some(tokens) => {
                let tokens: Vec<Token> = tokens
                    .iter()
                    .filter_map(|token| {
                        let text = token["text"].as_str()?;
                        let special = (text.starts_with("[_") && text.ends_with(']'))
                            || (text.starts_with("<|") && text.ends_with("|>"));
                        (!special).then(|| Token {
                            text: text.to_string(),
                            times: offsets(token),
                            probability: token["p"].as_f64(),
                        })
                    })
                    .collect();
                words_from_tokens(&tokens, start, end)
            }
            None => words_of_segment(start, end, text),
        };
        segments.push(segment(start, end, text, words));
    }
    merge_punctuation_segments(&mut segments);
    let language = json["result"]["language"]
        .as_str()
        .or(json["params"]["language"].as_str())
        .filter(|language| !language.is_empty() && *language != "auto");
    Ok(Transcript {
        version: VERSION,
        language: language.map(String::from),
        origin: Some(format!("imported from {}", Format::WhisperCpp.name())),
        speakers: BTreeMap::new(),
        segments,
    })
}

/// With one segment per word, punctuation can come as a segment of its
/// own; it belongs to the word before.
fn merge_punctuation_segments(segments: &mut Vec<Segment>) {
    let mut merged: Vec<Segment> = Vec::new();
    for segment in segments.drain(..) {
        match merged.last_mut() {
            Some(last) if is_punctuation(&segment.text) && !segment.text.is_empty() => {
                last.text.push_str(&segment.text);
                if let Some(word) = last.words.last_mut() {
                    word.text.push_str(&segment.text);
                }
            }
            _ if segment.text.is_empty() => {}
            _ => merged.push(segment),
        }
    }
    *segments = merged;
}

/// A word as another tool gives it: text, start and end when it has them,
/// and probability.
type Untimed = (String, Option<f64>, Option<f64>, Option<f64>);

/// OpenAI Whisper's JSON: `segments` with `start`, `end`, `text` and, with
/// word timestamps, `words` of `word`, `start`, `end` and `probability`
/// (`score` in WhisperX). The API's `verbose_json` puts `words` beside
/// `segments` instead.
fn openai(json: &Value) -> Result<Transcript, String> {
    let word = |value: &Value| -> Option<Untimed> {
        let text = value["word"].as_str().or(value["text"].as_str())?.trim();
        (!text.is_empty()).then(|| {
            (
                text.to_string(),
                value["start"].as_f64(),
                value["end"].as_f64(),
                value["probability"].as_f64().or(value["score"].as_f64()),
            )
        })
    };
    let loose: Vec<_> = json["words"]
        .as_array()
        .map(|words| words.iter().filter_map(word).collect())
        .unwrap_or_default();
    let mut segments = Vec::new();
    let listed = json["segments"].as_array().cloned().unwrap_or_default();
    for (index, item) in listed.iter().enumerate() {
        let (Some(start), Some(end)) = (item["start"].as_f64(), item["end"].as_f64()) else {
            return Err(format!("segment {index} has no start or end"));
        };
        let text = item["text"].as_str().unwrap_or_default();
        let own: Vec<_> = item["words"]
            .as_array()
            .map(|words| words.iter().filter_map(word).collect())
            .unwrap_or_default();
        // The API's words go to the segment their middle falls in.
        let own = match own.is_empty() {
            false => own,
            true => loose
                .iter()
                .filter(|(_, from, to, _)| {
                    let middle = (from.unwrap_or(start) + to.unwrap_or(start)) / 2.0;
                    let last = index + 1 == listed.len();
                    start <= middle && (middle < end || last)
                })
                .cloned()
                .collect(),
        };
        segments.push(segment(
            start,
            end,
            text,
            timed_words(own, start, end, text),
        ));
    }
    if listed.is_empty() && !loose.is_empty() {
        // Only words: one segment holding them all.
        let start = loose.iter().find_map(|w| w.1).unwrap_or(0.0);
        let end = loose.iter().rev().find_map(|w| w.2).unwrap_or(start);
        let words = timed_words(loose, start, end, "");
        segments.push(segment(start, end, "", words));
    }
    if segments.is_empty() {
        return Err("it has no segments and no words".into());
    }
    Ok(Transcript {
        version: VERSION,
        language: json["language"].as_str().map(String::from),
        origin: Some(format!("imported from {}", Format::OpenAi.name())),
        speakers: BTreeMap::new(),
        segments,
    })
}

/// Words from `(text, start, end, probability)`, those missing a time
/// placed between their neighbours (WhisperX leaves numbers untimed), or
/// spread over the segment when there are none at all.
fn timed_words(words: Vec<Untimed>, start: f64, end: f64, text: &str) -> Vec<Word> {
    if words.is_empty() {
        return words_of_segment(start, end, text);
    }
    let mut out: Vec<Word> = Vec::new();
    for (text, from, to, probability) in &words {
        let (from, to, estimated) = match (from, to) {
            (Some(from), Some(to)) => (*from, *to, false),
            _ => (start, start, true),
        };
        push_word(
            &mut out,
            Word {
                text: text.clone(),
                start: ms(from),
                end: ms(to.max(from)),
                probability: probability.map(|p| (p.clamp(0.0, 1.0) * 1000.0).round() / 1000.0),
                estimated,
            },
        );
    }
    fill_gaps(&mut out, start, end);
    out
}

/// Subtitles: one segment per cue, its words spread over it.
fn subtitles(cues: Vec<srt::Cue>, format: Format) -> Transcript {
    Transcript {
        version: VERSION,
        language: None,
        origin: Some(format!(
            "imported from {}; word times estimated",
            format.name()
        )),
        speakers: BTreeMap::new(),
        segments: cues
            .into_iter()
            .map(|cue| {
                let text = cue.text.split_whitespace().collect::<Vec<_>>().join(" ");
                Segment {
                    speaker: cue.speaker,
                    ..segment(cue.start, cue.end, &text, spread(cue.start, cue.end, &text))
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(transcript: &Transcript) -> Vec<(String, f64, f64, bool)> {
        transcript
            .words()
            .map(|word| (word.text.clone(), word.start, word.end, word.estimated))
            .collect()
    }

    /// The start of whisper.cpp's `whisper-cli -ojf` output for its
    /// `samples/jfk.wav`, as it writes it (tabs, `[_BEG_]` and timestamp
    /// tokens, offsets in milliseconds), cut down to a few tokens.
    const WHISPER_CPP: &str = r#"{
	"systeminfo": "AVX = 1 | AVX2 = 1 | AVX512 = 0 | FMA = 1 | NEON = 0 | ARM_FMA = 0 | F16C = 1 | FP16_VA = 0 | WASM_SIMD = 0 | BLAS = 0 | SSE3 = 1 | SSSE3 = 1 | VSX = 0 | COREML = 0 | OPENVINO = 0 | ",
	"model": {
		"type": "tiny",
		"multilingual": false,
		"vocab": 51864,
		"audio": {
			"ctx": 1500,
			"state": 384,
			"head": 6,
			"layer": 4
		},
		"text": {
			"ctx": 448,
			"state": 384,
			"head": 6,
			"layer": 4
		},
		"mels": 80,
		"ftype": 1
	},
	"params": {
		"model": "models/ggml-tiny.en.bin",
		"language": "en",
		"translate": false
	},
	"result": {
		"language": "en"
	},
	"transcription": [
		{
			"timestamps": {
				"from": "00:00:00,000",
				"to": "00:00:07,300"
			},
			"offsets": {
				"from": 0,
				"to": 7300
			},
			"text": " And so my fellow Americans, ask not",
			"tokens": [
				{
					"text": "[_BEG_]",
					"timestamps": {
						"from": "00:00:00,000",
						"to": "00:00:00,000"
					},
					"offsets": {
						"from": 0,
						"to": 0
					},
					"id": 50363,
					"p": 0.979319,
					"t_dtw": -1
				},
				{
					"text": " And",
					"timestamps": {
						"from": "00:00:00,320",
						"to": "00:00:00,370"
					},
					"offsets": {
						"from": 320,
						"to": 370
					},
					"id": 843,
					"p": 0.769981,
					"t_dtw": -1
				},
				{
					"text": " so",
					"timestamps": {
						"from": "00:00:00,370",
						"to": "00:00:00,530"
					},
					"offsets": {
						"from": 370,
						"to": 530
					},
					"id": 523,
					"p": 0.957425,
					"t_dtw": -1
				},
				{
					"text": " my",
					"timestamps": {
						"from": "00:00:00,530",
						"to": "00:00:00,690"
					},
					"offsets": {
						"from": 530,
						"to": 690
					},
					"id": 616,
					"p": 0.997959,
					"t_dtw": -1
				},
				{
					"text": " fellow",
					"timestamps": {
						"from": "00:00:00,690",
						"to": "00:00:01,110"
					},
					"offsets": {
						"from": 690,
						"to": 1110
					},
					"id": 5891,
					"p": 0.998672,
					"t_dtw": -1
				},
				{
					"text": " Americ",
					"timestamps": {
						"from": "00:00:01,110",
						"to": "00:00:01,600"
					},
					"offsets": {
						"from": 1110,
						"to": 1600
					},
					"id": 7437,
					"p": 0.8,
					"t_dtw": -1
				},
				{
					"text": "ans",
					"timestamps": {
						"from": "00:00:01,600",
						"to": "00:00:02,190"
					},
					"offsets": {
						"from": 1600,
						"to": 2190
					},
					"id": 504,
					"p": 0.9,
					"t_dtw": -1
				},
				{
					"text": ",",
					"timestamps": {
						"from": "00:00:02,190",
						"to": "00:00:03,000"
					},
					"offsets": {
						"from": 2190,
						"to": 3000
					},
					"id": 11,
					"p": 0.633171,
					"t_dtw": -1
				},
				{
					"text": " ask",
					"timestamps": {
						"from": "00:00:03,290",
						"to": "00:00:03,700"
					},
					"offsets": {
						"from": 3290,
						"to": 3700
					},
					"id": 1265,
					"p": 0.826836,
					"t_dtw": -1
				},
				{
					"text": " not",
					"timestamps": {
						"from": "00:00:03,860",
						"to": "00:00:04,400"
					},
					"offsets": {
						"from": 3860,
						"to": 4400
					},
					"id": 407,
					"p": 0.990295,
					"t_dtw": -1
				},
				{
					"text": "[_TT_365]",
					"timestamps": {
						"from": "00:00:07,300",
						"to": "00:00:07,300"
					},
					"offsets": {
						"from": 7300,
						"to": 7300
					},
					"id": 50728,
					"p": 0.0217,
					"t_dtw": -1
				}
			]
		}
	]
}
"#;

    #[test]
    fn whisper_cpp_tokens_are_merged_into_words() {
        assert_eq!(
            Format::detect("jfk.wav.json", WHISPER_CPP),
            Ok(Format::WhisperCpp)
        );
        let transcript = import(WHISPER_CPP, Format::WhisperCpp).unwrap();
        assert_eq!(transcript.language.as_deref(), Some("en"));
        let segment = &transcript.segments[0];
        assert_eq!(segment.text, "And so my fellow Americans, ask not");
        assert_eq!((segment.start, segment.end), (0.0, 7.3));
        let said = said(&transcript);
        assert_eq!(
            said,
            [
                ("And".into(), 0.32, 0.37, false),
                ("so".into(), 0.37, 0.53, false),
                ("my".into(), 0.53, 0.69, false),
                ("fellow".into(), 0.69, 1.11, false),
                // Two pieces, and the comma, which does not stretch it.
                ("Americans,".into(), 1.11, 2.19, false),
                ("ask".into(), 3.29, 3.7, false),
                ("not".into(), 3.86, 4.4, false),
            ]
        );
        // The mean of its pieces' and the comma's probabilities.
        let americans = transcript.words().nth(4).unwrap();
        assert_eq!(americans.probability, Some(0.778));
    }

    #[test]
    fn opening_marks_start_a_word_and_untimed_pieces_share_the_segment() {
        let token = |text: &str, times: Option<(f64, f64)>| Token {
            text: text.into(),
            times,
            probability: None,
        };
        let words = words_from_tokens(
            &[
                token(" Hola", Some((0.0, 0.4))),
                token(" ¿", None),
                token("Qu", Some((0.5, 0.6))),
                token("é", Some((0.6, 0.7))),
                token("?", Some((0.7, 1.5))),
                token(" ya", None),
            ],
            0.0,
            2.0,
        );
        let said: Vec<(&str, f64, f64, bool)> = words
            .iter()
            .map(|w| (w.text.as_str(), w.start, w.end, w.estimated))
            .collect();
        assert_eq!(
            said,
            [
                ("Hola", 0.0, 0.4, false),
                ("¿Qué?", 0.5, 0.7, false),
                ("ya", 0.7, 2.0, true)
            ]
        );
    }

    #[test]
    fn whisper_cpp_without_tokens_has_segments_or_one_word_each() {
        // `-oj`: segments only, so their words are estimated.
        let plain = r#"{"systeminfo": "", "params": {"model": "m", "language": "auto", "translate": false},
            "result": {"language": "es"},
            "transcription": [{"timestamps": {"from": "00:00:01,000", "to": "00:00:03,000"},
                "offsets": {"from": 1000, "to": 3000}, "text": " Hola a todos"}]}"#;
        let transcript = import(plain, Format::WhisperCpp).unwrap();
        assert_eq!(transcript.language.as_deref(), Some("es"));
        assert_eq!(
            said(&transcript),
            [
                ("Hola".into(), 1.0, 1.769, true),
                ("a".into(), 1.769, 2.077, true),
                ("todos".into(), 2.077, 3.0, true),
            ]
        );
        // `-oj -ml 1`: one segment per word, so the times are the word's,
        // and punctuation that comes alone joins the word before.
        let words = r#"{"transcription": [
            {"offsets": {"from": 320, "to": 370}, "text": " And"},
            {"offsets": {"from": 370, "to": 530}, "text": " so"},
            {"offsets": {"from": 530, "to": 540}, "text": "."}]}"#;
        let transcript = import(words, Format::WhisperCpp).unwrap();
        assert_eq!(
            said(&transcript),
            [
                ("And".into(), 0.32, 0.37, false),
                ("so.".into(), 0.37, 0.53, false)
            ]
        );
        assert_eq!(transcript.segments.len(), 2);
    }

    /// The `whisper` command's `--word_timestamps True --output_format json`.
    const OPENAI_CLI: &str = r#"{"text": " And so my fellow Americans, ask not what your country can do for you.", "segments": [{"id": 0, "seek": 0, "start": 0.0, "end": 4.4, "text": " And so my fellow Americans, ask not", "tokens": [50364, 400, 370, 452, 7177, 6280, 11, 1029, 406], "temperature": 0.0, "avg_logprob": -0.25, "compression_ratio": 1.2, "no_speech_prob": 0.01, "words": [{"word": " And", "start": 0.0, "end": 0.48, "probability": 0.7946}, {"word": " so", "start": 0.48, "end": 0.74, "probability": 0.9921}, {"word": " my", "start": 0.74, "end": 1.14, "probability": 0.9975}, {"word": " fellow", "start": 1.14, "end": 1.54, "probability": 0.9993}, {"word": " Americans,", "start": 1.54, "end": 2.12, "probability": 0.9354}, {"word": " ask", "start": 3.18, "end": 3.66, "probability": 0.9883}, {"word": " not", "start": 3.66, "end": 4.4, "probability": 0.9975}]}], "language": "en"}"#;

    /// The API's `verbose_json` with `timestamp_granularities[]=word` and
    /// `segment`: words beside the segments, without probabilities.
    const OPENAI_API: &str = r#"{"task": "transcribe", "language": "english", "duration": 11.0,
      "text": "And so my fellow Americans, ask not what your country can do for you.",
      "segments": [{"id": 0, "seek": 0, "start": 0.0, "end": 4.4, "text": " And so my fellow Americans, ask not", "tokens": [50364, 400], "temperature": 0.0, "avg_logprob": -0.25, "compression_ratio": 1.2, "no_speech_prob": 0.01},
                   {"id": 1, "seek": 0, "start": 5.4, "end": 7.9, "text": " what your country", "tokens": [50634], "temperature": 0.0, "avg_logprob": -0.2, "compression_ratio": 1.2, "no_speech_prob": 0.01}],
      "words": [{"word": "And", "start": 0.0, "end": 0.48}, {"word": "so", "start": 0.48, "end": 0.74},
                {"word": "ask", "start": 3.18, "end": 3.66}, {"word": "not", "start": 3.66, "end": 4.4},
                {"word": "what", "start": 5.4, "end": 5.9}, {"word": "your", "start": 5.9, "end": 6.2}, {"word": "country", "start": 6.2, "end": 7.9}]}"#;

    #[test]
    fn openai_words_inside_or_beside_segments() {
        assert_eq!(Format::detect("a.json", OPENAI_CLI), Ok(Format::OpenAi));
        let cli = import(OPENAI_CLI, Format::OpenAi).unwrap();
        assert_eq!(cli.language.as_deref(), Some("en"));
        assert_eq!(cli.segments[0].text, "And so my fellow Americans, ask not");
        let words: Vec<_> = cli.words().collect();
        assert_eq!(words.len(), 7);
        assert_eq!(
            (words[4].text.as_str(), words[4].start, words[4].end),
            ("Americans,", 1.54, 2.12)
        );
        assert_eq!(words[4].probability, Some(0.935));

        let api = import(OPENAI_API, Format::OpenAi).unwrap();
        assert_eq!(api.language.as_deref(), Some("english"));
        let texts = |segment: &Segment| -> Vec<String> {
            segment.words.iter().map(|w| w.text.clone()).collect()
        };
        assert_eq!(texts(&api.segments[0]), ["And", "so", "ask", "not"]);
        assert_eq!(texts(&api.segments[1]), ["what", "your", "country"]);
        assert!(api.words().all(|w| !w.estimated && w.probability.is_none()));
    }

    #[test]
    fn whisperx_words_without_times_go_between_their_neighbours() {
        let json = r#"{"segments": [{"start": 1.0, "end": 3.0, "text": " in 1990 we",
            "words": [{"word": "in", "start": 1.0, "end": 1.2, "score": 0.9}, {"word": "1990"},
                      {"word": "we", "start": 2.5, "end": 3.0, "score": 0.8}]}], "language": "en"}"#;
        let transcript = import(json, Format::OpenAi).unwrap();
        assert_eq!(
            said(&transcript),
            [
                ("in".into(), 1.0, 1.2, false),
                ("1990".into(), 1.2, 2.5, true),
                ("we".into(), 2.5, 3.0, false),
            ]
        );
    }

    #[test]
    fn subtitles_have_their_words_spread_by_length() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nHi <i>there</i>\n\n2\n00:00:03,000 --> 00:00:04,000\nBye\n";
        assert_eq!(Format::detect("talk.srt", srt), Ok(Format::Srt));
        let transcript = import(srt, Format::Srt).unwrap();
        assert!(transcript.origin.unwrap().contains("estimated"));
        // "Hi" weighs 3, "there" 6.
        assert_eq!(
            said(&import(srt, Format::Srt).unwrap()),
            [
                ("Hi".into(), 1.0, 1.333, true),
                ("there".into(), 1.333, 2.0, true),
                ("Bye".into(), 3.0, 4.0, true),
            ]
        );
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nHello\n";
        assert_eq!(Format::detect("x.txt", vtt), Ok(Format::Vtt));
        assert_eq!(
            said(&import(vtt, Format::Vtt).unwrap()),
            [("Hello".into(), 1.0, 2.0, true)]
        );
    }

    #[test]
    fn a_dukcut_transcript_round_trips_and_is_checked() {
        let transcript = import(OPENAI_CLI, Format::OpenAi).unwrap();
        let text = transcript.to_json();
        assert_eq!(Format::detect("t.json", &text), Ok(Format::Dukcut));
        assert_eq!(Transcript::parse(&text).unwrap(), transcript);
        assert_eq!(import(&text, Format::Dukcut).unwrap(), transcript);

        let bad = r#"{"version": 1, "segments": [{"start": 2, "end": 1, "text": "x", "words": [{"text": " ", "start": 0, "end": 1, "probability": 2}]}]}"#;
        let problems = serde_json::from_str::<Transcript>(bad).unwrap().problems();
        assert_eq!(
            problems,
            [
                "segments/0: ends at 1 before it starts at 2",
                "segments/0/words/0: text is empty",
                "segments/0/words/0: probability 2 is not between 0 and 1",
            ]
        );
        assert!(
            Transcript::parse(r#"{"version": 2, "segments": []}"#)
                .unwrap_err()
                .contains("version 2")
        );
        assert!(
            Transcript::parse(r#"{"version": 1, "segments": [], "voices": []}"#)
                .unwrap_err()
                .starts_with("not a dukcut transcript")
        );
        assert!(
            Transcript::parse("{")
                .unwrap_err()
                .starts_with("not valid JSON")
        );
    }

    /// A transcript of segments, each a list of `(text, start, end)`, every
    /// word with probability 0.4.
    fn spoken(segments: &[&[(&str, f64, f64)]]) -> Transcript {
        Transcript {
            version: VERSION,
            language: None,
            origin: None,
            speakers: BTreeMap::new(),
            segments: segments
                .iter()
                .map(|words| {
                    let words: Vec<Word> = words
                        .iter()
                        .map(|(text, start, end)| Word {
                            text: text.to_string(),
                            start: *start,
                            end: *end,
                            probability: Some(0.4),
                            estimated: false,
                        })
                        .collect();
                    segment(words[0].start, words[words.len() - 1].end, "", words)
                })
                .collect(),
        }
    }

    fn corrected(transcript: &mut Transcript, rule: &str) -> Vec<(String, String)> {
        let made = transcript.replace(&Replacement::parse(rule).unwrap());
        assert!(transcript.problems().is_empty());
        made.into_iter().map(|c| (c.from, c.to)).collect()
    }

    fn texts(transcript: &Transcript) -> Vec<&str> {
        transcript
            .segments
            .iter()
            .map(|s| s.text.as_str())
            .collect()
    }

    const TALK: &[(&str, f64, f64)] = &[
        ("Hola", 0.0, 0.4),
        ("de", 0.5, 0.6),
        ("Grefg,", 0.6, 1.0),
        ("qué", 1.1, 1.3),
        ("maljugada.", 2.0, 3.0),
    ];

    #[test]
    fn as_many_words_keep_their_own_times() {
        let mut transcript = spoken(&[TALK]);
        let made = corrected(&mut transcript, "hola de=Hello the");
        assert_eq!(made, [("Hola de".into(), "Hello the".into())]);
        assert_eq!(
            said(&transcript)[..2],
            [
                ("Hello".into(), 0.0, 0.4, false),
                ("the".into(), 0.5, 0.6, false)
            ]
        );
        // The recognizer did not give the new words.
        assert_eq!(transcript.segments[0].words[0].probability, None);
        assert_eq!(transcript.segments[0].words[2].probability, Some(0.4));
        assert_eq!(texts(&transcript), ["Hello the Grefg, qué maljugada."]);
    }

    #[test]
    fn a_merge_spans_the_words_and_keeps_their_punctuation() {
        let mut transcript = spoken(&[TALK]);
        // Case and punctuation do not matter in FROM, as in `words --find`.
        let made = corrected(&mut transcript, "DE, grefg=TheGrefg");
        assert_eq!(made, [("de Grefg,".into(), "TheGrefg,".into())]);
        assert_eq!(said(&transcript)[1], ("TheGrefg,".into(), 0.5, 1.0, false));
        assert_eq!(texts(&transcript), ["Hola TheGrefg, qué maljugada."]);
        // Punctuation of its own in TO wins.
        let mut transcript = spoken(&[TALK]);
        corrected(&mut transcript, "de grefg=TheGrefg!");
        assert_eq!(transcript.segments[0].words[1].text, "TheGrefg!");
        // And opening marks stay in front.
        let mut transcript = spoken(&[&[("¿que?", 0.0, 0.5)]]);
        corrected(&mut transcript, "que=Qué");
        assert_eq!(texts(&transcript), ["¿Qué?"]);
    }

    #[test]
    fn a_split_shares_the_time_by_length_and_is_estimated() {
        let mut transcript = spoken(&[TALK]);
        let made = corrected(&mut transcript, "maljugada=mala jugada");
        assert_eq!(made, [("maljugada.".into(), "mala jugada.".into())]);
        // "mala" weighs 5 and "jugada." 8, of 13, over 2–3 s.
        assert_eq!(
            said(&transcript)[4..],
            [
                ("mala".into(), 2.0, 2.385, true),
                ("jugada.".into(), 2.385, 3.0, true)
            ]
        );
        assert_eq!(texts(&transcript), ["Hola de Grefg, qué mala jugada."]);
    }

    #[test]
    fn an_empty_replacement_removes_every_match() {
        let mut transcript = spoken(&[
            &[("So,", 0.0, 0.2), ("um,", 0.3, 0.5), ("the", 0.6, 0.7)],
            &[("Um", 2.0, 2.2), ("yes.", 2.3, 2.5)],
        ]);
        let made = corrected(&mut transcript, "um=");
        assert_eq!(made, [("um,".into(), "".into()), ("Um".into(), "".into())]);
        assert_eq!(texts(&transcript), ["So, the", "yes."]);
        // A segment left without words goes.
        let mut transcript = spoken(&[&[("Um", 0.0, 0.2)], &[("yes.", 1.0, 1.2)]]);
        corrected(&mut transcript, "um=");
        assert_eq!(texts(&transcript), ["yes."]);
    }

    #[test]
    fn rules_apply_in_order_and_nothing_found_changes_nothing() {
        let mut transcript = spoken(&[TALK]);
        assert!(corrected(&mut transcript, "adiós=bye").is_empty());
        assert_eq!(transcript, spoken(&[TALK]));
        corrected(&mut transcript, "de grefg=TheGrefg");
        // The second rule reads what the first wrote.
        let made = corrected(&mut transcript, "thegrefg qué=TheGrefg, ¿qué");
        assert_eq!(made, [("TheGrefg, qué".into(), "TheGrefg, ¿qué".into())]);
        assert_eq!(texts(&transcript), ["Hola TheGrefg, ¿qué maljugada."]);
        // Matches do not overlap.
        let mut transcript = spoken(&[&[("na", 0.0, 0.1), ("na", 0.2, 0.3), ("na", 0.4, 0.5)]]);
        assert_eq!(corrected(&mut transcript, "na na=x").len(), 1);
        assert_eq!(texts(&transcript), ["x na"]);
    }

    #[test]
    fn a_match_across_segments_joins_the_first() {
        let mut transcript = spoken(&[
            &[("Hola", 0.0, 0.4), ("de", 0.5, 0.6)],
            &[("Grefg,", 0.6, 1.0), ("qué", 1.1, 1.3)],
        ]);
        corrected(&mut transcript, "de grefg=TheGrefg");
        assert_eq!(texts(&transcript), ["Hola TheGrefg,", "qué"]);
        let [first, second] = &transcript.segments[..] else {
            panic!()
        };
        assert_eq!((first.start, first.end), (0.0, 1.0));
        assert_eq!((second.start, second.end), (1.0, 1.3));
    }

    #[test]
    fn a_rule_needs_an_equals_sign_and_words_to_find() {
        assert_eq!(
            Replacement::parse(" maljugada = mala  jugada "),
            Ok(Replacement {
                from: "maljugada".into(),
                to: "mala jugada".into()
            })
        );
        assert_eq!(Replacement::parse("um=").unwrap().to, "");
        assert_eq!(Replacement::parse("a=b=c").unwrap().to, "b=c");
        assert!(
            Replacement::parse("maljugada")
                .unwrap_err()
                .contains("no `=`")
        );
        assert!(Replacement::parse("=x").unwrap_err().contains("FROM"));
        assert!(Replacement::parse(" , =x").unwrap_err().contains("FROM"));
    }

    #[test]
    fn unsure_words_come_with_their_context() {
        let mut transcript = spoken(&[TALK]);
        transcript.segments[0].words[0].probability = Some(0.9);
        transcript.segments[0].words[3].probability = None;
        let unsure = transcript.unsure(0.5);
        let listed: Vec<(&str, &str, &str)> = unsure
            .iter()
            .map(|u| (u.before.as_str(), u.word.text.as_str(), u.after.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("Hola", "de", "Grefg, qué maljugada."),
                ("Hola de", "Grefg,", "qué maljugada."),
                ("de Grefg, qué", "maljugada.", ""),
            ]
        );
        assert!(transcript.unsure(0.4).is_empty());
    }
}
