//! What is said on a timeline: the words of the transcripts its assets
//! name, placed where the clips that play them put them.
//!
//! A clip says the words of its source range, `in` to where its speed
//! takes it, between its own first and last frame. A word belongs to the
//! clip its middle falls in, so a word cut by an edit is listed once, in
//! the clip that keeps most of it, with its times kept inside that clip.
//! The frames a clip plays into a neighbour's transition are not its own
//! and add nothing. Clips that are not heard (muted, frozen, or playing a
//! composition that is) say nothing, nor do clips played backwards, whose
//! words cannot be made out; they are listed as [`Unheard`].

use std::collections::HashSet;
use std::ops::Range;

use crate::project::Animated;
use crate::srt::Cue;
use crate::timeline::{Clip, Source, Timeline};

/// One word said on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub text: String,
    /// Timeline seconds.
    pub start: f64,
    pub end: f64,
    /// The clip that plays the asset.
    pub clip: String,
    pub track: String,
    /// The clips playing the compositions it is inside, outermost first.
    pub via: Vec<String>,
    pub asset: String,
    /// Seconds in the asset, as the transcript has them.
    pub source_start: f64,
    pub source_end: f64,
    pub probability: Option<f64>,
    /// The transcript only guessed its times.
    pub estimated: bool,
    /// Part of the word is outside the clip: an edit cut into it.
    pub partial: bool,
    /// Who says it, as the transcript's segment names them (an id), and
    /// the name the transcript gives that id.
    pub speaker: Option<String>,
    pub speaker_name: Option<String>,
}

/// A clip whose asset has a transcript but which is not heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Unheard {
    pub clip: String,
    pub via: Vec<String>,
    /// `muted`, `frozen`, `reversed` (played backwards), or `no sound`
    /// when the asset has none.
    pub reason: &'static str,
    /// Words of its source range that are not heard.
    pub words: usize,
}

/// Every word heard on the timeline, in the order said, and the clips with
/// a transcript that are not heard.
pub fn spoken(timeline: &Timeline) -> (Vec<Spoken>, Vec<Unheard>) {
    let mut words = Vec::new();
    let mut unheard = Vec::new();
    collect(timeline, 0..timeline.frames, &mut words, &mut unheard);
    words.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
    // The same word of the same asset at the same time is one word, heard
    // through two clips (picture and sound of one recording on two tracks).
    let mut seen = HashSet::new();
    words.retain(|word| {
        seen.insert((
            word.asset.clone(),
            word.source_start.to_bits(),
            (word.start * 1000.0).round() as i64,
        ))
    });
    (words, unheard)
}

