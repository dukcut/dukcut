//! Subtitles as a JSON file of cues with stable ids, for a round trip
//! through a translator (an agent, a person or a service): `dukcut
//! subtitles --export cues.json` writes one, the translator rewrites each
//! cue's `text` and nothing else, and [`check`] says whether what came back
//! is safe to use before `dukcut subtitles PROJECT cues.es.json` adds it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::srt::Cue;

/// A file of cues.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CueFile {
    /// The language the text is in, e.g. `en` or `es`, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub cues: Vec<CueEntry>,
}

/// One cue: when it shows, in seconds, who says it, and what it says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CueEntry {
    /// Numbered from 1 in the order the cues show; a translation keeps
    /// each cue's id.
    pub id: u64,
    pub start: f64,
    pub end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Lines are separated by `\n`.
    pub text: String,
}

impl CueFile {
    /// The cues of `cues`, numbered from 1.
    pub fn of(cues: &[Cue], language: Option<String>) -> CueFile {
        CueFile {
            language,
            cues: cues
                .iter()
                .enumerate()
                .map(|(index, cue)| CueEntry {
                    id: index as u64 + 1,
                    start: cue.start,
                    end: cue.end,
                    speaker: cue.speaker.clone(),
                    text: cue.text.clone(),
                })
                .collect(),
        }
    }

    /// Whether `text` looks like a cue file: a JSON object with `cues`, or
    /// a list of objects with `id` and `text`.
    pub fn detect(text: &str) -> bool {
        match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(Value::Object(object)) => object.contains_key("cues"),
            Ok(Value::Array(items)) => items.first().is_some_and(|item| item.get("id").is_some()),
            _ => false,
        }
    }

    /// Reads a cue file: `{"language": "es", "cues": [...]}` or the list
    /// of cues alone. Ids may be written as numbers or as strings of
    /// digits; other fields a translator added are ignored.
    pub fn parse(text: &str) -> Result<CueFile, String> {
        let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|error| format!("not valid JSON: {error}"))?;
        let (language, items) = match &value {
            Value::Array(items) => (None, items.clone()),
            Value::Object(object) => (
                object
                    .get("language")
                    .and_then(Value::as_str)
                    .map(String::from),
                object
                    .get("cues")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or("a cue file has a list of \"cues\"")?,
            ),
            _ => return Err("a cue file is an object with \"cues\", or a list of cues".into()),
        };
        let mut cues = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let at = format!("cue {}", index + 1);
            let id = match &item["id"] {
                Value::Number(n) => n.as_u64(),
                Value::String(s) => s.trim().parse().ok(),
                _ => None,
            }
            .ok_or(format!("{at}: \"id\" is not a whole number"))?;
            let time = |name: &str| {
                item[name].as_f64().ok_or(format!(
                    "{at} (id {id}): \"{name}\" is not a number of seconds"
                ))
            };
            cues.push(CueEntry {
                id,
                start: time("start")?,
                end: time("end")?,
                speaker: item["speaker"].as_str().map(String::from),
                text: item["text"]
                    .as_str()
                    .ok_or(format!("{at} (id {id}): \"text\" is not a string"))?
                    .to_string(),
            });
        }
        Ok(CueFile { language, cues })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("cues serialize") + "\n"
    }

    /// The cues as subtitles.
    pub fn subtitles(&self) -> Vec<Cue> {
        self.cues
            .iter()
            .map(|entry| Cue {
                start: entry.start,
                end: entry.end,
                text: entry.text.clone(),
                speaker: entry.speaker.clone(),
            })
            .collect()
    }
}

/// How bad a finding is: an error stops a translation from being used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// Something [`check`] found.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Finding {
    /// Stable: `cue_missing`, `cue_unknown`, `cue_duplicate`, `cue_empty`,
    /// `cue_times`, `cue_retimed`, `cue_speaker`, `cue_too_fast`,
    /// `cue_too_long`, `cue_digits`.
    pub code: &'static str,
    pub severity: Severity,
    /// The cue it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub message: String,
    pub hint: String,
}

/// Limits a cue is held to.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Characters per second a viewer can read; `None` for the default of
    /// the script: 20 for alphabets, 10 for Chinese, Japanese and Korean.
    pub max_cps: Option<f64>,
    /// Characters in one line; `None` for 42, or 16 in those scripts.
    pub max_line: Option<usize>,
    /// Lines on screen at once.
    pub max_lines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_cps: None,
            max_line: None,
            max_lines: 2,
        }
    }
}

impl Limits {
    pub fn cps(&self, text: &str) -> f64 {
        self.max_cps.unwrap_or(match wide(text) {
            true => 10.0,
            false => 20.0,
        })
    }

    pub fn line(&self, text: &str) -> usize {
        self.max_line.unwrap_or(match wide(text) {
            true => 16,
            false => 42,
        })
    }
}

