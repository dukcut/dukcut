//! Reads and writes SubRip (.srt) and WebVTT (.vtt) subtitle files.

/// One subtitle: when it shows, in seconds, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// Who says it: written as a name in capitals before the text in
    /// SubRip (`ANA: Hello`), as a voice tag in WebVTT (`<v Ana>Hello`).
    pub speaker: Option<String>,
}

/// A WebVTT voice tag that starts a line, `<v Ana>` or `<v.loud Ana>`:
/// the name, and the rest of the line.
fn voice(line: &str) -> Option<(String, &str)> {
    let rest = line.trim_start().strip_prefix("<v")?;
    if !rest.starts_with([' ', '.', '\t']) {
        return None;
    }
    let (inside, after) = rest.split_once('>')?;
    let name = match inside.strip_prefix('.') {
        Some(classes) => classes.split_once([' ', '\t'])?.1,
        None => inside,
    };
    let name = unescape(name.trim());
    (!name.is_empty()).then_some((name, after))
}

/// A SubRip speaker label that starts a line, as `--export` writes it: a
/// name in capitals (`ANA: Hello`, `DR. LEE: Yes`), and the rest.
fn label(line: &str) -> Option<(String, &str)> {
    let (name, rest) = line.split_once(": ")?;
    let name = name.trim();
    let fits = !name.is_empty()
        && name.chars().count() <= 32
        && name.chars().any(char::is_uppercase)
        && !name.chars().any(char::is_lowercase)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '\'' | '’'));
    (fits && !rest.trim().is_empty()).then(|| (name.to_string(), rest))
}

/// `00:01:02,500` (or with a period) as seconds.
fn timestamp(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let seconds: f64 = seconds.replace(',', ".").parse().ok()?;
    Some(hours.parse::<f64>().ok()? * 3600.0 + minutes.parse::<f64>().ok()? * 60.0 + seconds)
}

/// A WebVTT time: `01:02.500` or `00:01:02.500`.
fn vtt_timestamp(text: &str) -> Option<f64> {
    let text = text.trim();
    match text.matches(':').count() {
        1 => timestamp(&format!("0:{text}")),
        _ => timestamp(text),
    }
}

/// Removes markup such as `<i>` and `{\an8}`.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut closing = None;
    for character in line.chars() {
        match (closing, character) {
            (Some(close), found) if found == close => closing = None,
            (Some(_), _) => {}
            (None, '<') => closing = Some('>'),
            (None, '{') => closing = Some('}'),
            (None, other) => out.push(other),
        }
    }
    out.trim().to_string()
}

/// Parses the cues of an .srt file, or says which block is malformed.
pub fn parse(text: &str) -> Result<Vec<Cue>, String> {
    cues(text, false, timestamp)
}

/// Parses the cues of a WebVTT (.vtt) file: its header, notes, styles and
/// regions are skipped, and so are cue settings after the end time.
pub fn parse_vtt(text: &str) -> Result<Vec<Cue>, String> {
    let text = text.trim_start_matches('\u{feff}');
    if !text.starts_with("WEBVTT") {
        return Err("a WebVTT file starts with WEBVTT".into());
    }
    cues(text, true, vtt_timestamp)
}

fn cues(text: &str, vtt: bool, timestamp: fn(&str) -> Option<f64>) -> Result<Vec<Cue>, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues = Vec::new();
    let blocks = text
        .split("\n\n")
        .map(str::trim)
        .filter(|block| !block.is_empty())
        // The header and the blocks that are not cues.
        .filter(|block| {
            !vtt || (!block.starts_with("WEBVTT")
                && !block.starts_with("NOTE")
                && !block.starts_with("STYLE")
                && !block.starts_with("REGION"))
        });
    for (number, block) in blocks.enumerate() {
        let mut lines = block.lines();
        // The counter line is optional in practice.
        let timing = lines
            .by_ref()
            .find(|line| line.contains("-->"))
            .ok_or(format!("subtitle {} has no timing line", number + 1))?;
        let (start, end) = timing.split_once("-->").unwrap();
        // Anything after the end time is positioning, which is ignored.
        let end = end.split_whitespace().next().unwrap_or_default();
        let (Some(start), Some(end)) = (timestamp(start), timestamp(end)) else {
            return Err(format!(
                "subtitle {}: cannot read the times in {timing:?}",
                number + 1
            ));
        };
        if end <= start {
            return Err(format!("subtitle {} ends before it starts", number + 1));
        }
        let mut speaker = None;
        let words: Vec<String> = lines
            .enumerate()
            .map(|(index, line)| {
                if index > 0 {
                    return line;
                }
                let found = match vtt {
                    true => voice(line),
                    false => label(line),
                };
                match found {
                    Some((name, rest)) => {
                        speaker = Some(name);
                        rest
                    }
                    None => line,
                }
            })
            .map(plain)
            .map(|line| match vtt {
                true => unescape(&line),
                false => line,
            })
            .filter(|line| !line.is_empty())
            .collect();
        if !words.is_empty() {
            cues.push(Cue {
                start,
                end,
                text: words.join("\n"),
                speaker,
            });
        }
    }
    Ok(cues)
}