/// The words `timeline` says within `frames` of it, in its own seconds.
fn collect(
    timeline: &Timeline,
    frames: Range<i64>,
    words: &mut Vec<Spoken>,
    unheard: &mut Vec<Unheard>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in &track.clips {
            let own = clip.start_frame.max(frames.start)..clip.end_frame.min(frames.end);
            if own.is_empty() {
                continue;
            }
            match &clip.source {
                Source::Media(media) => {
                    let Some(transcript) = &media.transcript else {
                        continue;
                    };
                    if media.still {
                        continue;
                    }
                    let elapsed = |frame: i64| {
                        timeline.fps.frame_time(frame) - timeline.fps.frame_time(clip.start_frame)
                    };
                    let (mut from, mut to) = (
                        (media.source_in + clip.source_span(elapsed(own.start))).as_secs_f64(),
                        (media.source_in + clip.source_span(elapsed(own.end))).as_secs_f64(),
                    );
                    if clip.reversed() {
                        // Its frames play the stretch from its top down.
                        let top = clip.source_span(elapsed(clip.end_frame));
                        (from, to) = (
                            (media.source_in + top - clip.source_span(elapsed(own.end)))
                                .as_secs_f64(),
                            (media.source_in + top - clip.source_span(elapsed(own.start)))
                                .as_secs_f64(),
                        );
                    }
                    let inside: Vec<_> = transcript
                        .words_said()
                        .filter(|(word, _)| {
                            let middle = (word.start + word.end) / 2.0;
                            from <= middle && middle < to
                        })
                        .collect();
                    if clip.is_frozen() || clip.reversed() || !media.audio {
                        // A freeze frame holds one picture and is silent;
                        // speech played backwards says no words.
                        let count = match clip.is_frozen() {
                            true => 0,
                            false => inside.len(),
                        };
                        unheard.push(Unheard {
                            clip: clip.id.clone(),
                            via: Vec::new(),
                            reason: match (clip.is_frozen(), media.audio, media.has_sound) {
                                (true, _, _) => "frozen",
                                (false, _, false) => "no sound",
                                (false, false, true) => "muted",
                                (false, true, true) => "reversed",
                            },
                            words: count,
                        });
                        continue;
                    }
                    let start = seconds(clip.start_frame);
                    let in_seconds = media.source_in.as_secs_f64();
                    for (word, speaker) in inside {
                        let (a, b) = (word.start.max(from), word.end.min(to));
                        words.push(Spoken {
                            text: word.text.clone(),
                            start: round(start + timeline_seconds(clip, a - in_seconds)),
                            end: round(start + timeline_seconds(clip, b - in_seconds)),
                            clip: clip.id.clone(),
                            track: track.id.clone(),
                            via: Vec::new(),
                            asset: media.asset.clone(),
                            source_start: word.start,
                            source_end: word.end,
                            probability: word.probability,
                            estimated: word.estimated,
                            partial: word.start < from || word.end > to,
                            speaker: speaker.map(String::from),
                            speaker_name: speaker.map(|id| transcript.speaker_name(id).to_string()),
                        });
                    }
                }
                Source::Composition(nested) => {
                    // Composition frames the clip's own frames show.
                    let offset = nested.first - clip.start_frame;
                    let inner = own.start + offset..own.end + offset;
                    let shift = seconds(clip.start_frame) - seconds(nested.first);
                    let mut said = Vec::new();
                    let mut silent = Vec::new();
                    collect(&nested.timeline, inner, &mut said, &mut silent);
                    for mut entry in silent {
                        entry.via.insert(0, clip.id.clone());
                        unheard.push(entry);
                    }
                    if !nested.audio {
                        if !said.is_empty() {
                            unheard.push(Unheard {
                                clip: clip.id.clone(),
                                via: Vec::new(),
                                reason: "muted",
                                words: said.len(),
                            });
                        }
                        continue;
                    }
                    for mut word in said {
                        word.start = round(word.start + shift);
                        word.end = round(word.end + shift);
                        word.via.insert(0, clip.id.clone());
                        words.push(word);
                    }
                }
                Source::Text { .. }
                | Source::Scene(_)
                | Source::Shape(_)
                | Source::Visualizer(_)
                | Source::Adjustment => {}
            }
        }
    }
}

/// Seconds from a clip's start at which it has played `source` seconds of
/// its asset past `in`: through its speed, or along its speed ramp.
fn timeline_seconds(clip: &Clip, source: f64) -> f64 {
    match clip.speed {
        Animated::Fixed(speed) if speed > 0.0 => source / speed,
        Animated::Fixed(_) => 0.0,
        Animated::Keys(_) => clip.speed.seconds_for(source),
    }
}

fn round(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// A word as `find` compares it: lowercase letters, digits and inner
/// apostrophes only, so `"Pricing,"` matches `pricing`.
pub fn normalized(text: &str) -> String {
    let lower: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c == '’' { '\'' } else { c })
        .filter(|c| c.is_alphanumeric() || *c == '\'')
        .collect();
    lower.trim_matches('\'').to_string()
}

/// Where a phrase is said: the indices of its first and last word in
/// `words`. Case and punctuation do not matter; the words must follow one
/// another, across clips too.
pub fn find(words: &[Spoken], phrase: &str) -> Vec<Range<usize>> {
    let texts: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
    find_in(&texts, phrase)
}

/// The words of a phrase as [`find`] looks for them; none when it has no
/// letter or digit.
pub fn phrase_words(phrase: &str) -> Vec<String> {
    phrase
        .split_whitespace()
        .map(normalized)
        .filter(|word| !word.is_empty())
        .collect()
}

/// [`find`] over the texts of words: where `phrase` is said in `texts`,
/// by the same rules.
pub fn find_in(texts: &[&str], phrase: &str) -> Vec<Range<usize>> {
    let wanted = phrase_words(phrase);
    if wanted.is_empty() {
        return Vec::new();
    }
    // Words that are only punctuation are skipped over.
    let said: Vec<(usize, String)> = texts
        .iter()
        .enumerate()
        .map(|(index, text)| (index, normalized(text)))
        .filter(|(_, word)| !word.is_empty())
        .collect();
    said.windows(wanted.len())
        .filter(|window| window.iter().zip(&wanted).all(|((_, a), b)| a == b))
        .map(|window| window[0].0..window[window.len() - 1].0 + 1)
        .collect()
}

/// The nearest word said on one side of a match, as [`cut_range`] needs
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    /// Timeline seconds where it ends (the word before) or starts (the
    /// word after).
    pub edge: f64,
    /// Said by the same clip as the match, inside the same compositions:
    /// the time between them is a pause of that speech, not a cut or
    /// another voice.
    pub same_clip: bool,
}

