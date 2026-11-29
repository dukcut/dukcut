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
                        .words()
                        .filter(|word| {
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
                    for word in inside {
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
                Source::Text { .. } | Source::Shape(_) | Source::Adjustment => {}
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

/// A line of the transcript as `dukcut words` prints it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// Indices into the words.
    pub words: Range<usize>,
}

/// Groups words into lines for reading: a new line at a pause of more than
/// `pause` seconds, after the end of a sentence, when the clip changes,
/// or past about 80 characters.
pub fn lines(words: &[Spoken], pause: f64) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut length = 0;
    for (index, word) in words.iter().enumerate() {
        let joins = index > 0 && {
            let before = &words[index - 1];
            word.start - before.end <= pause
                && before.clip == word.clip
                && before.via == word.via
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
    let mut cues: Vec<(Cue, Vec<usize>)> = Vec::new();
    let mut last_end = f64::NEG_INFINITY;
    for (index, (text, start, end)) in words.into_iter().enumerate() {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let joins = cues.last().is_some_and(|(cue, said)| {
            start - last_end <= options.pause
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
        if cues[index + 1].0.start - cues[index].0.start < 0.1 {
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
                duration: Time::from_secs_f64(20.0),
                still: false,
                video: None,
                audio: Some(crate::AudioStreamInfo {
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