/// The characters WebVTT writes as `&amp;`, `&lt;` and `&gt;`.
fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Cues as a file holds them: in time order, on whole milliseconds, none
/// before 0, each ending where the next begins at the latest, without
/// blank lines or `-->` in their text, and none left empty.
pub fn tidy(cues: &[Cue]) -> Vec<Cue> {
    let ms = |seconds: f64| (seconds.max(0.0) * 1000.0).round() / 1000.0;
    let mut cues: Vec<Cue> = cues
        .iter()
        .map(|cue| Cue {
            start: ms(cue.start),
            end: ms(cue.end),
            text: cue
                .text
                .lines()
                .map(|line| line.replace("-->", "->").trim().to_string())
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            speaker: cue
                .speaker
                .as_ref()
                .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|name| !name.is_empty()),
        })
        .filter(|cue| !cue.text.is_empty())
        .collect();
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    for index in 1..cues.len() {
        let next = cues[index].start;
        let cue = &mut cues[index - 1];
        cue.end = cue.end.min(next);
    }
    cues.retain(|cue| cue.end > cue.start);
    cues
}

/// `HH:MM:SS` and the milliseconds after `separator`.
fn written(seconds: f64, separator: char) -> String {
    let ms = (seconds * 1000.0).round() as i64;
    let (hours, minutes) = (ms / 3_600_000, ms / 60_000 % 60);
    let (seconds, ms) = (ms / 1000 % 60, ms % 1000);
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{ms:03}")
}

/// An .srt file of the cues, [`tidy`] first: numbered from 1, a blank line
/// after each, the speaker's name in capitals before the text of a cue
/// that has one.
pub fn write(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (number, cue) in tidy(cues).iter().enumerate() {
        let name = match &cue.speaker {
            Some(name) => format!("{}: ", name.to_uppercase().replace(": ", " ")),
            None => String::new(),
        };
        out.push_str(&format!(
            "{}\n{} --> {}\n{name}{}\n\n",
            number + 1,
            written(cue.start, ','),
            written(cue.end, ','),
            cue.text
        ));
    }
    out
}