/// The words around `words[first..=last]`: the one said just before it
/// and the one just after, in all of `words`.
pub fn neighbours(
    words: &[Spoken],
    first: usize,
    last: usize,
) -> (Option<Neighbour>, Option<Neighbour>) {
    let same = |a: &Spoken, b: &Spoken| a.clip == b.clip && a.via == b.via && a.track == b.track;
    let before = first.checked_sub(1).map(|index| Neighbour {
        edge: words[index].end,
        same_clip: same(&words[index], &words[first]),
    });
    let after = words.get(last + 1).map(|word| Neighbour {
        edge: word.start,
        same_clip: same(word, &words[last]),
    });
    (before, after)
}

/// The stretch of the timeline to cut to remove words said from `start`
/// to `end`: the words and the shorter of the pauses around them, so the
/// longer one stays between the words on either side. A tie takes the
/// pause before. A side without a word of the same clip next to it (the
/// edge of the speech, a cut to another clip, another voice) has no pause
/// to take. The cut never reaches into a neighbouring word, and `pad`
/// keeps at least that many seconds between it and each neighbour,
/// shrinking it; `None` when that leaves nothing.
pub fn cut_range(
    start: f64,
    end: f64,
    before: Option<Neighbour>,
    after: Option<Neighbour>,
    pad: f64,
) -> Option<[f64; 2]> {
    let pause = |side: Option<Neighbour>, length: &dyn Fn(f64) -> f64| match side {
        // To the millisecond the times are given in, so a tie is one.
        Some(side) if side.same_clip => round(length(side.edge)).max(0.0),
        _ => f64::INFINITY,
    };
    let before_pause = pause(before, &|edge| start - edge);
    let after_pause = pause(after, &|edge| edge - end);
    let (mut from, mut to) = (start, end);
    if before_pause.is_finite() && before_pause <= after_pause {
        from = start - before_pause;
    } else if after_pause.is_finite() {
        to = end + after_pause;
    }
    if let Some(before) = before {
        from = from.max(before.edge + pad);
    }
    if let Some(after) = after {
        to = to.min(after.edge - pad);
    }
    let (from, to) = (round(from), round(to));
    (to > from).then_some([from, to])
}

/// Hesitation sounds `dukcut words --fillers` looks for, by language. Only
/// sounds that are never words: "like", "so" or "este" are left to the
/// caller to look for once they have read the matches.
const ENGLISH_FILLERS: &[&str] = &["um", "uh", "uhm", "er", "erm", "hmm", "mm"];
const SPANISH_FILLERS: &[&str] = &["eh", "em", "ehm", "mmm"];
/// For a transcript without a language, or one with no list of its own.
pub const NEUTRAL_FILLERS: &[&str] = &["um", "uh", "eh", "mm", "hmm"];

/// The filler sounds of `language` as a transcript names it (`en`,
/// `en-US`, `english`, `es`, `spanish`, ...), and whether it has a list of
/// its own; otherwise [`NEUTRAL_FILLERS`].
pub fn fillers(language: Option<&str>) -> (&'static [&'static str], bool) {
    let language = language.unwrap_or_default().trim().to_lowercase();
    let code = language.split(['-', '_']).next().unwrap_or_default();
    match code {
        "en" | "eng" | "english" => (ENGLISH_FILLERS, true),
        "es" | "spa" | "spanish" | "español" | "espanol" | "castellano" => (SPANISH_FILLERS, true),
        _ => (NEUTRAL_FILLERS, false),
    }
}

/// The filler of `language` that the word `text` is, if any: compared as
/// [`find`] compares words, with runs of one letter counted once, so
/// "Ummm," is `um`, "uhh" `uh` and "eeeh" `eh`. A single letter is never
/// one ("m" is not "mm").
pub fn filler(text: &str, language: Option<&str>) -> Option<&'static str> {
    let word = normalized(text);
    if word.chars().count() < 2 {
        return None;
    }
    let word = collapsed(&word);
    let (list, _) = fillers(language);
    list.iter()
        .copied()
        .find(|filler| collapsed(filler) == word)
}

/// `word` with each run of one letter written once: "ummm" as "um".
fn collapsed(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// A line of the transcript as `dukcut words` prints it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// Indices into the words.
    pub words: Range<usize>,
}

/// Groups words into lines for reading: a new line at a pause of more than
/// `pause` seconds, after the end of a sentence, when the clip or the
/// speaker changes, or past about 80 characters.
pub fn lines(words: &[Spoken], pause: f64) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut length = 0;
    for (index, word) in words.iter().enumerate() {
        let joins = index > 0 && {
            let before = &words[index - 1];
            word.start - before.end <= pause
                && before.clip == word.clip
                && before.via == word.via
                && before.speaker == word.speaker
                && !ends_sentence(&before.text)
                && length + 1 + word.text.chars().count() <= 80
        };
        match lines.last_mut() {
            Some(line) if joins => {
                line.end = word.end;
                line.words.end = index + 1;
                length += 1 + word.text.chars().count();
            }
            _ => {
                lines.push(Line {
                    start: word.start,
                    end: word.end,
                    words: index..index + 1,
                });
                length = word.text.chars().count();
            }
        }
    }
    lines
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', ')', '”', '’'])
        .ends_with(['.', '?', '!', '…'])
}