/// Whether most letters of `text` are Chinese, Japanese or Korean, which
/// are read more slowly per character and set in shorter lines.
pub fn wide(text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    let cjk = letters
        .iter()
        .filter(|&&c| {
            matches!(c as u32,
                0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af
                | 0x1100..=0x11ff | 0xf900..=0xfaff | 0xff66..=0xff9f | 0x20000..=0x2fa1f)
        })
        .count();
    cjk * 2 > letters.len()
}

/// `text` broken into lines of at most `max` characters: at spaces where
/// it has them, balanced when two lines do (the first line not much
/// shorter than the second), and between characters otherwise. Lines
/// already apart stay apart.
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.chars().count() <= max {
            out.push(line.to_string());
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 2 {
            let chars: Vec<char> = line.chars().collect();
            out.extend(chars.chunks(max).map(|chunk| chunk.iter().collect()));
            continue;
        }
        let length =
            |words: &[&str]| words.iter().map(|w| w.chars().count() + 1).sum::<usize>() - 1;
        // Two lines when they fit: the break that makes them most even.
        let two = (1..words.len())
            .filter(|&at| length(&words[..at]) <= max && length(&words[at..]) <= max)
            .min_by_key(|&at| length(&words[..at]).abs_diff(length(&words[at..])));
        if let Some(at) = two {
            out.push(words[..at].join(" "));
            out.push(words[at..].join(" "));
            continue;
        }
        let mut current = String::new();
        for word in words {
            if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > max {
                out.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
        out.push(current);
    }
    out
}

/// The numbers written in `text` as digits, with the separators between
/// digits left out (`1,000` and `1.000` are both `1000`).
fn numbers(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut current = String::new();
    for (index, &c) in chars.iter().enumerate() {
        let joins = matches!(c, '.' | ',' | '\u{a0}' | '\'')
            && !current.is_empty()
            && chars.get(index + 1).is_some_and(char::is_ascii_digit);
        if c.is_ascii_digit() {
            current.push(c);
        } else if !joins && !current.is_empty() {
            found.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        found.push(current);
    }
    found
}

/// Times closer than this, in seconds, are the same: a millisecond, as
/// subtitle files write them.
const SAME_TIME: f64 = 0.0015;

/// What is wrong with `cues`, alone, or as a translation of `source` when
/// given: cues missing, invented or doubled, empty, with times that are
/// not times, moved, said by someone else, too fast to read, too long to
/// fit `limits.max_lines` lines, or without a number the source cue has.
/// Errors first, then warnings, each in the order of the cues.
pub fn check(cues: &CueFile, source: Option<&CueFile>, limits: &Limits) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut push = |code, severity, id, message: String, hint: &str| {
        found.push(Finding {
            code,
            severity,
            id,
            message,
            hint: hint.to_string(),
        })
    };
    let mut seen = std::collections::HashSet::new();
    for entry in &cues.cues {
        if !seen.insert(entry.id) {
            push(
                "cue_duplicate",
                Severity::Error,
                Some(entry.id),
                format!("cue {} is there more than once", entry.id),
                "keep one cue per id: merge their text into one",
            );
        }
        if entry.text.trim().is_empty() {
            push(
                "cue_empty",
                Severity::Error,
                Some(entry.id),
                format!("cue {} has no text", entry.id),
                "translate it, or remove the cue from the source and export again",
            );
        }
        if !(entry.start.is_finite() && entry.end.is_finite())
            || entry.start < 0.0
            || entry.end <= entry.start
        {
            push(
                "cue_times",
                Severity::Error,
                Some(entry.id),
                format!(
                    "cue {} runs from {} to {}: not a stretch of time",
                    entry.id, entry.start, entry.end
                ),
                "copy start and end from the source cue",
            );
        }
    }
    if let Some(source) = source {
        let mine: std::collections::HashMap<u64, &CueEntry> =
            cues.cues.iter().map(|entry| (entry.id, entry)).collect();
        let theirs: std::collections::HashMap<u64, &CueEntry> =
            source.cues.iter().map(|entry| (entry.id, entry)).collect();
        for entry in &source.cues {
            if !mine.contains_key(&entry.id) {
                push(
                    "cue_missing",
                    Severity::Error,
                    Some(entry.id),
                    format!(
                        "cue {} of the source is not translated: {:?}",
                        entry.id, entry.text
                    ),
                    "add it with its id, start and end, and the text translated",
                );
            }
        }
        for entry in &cues.cues {
            let Some(original) = theirs.get(&entry.id) else {
                push(
                    "cue_unknown",
                    Severity::Error,
                    Some(entry.id),
                    format!("cue {} is not in the source", entry.id),
                    "a translation keeps the source's cues: put its text into the cue it translates",
                );
                continue;
            };
            if (entry.start - original.start).abs() > SAME_TIME
                || (entry.end - original.end).abs() > SAME_TIME
            {
                push(
                    "cue_retimed",
                    Severity::Warning,
                    Some(entry.id),
                    format!(
                        "cue {} shows {:.3}-{:.3}s; the source {:.3}-{:.3}s",
                        entry.id, entry.start, entry.end, original.start, original.end
                    ),
                    "fine when deliberate; otherwise copy the source's times",
                );
            }
            if entry.speaker != original.speaker {
                push(
                    "cue_speaker",
                    Severity::Warning,
                    Some(entry.id),
                    format!(
                        "cue {} is said by {}; in the source by {}",
                        entry.id,
                        entry.speaker.as_deref().unwrap_or("nobody named"),
                        original.speaker.as_deref().unwrap_or("nobody named")
                    ),
                    "speakers are not translated: copy the source's",
                );
            }
            let mut wanted = numbers(&original.text);
            for number in numbers(&entry.text) {
                if let Some(at) = wanted.iter().position(|n| *n == number) {
                    wanted.remove(at);
                }
            }
            if !wanted.is_empty() {
                push(
                    "cue_digits",
                    Severity::Warning,
                    Some(entry.id),
                    format!(
                        "cue {} lost the number(s) {} of the source: {:?}",
                        entry.id,
                        wanted.join(", "),
                        entry.text
                    ),
                    "numbers, prices and dates usually stay in digits; check the cue",
                );
            }
        }
    }
    for entry in &cues.cues {
        let text = entry.text.trim();
        if text.is_empty() || entry.end <= entry.start {
            continue;
        }
        let characters = text.chars().filter(|c| *c != '\n').count() as f64;
        let cps = characters / (entry.end - entry.start);
        let most = limits.cps(text);
        if cps > most {
            push(
                "cue_too_fast",
                Severity::Warning,
                Some(entry.id),
                format!(
                    "cue {} needs {cps:.1} characters a second to read, over {most}: {text:?}",
                    entry.id
                ),
                "say it in fewer words",
            );
        }
        let line = limits.line(text);
        let lines = wrap(text, line).len();
        if lines > limits.max_lines {
            push(
                "cue_too_long",
                Severity::Warning,
                Some(entry.id),
                format!(
                    "cue {} takes {lines} lines of {line} characters, over {}",
                    entry.id, limits.max_lines
                ),
                "say it in fewer words, or split the source cue and export again",
            );
        }
    }
    found.sort_by_key(|finding| finding.severity != Severity::Error);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, start: f64, end: f64, text: &str) -> CueEntry {
        CueEntry {
            id,
            start,
            end,
            speaker: None,
            text: text.into(),
        }
    }

    #[test]
    fn a_translation_is_checked_against_its_source() {
        let source = CueFile {
            language: Some("en".into()),
            cues: vec![
                entry(1, 0.0, 2.0, "We sold 1,500 units in 2023."),
                entry(2, 2.0, 4.0, "That is a lot."),
                entry(3, 4.0, 5.0, "Thanks."),
            ],
        };
        let text = r#"{"language": "es", "cues": [
            {"id": "1", "start": 0, "end": 2, "text": "Vendimos 1.500 unidades el año pasado.", "note": "x"},
            {"id": 2, "start": 2.0, "end": 4.5, "text": "Es muchísimo, de verdad, muchísimo, muchísimo, de verdad, muchísimo."},
            {"id": 9, "start": 5, "end": 6, "text": "Hola"}]}"#;
        let translated = CueFile::parse(text).unwrap();
        assert_eq!(translated.language.as_deref(), Some("es"));
        let found: Vec<(&str, Option<u64>)> = check(&translated, Some(&source), &Limits::default())
            .iter()
            .map(|f| (f.code, f.id))
            .collect();
        assert_eq!(
            found,
            [
                ("cue_missing", Some(3)),
                ("cue_unknown", Some(9)),
                ("cue_digits", Some(1)),
                ("cue_retimed", Some(2)),
                ("cue_too_fast", Some(2)),
            ]
        );
        // The same file, translated well, passes.
        let good = CueFile {
            language: Some("es".into()),
            cues: vec![
                entry(1, 0.0, 2.0, "Vendimos 1.500 unidades en 2023."),
                entry(2, 2.0, 4.0, "Es mucho."),
                entry(3, 4.0, 5.0, "Gracias."),
            ],
        };
        assert_eq!(check(&good, Some(&source), &Limits::default()), []);
        assert!(
            CueFile::parse("[{\"id\": 1, \"start\": 0, \"end\": 1}]")
                .unwrap_err()
                .contains("\"text\"")
        );
    }

    #[test]
    fn lines_wrap_evenly_or_by_characters() {
        assert_eq!(
            wrap(
                "This sentence is far too long to fit on one line of a subtitle",
                42
            ),
            [
                "This sentence is far too long",
                "to fit on one line of a subtitle"
            ]
        );
        assert_eq!(wrap("short\nlines", 42), ["short", "lines"]);
        assert_eq!(
            wrap("今日はとても良い天気ですね本当に素晴らしい", 16).len(),
            2
        );
        assert!(wide("今日はとても良い天気"));
        assert!(!wide("Hello 東京"));
        assert_eq!(
            numbers("1,500 or 3.5, 2023 and 7"),
            ["1500", "35", "2023", "7"]
        );
    }
}