/// A WebVTT file of the cues, [`tidy`] first, their text escaped, a voice
/// tag (`<v Ana>`) before the text of a cue that has a speaker.
pub fn write_vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for cue in tidy(cues) {
        let voice = match &cue.speaker {
            Some(name) => format!("<v {}>", escape(name)),
            None => String::new(),
        };
        out.push_str(&format!(
            "{} --> {}\n{voice}{}\n\n",
            written(cue.start, '.'),
            written(cue.end, '.'),
            escape(&cue.text)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: f64, end: f64, text: &str) -> Cue {
        Cue {
            start,
            end,
            text: text.into(),
            speaker: None,
        }
    }

    fn said_by(start: f64, end: f64, text: &str, speaker: &str) -> Cue {
        Cue {
            speaker: Some(speaker.into()),
            ..cue(start, end, text)
        }
    }

    #[test]
    fn speakers_are_written_and_read_back() {
        let cues = [
            said_by(1.0, 2.0, "Hello & welcome", "Ana"),
            said_by(2.0, 3.0, "Thanks.\nGlad to be here", "Ben Ortiz"),
            cue(3.0, 4.0, "Note: no speaker"),
        ];
        assert_eq!(
            write(&cues),
            "1\n00:00:01,000 --> 00:00:02,000\nANA: Hello & welcome\n\n2\n00:00:02,000 --> 00:00:03,000\nBEN ORTIZ: Thanks.\nGlad to be here\n\n3\n00:00:03,000 --> 00:00:04,000\nNote: no speaker\n\n"
        );
        assert_eq!(
            write_vtt(&cues),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n<v Ana>Hello &amp; welcome\n\n00:00:02.000 --> 00:00:03.000\n<v Ben Ortiz>Thanks.\nGlad to be here\n\n00:00:03.000 --> 00:00:04.000\nNote: no speaker\n\n"
        );
        assert_eq!(parse_vtt(&write_vtt(&cues)).unwrap(), cues);
        // SubRip has the name in capitals only.
        let back = parse(&write(&cues)).unwrap();
        let speakers: Vec<Option<&str>> = back.iter().map(|c| c.speaker.as_deref()).collect();
        assert_eq!(speakers, [Some("ANA"), Some("BEN ORTIZ"), None]);
        assert_eq!(back[1].text, "Thanks.\nGlad to be here");
        // A class on the voice, and a closing tag.
        let classed = parse_vtt("WEBVTT\n\n00:01.000 --> 00:02.000\n<v.loud Ana>Hi</v>\n").unwrap();
        assert_eq!(classed, [said_by(1.0, 2.0, "Hi", "Ana")]);
    }

    #[test]
    fn writes_srt_and_webvtt() {
        let cues = [cue(1.0, 2.5, "Hello"), cue(3723.25, 3724.0, "two\nlines")];
        assert_eq!(
            write(&cues),
            "1\n00:00:01,000 --> 00:00:02,500\nHello\n\n2\n01:02:03,250 --> 01:02:04,000\ntwo\nlines\n\n"
        );
        assert_eq!(
            write_vtt(&cues),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHello\n\n01:02:03.250 --> 01:02:04.000\ntwo\nlines\n\n"
        );
    }

    #[test]
    fn tidies_cues_before_writing_them() {
        let cues = [
            // Out of order, overlapping the next, off the millisecond.
            cue(2.0, 3.0, "second"),
            cue(0.0004, 2.5, "first"),
            // A blank line would end the cue early; `-->` reads as a timing.
            cue(2.8, 4.0, "a --> b\n\n  c "),
            // Nothing to show, or no time to show it.
            cue(5.0, 6.0, " \n "),
            cue(7.0, 7.0004, "gone"),
        ];
        assert_eq!(
            tidy(&cues),
            [
                cue(0.0, 2.0, "first"),
                cue(2.0, 2.8, "second"),
                cue(2.8, 4.0, "a -> b\nc"),
            ]
        );
    }

    #[test]
    fn what_is_written_reads_back() {
        let cues = [
            cue(0.5, 1.75, "Hello, world."),
            cue(1.75, 4.0, "Fish & chips <3\nsecond line"),
            cue(59.999, 61.001, "a minute"),
            cue(3600.0, 3601.5, "an hour"),
        ];
        assert_eq!(parse_vtt(&write_vtt(&cues)).unwrap(), cues);
        // SubRip has no escapes: what looks like markup is read as markup.
        let plain: Vec<Cue> = cues
            .iter()
            .map(|c| cue(c.start, c.end, &c.text.replace(" <3", "")))
            .collect();
        assert_eq!(parse(&write(&plain)).unwrap(), plain);
    }

    #[test]
    fn reads_cues_and_strips_markup() {
        let cues = parse("\u{feff}1\r\n00:00:01,000 --> 00:00:03,500\r\nHello <i>there</i>\r\nsecond line\r\n\r\n2\n00:01:00.250 --> 00:01:02.000 X1:10\n{\\an8}Top\n\n3\n00:02:00,000 --> 00:02:01,000\n<b></b>\n")
            .unwrap();
        assert_eq!(
            cues,
            [
                cue(1.0, 3.5, "Hello there\nsecond line"),
                cue(60.25, 62.0, "Top"),
            ]
        );
        assert_eq!(
            parse("1\nno timing here\n").unwrap_err(),
            "subtitle 1 has no timing line"
        );
        assert_eq!(
            parse("00:00:02,000 --> 00:00:01,000\nx\n").unwrap_err(),
            "subtitle 1 ends before it starts"
        );
    }

    #[test]
    fn reads_webvtt_and_skips_what_is_not_a_cue() {
        let cues = parse_vtt("WEBVTT - talk\n\nNOTE made by hand\n\nSTYLE\n::cue { color: red }\n\nintro\n00:01.000 --> 00:03.500 align:start position:10%\n<v Ana>Hello</v> there\n\n01:00:00.250 --> 01:00:02.000\nLater\n")
            .unwrap();
        assert_eq!(
            cues,
            [
                said_by(1.0, 3.5, "Hello there", "Ana"),
                cue(3600.25, 3602.0, "Later"),
            ]
        );
        assert!(parse_vtt("1\n00:00:01,000 --> 00:00:02,000\nx\n").is_err());
    }
}