/// How words are split into subtitles.
#[derive(Clone, Debug)]
pub struct CueOptions {
    /// Longest cue, in characters.
    pub max_chars: usize,
    /// Most words in one cue, for captions that show a few at a time.
    pub max_words: Option<usize>,
    /// A silence this long, in seconds, starts a new cue.
    pub pause: f64,
    /// Longest a cue may stay, in seconds.
    pub max_duration: f64,
    /// Shortest a cue may stay, unless the next one starts sooner.
    pub min_duration: f64,
}

impl Default for CueOptions {
    fn default() -> Self {
        CueOptions {
            max_chars: 42,
            max_words: None,
            pause: 0.8,
            max_duration: 6.0,
            min_duration: 0.8,
        }
    }
}

/// Subtitles from timed words (in any order of clips, timeline seconds):
/// a new cue at a pause, after a sentence ends, or when the cue would grow
/// too long. Each stays at least `min_duration` unless the next starts.
pub fn cues<'a>(
    words: impl IntoIterator<Item = (&'a str, f64, f64)>,
    options: &CueOptions,
) -> Vec<Cue> {
    cues_with_words(words, options)
        .into_iter()
        .map(|(cue, _)| cue)
        .collect()
}

/// [`cues`], each with the words it shows: indices into `words`, empty
/// words left out.
pub fn cues_with_words<'a>(
    words: impl IntoIterator<Item = (&'a str, f64, f64)>,
    options: &CueOptions,
) -> Vec<(Cue, Vec<usize>)> {
    cues_of_speakers(
        words
            .into_iter()
            .map(|(text, start, end)| (text, start, end, None)),
        options,
    )
}

