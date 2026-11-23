//! Reads SubRip (.srt) subtitle files.

/// One subtitle: when it shows, in seconds, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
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
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues = Vec::new();
    for (number, block) in text
        .split("\n\n")
        .map(str::trim)
        .filter(|block| !block.is_empty())
        .enumerate()
    {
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
        let words: Vec<String> = lines.map(plain).filter(|line| !line.is_empty()).collect();
        if !words.is_empty() {
            cues.push(Cue {
                start,
                end,
                text: words.join("\n"),
            });
        }
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cues_and_strips_markup() {
        let cues = parse("\u{feff}1\r\n00:00:01,000 --> 00:00:03,500\r\nHello <i>there</i>\r\nsecond line\r\n\r\n2\n00:01:00.250 --> 00:01:02.000 X1:10\n{\\an8}Top\n\n3\n00:02:00,000 --> 00:02:01,000\n<b></b>\n")
            .unwrap();
        assert_eq!(
            cues,
            [
                Cue {
                    start: 1.0,
                    end: 3.5,
                    text: "Hello there\nsecond line".into()
                },
                Cue {
                    start: 60.25,
                    end: 62.0,
                    text: "Top".into()
                },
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
}