/// [`cues_with_words`] of words with who says them: a cue never holds the
/// words of two speakers, so a new speaker starts a new cue, which has
/// the speaker.
pub fn cues_of_speakers<'a>(
    words: impl IntoIterator<Item = (&'a str, f64, f64, Option<&'a str>)>,
    options: &CueOptions,
) -> Vec<(Cue, Vec<usize>)> {
    let mut cues: Vec<(Cue, Vec<usize>)> = Vec::new();
    let mut last_end = f64::NEG_INFINITY;
    for (index, (text, start, end, speaker)) in words.into_iter().enumerate() {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let joins = cues.last().is_some_and(|(cue, said)| {
            cue.speaker.as_deref() == speaker
                && start - last_end <= options.pause
                && !ends_sentence(&cue.text)
                && cue.text.chars().count() + 1 + text.chars().count() <= options.max_chars
                && options.max_words.is_none_or(|most| said.len() < most)
                && end - cue.start <= options.max_duration
        });
        match cues.last_mut() {
            Some((cue, said)) if joins => {
                cue.text.push(' ');
                cue.text.push_str(text);
                cue.end = end;
                said.push(index);
            }
            _ => cues.push((
                Cue {
                    start,
                    end,
                    text: text.to_string(),
                    speaker: speaker.map(String::from),
                },
                vec![index],
            )),
        }
        last_end = end;
    }
    // A cue the next one starts right after (a word said alone just
    // before a cue boundary) is too short to read or even to last a
    // frame: its words join the next cue.
    let mut index = 0;
    while index + 1 < cues.len() {
        if cues[index + 1].0.start - cues[index].0.start < 0.1
            && cues[index + 1].0.speaker == cues[index].0.speaker
        {
            let (short, said) = cues.remove(index);
            let (cue, next) = &mut cues[index];
            cue.text = format!("{} {}", short.text, cue.text);
            cue.start = short.start;
            next.splice(0..0, said);
        } else {
            index += 1;
        }
    }
    for index in 0..cues.len() {
        let next = cues
            .get(index + 1)
            .map_or(f64::INFINITY, |(cue, _)| cue.start);
        let cue = &mut cues[index].0;
        cue.end = round(cue.end.max(cue.start + options.min_duration).min(next));
        cue.start = round(cue.start);
    }
    cues.retain(|(cue, _)| cue.end > cue.start);
    cues
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::{MediaInfo, Project, Time, resolve};

    /// One word per second of the asset, `w0` at 0–0.5 s, `w1` at 1–1.5 s
    /// and so on, for 20 s.
    fn transcript() -> String {
        let words: Vec<String> = (0..20)
            .map(|n| format!(r#"{{"text": "w{n}", "start": {n}, "end": {n}.5}}"#))
            .collect();
        format!(
            r#"{{"version": 1, "segments": [{{"start": 0, "end": 20, "text": "", "words": [{}]}}]}}"#,
            words.join(",")
        )
    }

    /// A folder of its own for each test, which run at the same time.
    fn dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dukcut-words-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("talk.json"), transcript()).unwrap();
        dir
    }

    fn timeline_in(dir: &Path, compositions: &str, tracks: &str) -> Timeline {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                "assets": {{"talk": {{"path": "talk.mp4", "transcript": "talk.json"}}}},
                "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"#
        );
        let project = Project::parse(&json).unwrap();
        resolve(&project, dir, &mut |_| {
            Ok(MediaInfo {
                audio_streams: Vec::new(),
                duration: Time::from_secs_f64(20.0),
                still: false,
                video: None,
                sequence: None,
                audio: Some(crate::AudioStreamInfo {
                    stream: 1,
                    layout: None,
                    channel_names: Vec::new(),
                    codec: "aac".into(),
                    sample_rate: 48_000,
                    channels: 2,
                }),
            })
        })
        .unwrap()
    }

    /// `(text, start, end, clip)` of what `clips` on one audio track say.
    fn said(clips: &str) -> Vec<(String, f64, f64, String)> {
        said_with(
            "",
            &format!(r#"{{"id": "a", "kind": "audio", "clips": [{clips}]}}"#),
        )
    }

    fn said_with(compositions: &str, tracks: &str) -> Vec<(String, f64, f64, String)> {
        let (words, _) = spoken(&timeline_in(&dir(), compositions, tracks));
        words
            .into_iter()
            .map(|word| {
                let clip = match word.via.is_empty() {
                    true => word.clip,
                    false => format!("{}/{}", word.via.join("/"), word.clip),
                };
                (word.text, word.start, word.end, clip)
            })
            .collect()
    }

    fn w(n: usize, start: f64, end: f64, clip: &str) -> (String, f64, f64, String) {
        (format!("w{n}"), start, end, clip.to_string())
    }

    #[test]
    fn a_clip_says_the_words_of_its_source_range_at_its_place() {
        // Plain, from the start.
        assert_eq!(
            said(r#"{"id": "c", "asset": "talk", "start": 0, "duration": 2}"#),
            [w(0, 0.0, 0.5, "c"), w(1, 1.0, 1.5, "c")]
        );
        // From `in` 5, placed at 10.
        assert_eq!(
            said(r#"{"id": "c", "asset": "talk", "start": 10, "in": 5, "duration": 2}"#),
            [w(5, 10.0, 10.5, "c"), w(6, 11.0, 11.5, "c")]
        );
    }

    #[test]
    fn speed_and_ramps_move_words_through_the_clip() {
        // Twice as fast: 4 s of source in 2 s.
        assert_eq!(
            said(r#"{"id": "c", "asset": "talk", "start": 1, "duration": 2, "speed": 2}"#),
            [
                w(0, 1.0, 1.25, "c"),
                w(1, 1.5, 1.75, "c"),
                w(2, 2.0, 2.25, "c"),
                w(3, 2.5, 2.75, "c")
            ]
        );
        // Half speed: 1 s of source in 2 s.
        assert_eq!(
            said(
                r#"{"id": "c", "asset": "talk", "start": 0, "in": 2, "duration": 2, "speed": 0.5}"#
            ),
            [w(2, 0.0, 1.0, "c")]
        );
        // A ramp from 1 to 3 over 2 s plays 4 s of source; its first second
        // plays 1.5 s, and `w1` (source 1–1.5) is where speed 1 + t reaches it.
        let ramp = said(
            r#"{"id": "c", "asset": "talk", "start": 0, "duration": 2, "speed": [{"t": 0, "v": 1}, {"t": 2, "v": 3}]}"#,
        );
        let texts: Vec<&str> = ramp.iter().map(|word| word.0.as_str()).collect();
        assert_eq!(texts, ["w0", "w1", "w2", "w3"]);
        // t + t²/2 = 1 at t = √3 − 1, and = 1.5 at t = 1.
        assert_eq!((ramp[1].1, ramp[1].2), (0.732, 1.0));
        // t + t²/2 = 3 at t = √7 − 1, and = 3.5 at t = √8 − 1.
        assert_eq!((ramp[3].1, ramp[3].2), (1.646, 1.828));
    }

    #[test]
    fn a_freeze_frame_a_muted_clip_and_a_reversed_one_say_nothing() {
        let dir = dir();
        let tracks = r#"{"id": "a", "kind": "audio", "clips": [
            {"id": "frozen", "asset": "talk", "start": 0, "duration": 2, "speed": 0},
            {"id": "muted", "asset": "talk", "start": 2, "in": 4, "duration": 2, "mute": true},
            {"id": "heard", "asset": "talk", "start": 4, "in": 8, "duration": 1},
            {"id": "back", "asset": "talk", "start": 5, "in": 5, "duration": 2, "speed": -1}]}"#;
        let (words, unheard) = spoken(&timeline_in(&dir, "", tracks));
        let texts: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
        assert_eq!(texts, ["w8"]);
        assert_eq!(
            unheard,
            [
                Unheard {
                    clip: "frozen".into(),
                    via: vec![],
                    reason: "frozen",
                    words: 0
                },
                Unheard {
                    clip: "muted".into(),
                    via: vec![],
                    reason: "muted",
                    words: 2
                },
                // Backwards, its words cannot be made out.
                Unheard {
                    clip: "back".into(),
                    via: vec![],
                    reason: "reversed",
                    words: 2
                },
            ]
        );
    }

    #[test]
    fn a_split_clip_and_a_word_cut_in_two_are_said_once() {
        // Split at 1.2 s of source: w1 (1–1.5) has its middle in the second half.
        assert_eq!(
            said(
                r#"{"id": "c1", "asset": "talk", "start": 0, "duration": 1.2},
                   {"id": "c2", "asset": "talk", "start": 1.2, "in": 1.2, "duration": 1.8}"#
            ),
            [
                w(0, 0.0, 0.5, "c1"),
                w(1, 1.2, 1.5, "c2"),
                w(2, 2.0, 2.5, "c2")
            ]
        );
        let (words, _) = spoken(&timeline_in(
            &dir(),
            "",
            r#"{"id": "a", "kind": "audio", "clips": [{"id": "c", "asset": "talk", "start": 0, "in": 1.2, "duration": 1}]}"#,
        ));
        assert!(words[0].partial);
        assert_eq!((words[0].source_start, words[0].source_end), (1.0, 1.5));
    }

    #[test]
    fn words_inside_a_composition_come_out_where_it_plays_them() {
        let compositions = r#""interview": {"tracks": [{"id": "inner", "kind": "audio", "clips": [
            {"id": "talk_clip", "asset": "talk", "start": 1, "in": 10, "duration": 3}]}]}"#;
        // The composition from its second 2, placed at 20: inner 1–4 s
        // plays source 10–13, and inner 2–4 is shown, so source 11–13.
        let tracks = r#"{"id": "a", "kind": "audio", "clips": [
            {"id": "block", "composition": "interview", "start": 20, "in": 2, "duration": 2}]}"#;
        assert_eq!(
            said_with(compositions, tracks),
            [
                w(11, 20.0, 20.5, "block/talk_clip"),
                w(12, 21.0, 21.5, "block/talk_clip")
            ]
        );
        let muted = r#"{"id": "a", "kind": "audio", "clips": [
            {"id": "block", "composition": "interview", "start": 0, "duration": 4, "mute": true}]}"#;
        let (words, unheard) = spoken(&timeline_in(&dir(), compositions, muted));
        assert!(words.is_empty());
        assert_eq!(unheard[0].clip, "block");
        assert_eq!(unheard[0].words, 3);
    }

    #[test]
    fn a_transition_adds_no_words_from_the_frames_it_borrows() {
        // A 1 s dissolve centred on the cut at 2: c1 plays on to 2.5 and c2
        // starts 0.5 s early, but each says only its own range.
        let said = said(
            r#"{"id": "c1", "asset": "talk", "start": 0, "duration": 2},
               {"id": "c2", "asset": "talk", "start": 2, "in": 10, "duration": 2, "transition": {"kind": "dissolve", "duration": 1}}"#,
        );
        assert_eq!(
            said,
            [
                w(0, 0.0, 0.5, "c1"),
                w(1, 1.0, 1.5, "c1"),
                w(10, 2.0, 2.5, "c2"),
                w(11, 3.0, 3.5, "c2")
            ]
        );
    }

    #[test]
    fn picture_and_sound_of_one_recording_say_it_once() {
        let tracks = r#"{"id": "v", "kind": "audio", "clips": [{"id": "p", "asset": "talk", "start": 0, "duration": 1}]},
                        {"id": "a", "kind": "audio", "clips": [{"id": "s", "asset": "talk", "start": 0, "duration": 1}]}"#;
        assert_eq!(said_with("", tracks), [w(0, 0.0, 0.5, "p")]);
    }

    fn spoken_words(texts: &[(&str, f64, f64)]) -> Vec<Spoken> {
        texts
            .iter()
            .map(|(text, start, end)| Spoken {
                text: text.to_string(),
                start: *start,
                end: *end,
                clip: "c".into(),
                track: "a".into(),
                via: vec![],
                asset: "talk".into(),
                source_start: *start,
                source_end: *end,
                probability: None,
                estimated: false,
                partial: false,
                speaker: None,
                speaker_name: None,
            })
            .collect()
    }

    #[test]
    fn find_ignores_case_and_punctuation() {
        let words = spoken_words(&[
            ("So,", 0.0, 0.2),
            ("um,", 0.3, 0.5),
            ("the", 0.6, 0.7),
            ("Pricing", 0.8, 1.2),
            ("—", 1.2, 1.2),
            ("model.", 1.3, 1.6),
            ("Um", 2.0, 2.2),
        ]);
        assert_eq!(find(&words, "um"), [1..2, 6..7]);
        assert_eq!(find(&words, "pricing model"), [3..6]);
        assert_eq!(find(&words, "THE pricing, model"), [2..6]);
        assert!(find(&words, "model um so").is_empty());
        assert!(find(&words, "  ").is_empty());
    }

    fn side(edge: f64) -> Option<Neighbour> {
        Some(Neighbour {
            edge,
            same_clip: true,
        })
    }

    #[test]
    fn a_cut_takes_the_words_and_the_shorter_pause() {
        // 0.4 s before, 0.3 s after: the pause after goes.
        assert_eq!(
            cut_range(2.0, 2.3, side(1.6), side(2.6), 0.0),
            Some([2.0, 2.6])
        );
        // 0.2 s before, 0.5 s after: the pause before goes.
        assert_eq!(
            cut_range(2.0, 2.3, side(1.8), side(2.8), 0.0),
            Some([1.8, 2.3])
        );
        // A tie takes the pause before.
        assert_eq!(
            cut_range(2.0, 2.3, side(1.7), side(2.6), 0.0),
            Some([1.7, 2.3])
        );
        // Words that overlap a neighbour: no pause, and not into it.
        assert_eq!(
            cut_range(2.0, 2.3, side(2.1), side(2.9), 0.0),
            Some([2.1, 2.3])
        );
    }

    #[test]
    fn at_the_edge_of_the_speech_or_of_a_clip_only_the_other_pause_is_taken() {
        // First word: the pause after it.
        assert_eq!(cut_range(0.5, 0.8, None, side(1.2), 0.0), Some([0.5, 1.2]));
        // Last word: the pause before it.
        assert_eq!(cut_range(5.0, 5.4, side(4.0), None, 0.0), Some([4.0, 5.4]));
        // Nothing around it: the words only.
        assert_eq!(cut_range(5.0, 5.4, None, None, 0.0), Some([5.0, 5.4]));
        // The word before is another clip's, closer than the one after:
        // that pause is not this speech's to take, so the one after goes.
        let other = Some(Neighbour {
            edge: 4.9,
            same_clip: false,
        });
        assert_eq!(cut_range(5.0, 5.4, other, side(6.0), 0.0), Some([5.0, 6.0]));
        // Another clip on both sides: the words only.
        let after = Some(Neighbour {
            edge: 5.5,
            same_clip: false,
        });
        assert_eq!(cut_range(5.0, 5.4, other, after, 0.0), Some([5.0, 5.4]));
    }

    #[test]
    fn pad_keeps_air_next_to_the_words_that_stay() {
        // The pause before (0.2) is cut but for 0.05 s of it; the 0.5 s
        // after is more than the pad already.
        assert_eq!(
            cut_range(2.0, 2.3, side(1.8), side(2.8), 0.05),
            Some([1.85, 2.3])
        );
        // The pause after is taken: its far end shrinks.
        assert_eq!(
            cut_range(2.0, 2.3, side(1.6), side(2.6), 0.1),
            Some([2.0, 2.5])
        );
        // A neighbour closer than the pad on the side not taken eats into
        // the words.
        assert_eq!(
            cut_range(2.0, 2.3, side(1.6), side(2.32), 0.05),
            Some([2.0, 2.27])
        );
        // Neighbours too close on both sides: nothing left.
        assert_eq!(cut_range(2.0, 2.1, side(1.98), side(2.12), 0.1), None);
        // No neighbour: no air to keep, the words go whole.
        assert_eq!(cut_range(2.0, 2.3, None, None, 0.5), Some([2.0, 2.3]));
    }

    #[test]
    fn neighbours_are_the_words_said_next_to_a_match() {
        let mut words = spoken_words(&[
            ("so", 0.0, 0.5),
            ("um", 0.8, 1.0),
            ("uh", 1.1, 1.3),
            ("well", 1.9, 2.2),
        ]);
        words[3].clip = "c2".into();
        let (before, after) = neighbours(&words, 1, 1);
        assert_eq!((before, after), (side(0.5), side(1.1)));
        let (_, after) = neighbours(&words, 2, 2);
        assert_eq!(
            after,
            Some(Neighbour {
                edge: 1.9,
                same_clip: false
            })
        );
        assert_eq!(neighbours(&words, 0, 0).0, None);
        // Two fillers in a row: um takes the 0.1 s to uh, uh the 0.1 s
        // back to um (the pause after it is another clip's); their cuts
        // touch, and cut_ranges joins them.
        let um = cut_range(0.8, 1.0, side(0.5), side(1.1), 0.0);
        let (before, after) = neighbours(&words, 2, 2);
        let uh = cut_range(1.1, 1.3, before, after, 0.0);
        assert_eq!((um, uh), (Some([0.8, 1.1]), Some([1.0, 1.3])));
    }

    #[test]
    fn fillers_match_elongated_and_punctuated_sounds_of_the_language() {
        assert_eq!(filler("Um,", Some("en")), Some("um"));
        assert_eq!(filler("ummm", Some("en")), Some("um"));
        assert_eq!(filler("Uhh...", Some("english")), Some("uh"));
        assert_eq!(filler("hmmmm", Some("en-US")), Some("hmm"));
        assert_eq!(filler("Errr", Some("en")), Some("er"));
        assert_eq!(filler("mm", Some("en")), Some("mm"));
        // A single letter is not a filler.
        assert_eq!(filler("M.", Some("en")), None);
        // Real words are not.
        for word in ["like", "so", "umbrella", "her", "uh-huh"] {
            assert_eq!(filler(word, Some("en")), None, "{word}");
        }
        assert_eq!(filler("eeeh", Some("es")), Some("eh"));
        assert_eq!(filler("Ehm,", Some("spanish")), Some("ehm"));
        assert_eq!(filler("mmm", Some("es")), Some("mmm"));
        assert_eq!(filler("Mmmm", Some("es")), Some("mmm"));
        // "este", "e" and "o sea" are Spanish words; "um" is not Spanish.
        for word in ["este", "e", "em-", "bueno", "um"] {
            let expected = (word == "em-").then_some("em");
            assert_eq!(filler(word, Some("es")), expected, "{word}");
        }
        // Without a language, or with one without a list: the neutral list.
        assert_eq!(fillers(None), (NEUTRAL_FILLERS, false));
        assert!(!fillers(Some("fr")).1);
        assert_eq!(filler("Euh", Some("fr")), None);
        assert_eq!(filler("eh", None), Some("eh"));
        assert_eq!(filler("erm", None), None);
    }

    #[test]
    fn lines_break_at_pauses_and_sentences() {
        let words = spoken_words(&[
            ("Hello", 0.0, 0.4),
            ("there.", 0.5, 0.9),
            ("How", 1.0, 1.2),
            ("are", 1.3, 1.4),
            ("you", 3.0, 3.2),
        ]);
        let ranges: Vec<_> = lines(&words, 1.0).into_iter().map(|l| l.words).collect();
        assert_eq!(ranges, [0..2, 2..4, 4..5]);
    }

    #[test]
    fn cues_split_by_pause_length_and_sentence() {
        let options = CueOptions {
            max_chars: 12,
            ..CueOptions::default()
        };
        let words = [
            ("One", 0.0, 0.2),
            ("two", 0.3, 0.5),
            ("three", 0.6, 0.8),
            ("four.", 0.9, 1.0),
            ("Five", 1.1, 1.2),
            ("six", 3.0, 3.1),
        ];
        let cues = cues(words, &options);
        let texts: Vec<(&str, f64, f64)> = cues
            .iter()
            .map(|cue| (cue.text.as_str(), cue.start, cue.end))
            .collect();
        assert_eq!(
            texts,
            [
                ("One two", 0.0, 0.6),
                ("three four.", 0.6, 1.1),
                ("Five", 1.1, 1.9),
                ("six", 3.0, 3.8)
            ]
        );
        let two = CueOptions {
            max_words: Some(2),
            ..CueOptions::default()
        };
        assert_eq!(super::cues(words, &two)[0].text, "One two");
        assert_eq!(super::cues(words, &two)[1].text, "three four.");
        // "No." ends a sentence, but a cue of it would last 0.05 s.
        let short = [("No.", 0.0, 0.04), ("Yes", 0.05, 0.4)];
        let cues = super::cues(short, &CueOptions::default());
        assert_eq!(cues.len(), 1);
        assert_eq!(
            (cues[0].text.as_str(), cues[0].start, cues[0].end),
            ("No. Yes", 0.0, 0.8)
        );
    }
}
