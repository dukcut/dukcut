//! Who speaks in a transcript: labelling words with a speaker, renaming
//! one, and merging the transcripts of one recording per person into one
//! transcript of them all.
//!
//! A speaker belongs to a segment, so a segment never holds two people:
//! labelling part of one splits it where the speaker changes.

use std::collections::BTreeMap;

use crate::transcript::{Segment, Transcript, Word};
use crate::words;

/// Who says a word, and whether that is a guess.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub speaker: Option<String>,
    pub unsure: bool,
}

impl Transcript {
    /// How subtitles name the speaker `id`: its `name`, or the id itself.
    pub fn speaker_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.speakers
            .get(id)
            .and_then(|speaker| speaker.name.as_deref())
            .unwrap_or(id)
    }

    /// Every word with who says it, in the order said.
    pub fn words_said(&self) -> impl Iterator<Item = (&Word, Option<&str>)> {
        self.segments.iter().flat_map(|segment| {
            segment
                .words
                .iter()
                .map(move |word| (word, segment.speaker.as_deref()))
        })
    }

    /// Gives `speaker` to the words `pick` chooses (by their index among
    /// every word, and the word), splitting segments where the speaker
    /// changes. Says how many words it labelled, and how many of those
    /// had another speaker before.
    pub fn label(&mut self, speaker: &str, pick: impl Fn(usize, &Word) -> bool) -> (usize, usize) {
        let (mut labelled, mut changed) = (0, 0);
        let said: Vec<Said> = self
            .segments
            .iter()
            .flat_map(|segment| segment.words.iter().map(move |word| (segment, word)))
            .enumerate()
            .map(|(index, (segment, word))| match pick(index, word) {
                true => {
                    labelled += 1;
                    if segment.speaker.as_deref().is_some_and(|old| old != speaker) {
                        changed += 1;
                    }
                    Said {
                        speaker: Some(speaker.to_string()),
                        unsure: false,
                    }
                }
                false => Said {
                    speaker: segment.speaker.clone(),
                    unsure: segment.speaker_unsure,
                },
            })
            .collect();
        self.segments = resegment(&self.segments, &said);
        (labelled, changed)
    }

    /// The indices of the words said within `from..to` seconds (their
    /// middle), and of those that say `phrases` (as `dukcut words --find`
    /// finds them); every word when neither is given.
    pub fn pick(&self, range: Option<(f64, f64)>, phrases: &[String]) -> Vec<bool> {
        let words: Vec<&Word> = self.words().collect();
        let mut found = vec![phrases.is_empty(); words.len()];
        let texts: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
        for phrase in phrases {
            for range in words::find_in(&texts, phrase) {
                found[range].iter_mut().for_each(|f| *f = true);
            }
        }
        words
            .iter()
            .zip(found)
            .map(|(word, found)| {
                let middle = (word.start + word.end) / 2.0;
                found && range.is_none_or(|(from, to)| from <= middle && middle < to)
            })
            .collect()
    }

    /// Renames the speaker `from` to `to` in every segment and in
    /// `speakers`. Says how many segments it changed; an error when no
    /// segment or entry names `from`, or `to` is taken already.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<usize, String> {
        let used = |id: &str| {
            self.speakers.contains_key(id)
                || self
                    .segments
                    .iter()
                    .any(|s| s.speaker.as_deref() == Some(id))
        };
        if !used(from) {
            let mut known: Vec<&str> = self
                .segments
                .iter()
                .filter_map(|s| s.speaker.as_deref())
                .chain(self.speakers.keys().map(String::as_str))
                .collect();
            known.sort();
            known.dedup();
            return Err(match known.is_empty() {
                true => format!("no speaker {from:?}: the transcript has no speakers yet"),
                false => format!("no speaker {from:?}; speakers: {}", known.join(", ")),
            });
        }
        if from != to && used(to) {
            return Err(format!("speaker {to:?} is there already"));
        }
        let mut count = 0;
        for segment in &mut self.segments {
            if segment.speaker.as_deref() == Some(from) {
                segment.speaker = Some(to.to_string());
                count += 1;
            }
        }
        if let Some(entry) = self.speakers.remove(from) {
            self.speakers.insert(to.to_string(), entry);
        }
        Ok(count)
    }
}

/// `segments` with each word given the speaker of `said` (one per word, in
/// order): a segment whose words do not all have the same speaker is split
/// where it changes. A piece keeps the segment's start (or end) when it
/// holds its first (or last) word, and its words' times otherwise.
/// Segments without words keep what they had.
pub fn resegment(segments: &[Segment], said: &[Said]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut index = 0;
    for segment in segments {
        if segment.words.is_empty() {
            out.push(segment.clone());
            continue;
        }
        let mine = &said[index..index + segment.words.len()];
        index += segment.words.len();
        let mut first = 0;
        while first < mine.len() {
            let last = (first..mine.len())
                .take_while(|&i| mine[i] == mine[first])
                .last()
                .unwrap_or(first);
            let words = segment.words[first..=last].to_vec();
            out.push(Segment {
                start: match first {
                    0 => segment.start,
                    _ => words[0].start,
                },
                end: match last + 1 == mine.len() {
                    true => segment.end,
                    false => words[words.len() - 1].end,
                },
                text: joined(&words),
                speaker: mine[first].speaker.clone(),
                speaker_unsure: mine[first].unsure,
                words,
            });
            first = last + 1;
        }
    }
    out
}

fn joined(words: &[Word]) -> String {
    words
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// One person's transcript to merge: who speaks in it, and the seconds to
/// add to its times to put them on the clock of the merged transcript
/// (what `dukcut sync` says: "B starts 2.21 s after A" is `2.21` for B).
#[derive(Clone, Debug)]
pub struct Input {
    pub transcript: Transcript,
    pub speaker: String,
    pub offset: f64,
}

/// A word dropped from a merge because another microphone heard it too.
#[derive(Clone, Debug, PartialEq)]
pub struct Bleed {
    /// Seconds in the merged transcript, of the word dropped.
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// Who said it, and whose microphone also picked it up.
    pub kept: String,
    pub dropped: String,
}

/// What [`merge`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    /// Words of each speaker in the result, by id.
    pub words: BTreeMap<String, usize>,
    pub bleed: Vec<Bleed>,
    /// Words that would start before 0 with their offset, left out.
    pub before_start: usize,
}

/// Two words heard by two microphones are one when they read the same and
/// their middles are this close, in seconds.
const BLEED_WINDOW: f64 = 0.3;

/// The transcripts of one recording per person, as one transcript: every
/// segment given its input's speaker, moved by its offset, and the words
/// interleaved by time. A word one microphone picked up from the other
/// person (bleed: the same word, at the same time, in both) is kept once,
/// where the recognizer was surer of it (a word without a probability
/// counts as less sure; on a tie, the earlier input keeps it).
pub fn merge(inputs: &[Input]) -> (Transcript, Merged) {
    struct Entry {
        input: usize,
        segment: usize,
        word: Word,
        keep: bool,
    }
    let mut report = Merged::default();
    let mut entries: Vec<Entry> = Vec::new();
    let mut wordless: Vec<Segment> = Vec::new();
    for (input, given) in inputs.iter().enumerate() {
        let shift = |t: f64| ((t + given.offset) * 1000.0).round() / 1000.0;
        for (segment, said) in given.transcript.segments.iter().enumerate() {
            if said.words.is_empty() {
                if shift(said.start) >= 0.0 {
                    wordless.push(Segment {
                        start: shift(said.start),
                        end: shift(said.end),
                        speaker: Some(given.speaker.clone()),
                        speaker_unsure: false,
                        ..said.clone()
                    });
                }
                continue;
            }
            for word in &said.words {
                if shift(word.start) < 0.0 {
                    report.before_start += 1;
                    continue;
                }
                entries.push(Entry {
                    input,
                    segment,
                    word: Word {
                        start: shift(word.start),
                        end: shift(word.end),
                        ..word.clone()
                    },
                    keep: true,
                });
            }
        }
    }
    entries.sort_by(|a, b| {
        a.word
            .start
            .total_cmp(&b.word.start)
            .then(a.input.cmp(&b.input))
    });
    // Bleed: the same word at about the same time from two inputs.
    let middle = |word: &Word| (word.start + word.end) / 2.0;
    for a in 0..entries.len() {
        for b in a + 1..entries.len() {
            if entries[b].word.start - entries[a].word.end > BLEED_WINDOW {
                break;
            }
            let (x, y) = (&entries[a], &entries[b]);
            if x.input == y.input
                || !x.keep
                || !y.keep
                || (middle(&x.word) - middle(&y.word)).abs() > BLEED_WINDOW
            {
                continue;
            }
            let said = words::normalized(&x.word.text);
            if said.is_empty() || said != words::normalized(&y.word.text) {
                continue;
            }
            let sure = |entry: &Entry| entry.word.probability.unwrap_or(-1.0);
            let x_wins = sure(x) > sure(y) || (sure(x) == sure(y) && x.input < y.input);
            let (kept, dropped) = match x_wins {
                true => (a, b),
                false => (b, a),
            };
            report.bleed.push(Bleed {
                start: entries[dropped].word.start,
                end: entries[dropped].word.end,
                text: entries[dropped].word.text.clone(),
                kept: inputs[entries[kept].input].speaker.clone(),
                dropped: inputs[entries[dropped].input].speaker.clone(),
            });
            entries[dropped].keep = false;
        }
    }
    entries.retain(|entry| entry.keep);
    // Runs of words of one segment of one input are the merged segments.
    let mut segments: Vec<Segment> = Vec::new();
    let mut run: Vec<&Entry> = Vec::new();
    let mut flush = |run: &mut Vec<&Entry>, segments: &mut Vec<Segment>| {
        let Some(first) = run.first() else { return };
        let given = &inputs[first.input];
        let source = &given.transcript.segments[first.segment];
        let words: Vec<Word> = run.iter().map(|entry| entry.word.clone()).collect();
        let whole = words.len() == source.words.len();
        let shift = |t: f64| ((t + given.offset) * 1000.0).round() / 1000.0;
        segments.push(Segment {
            start: match whole {
                true => shift(source.start).max(0.0).min(words[0].start),
                false => words[0].start,
            },
            end: match whole {
                true => shift(source.end).max(words[words.len() - 1].end),
                false => words[words.len() - 1].end,
            },
            text: joined(&words),
            speaker: Some(given.speaker.clone()),
            speaker_unsure: source.speaker_unsure,
            words,
        });
        *report.words.entry(given.speaker.clone()).or_default() += run.len();
        run.clear();
    };
    for entry in &entries {
        if run
            .last()
            .is_some_and(|last| (last.input, last.segment) != (entry.input, entry.segment))
        {
            flush(&mut run, &mut segments);
        }
        run.push(entry);
    }
    flush(&mut run, &mut segments);
    segments.extend(wordless);
    segments.sort_by(|a, b| a.start.total_cmp(&b.start));
    let languages: Vec<Option<&String>> = inputs
        .iter()
        .map(|input| input.transcript.language.as_ref())
        .collect();
    let language = match languages.windows(2).all(|pair| pair[0] == pair[1]) {
        true => languages.first().copied().flatten().cloned(),
        false => None,
    };
    let mut speakers = BTreeMap::new();
    for input in inputs {
        for (id, speaker) in &input.transcript.speakers {
            speakers
                .entry(id.clone())
                .or_insert_with(|| speaker.clone());
        }
    }
    let names: Vec<&str> = inputs.iter().map(|input| input.speaker.as_str()).collect();
    let transcript = Transcript {
        version: crate::transcript::VERSION,
        language,
        origin: Some(format!(
            "merged from one transcript each of {}",
            names.join(", ")
        )),
        speakers,
        segments,
    };
    (transcript, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64, end: f64, probability: f64) -> Word {
        Word {
            text: text.into(),
            start,
            end,
            probability: Some(probability),
            estimated: false,
        }
    }

    fn transcript(segments: Vec<Vec<Word>>) -> Transcript {
        Transcript {
            version: 1,
            language: Some("en".into()),
            origin: None,
            speakers: BTreeMap::new(),
            segments: segments
                .into_iter()
                .map(|words| Segment {
                    start: words[0].start,
                    end: words[words.len() - 1].end,
                    text: joined(&words),
                    speaker: None,
                    speaker_unsure: false,
                    words,
                })
                .collect(),
        }
    }

    fn turns(transcript: &Transcript) -> Vec<(Option<&str>, &str)> {
        transcript
            .segments
            .iter()
            .map(|s| (s.speaker.as_deref(), s.text.as_str()))
            .collect()
    }

    #[test]
    fn labelling_part_of_a_segment_splits_it() {
        let mut said = transcript(vec![vec![
            word("Hi", 0.0, 0.4, 0.9),
            word("Ben.", 0.5, 0.9, 0.9),
            word("Hello", 1.2, 1.6, 0.9),
            word("Ana.", 1.7, 2.0, 0.9),
        ]]);
        let pick = said.pick(Some((0.0, 1.0)), &[]);
        assert_eq!(said.label("ana", |i, _| pick[i]), (2, 0));
        let pick = said.pick(None, &["hello ana".into()]);
        assert_eq!(said.label("ben", |i, _| pick[i]), (2, 0));
        assert_eq!(
            turns(&said),
            [(Some("ana"), "Hi Ben."), (Some("ben"), "Hello Ana.")]
        );
        assert_eq!((said.segments[0].start, said.segments[0].end), (0.0, 0.9));
        assert_eq!((said.segments[1].start, said.segments[1].end), (1.2, 2.0));
        // Labelling everything joins nothing back, but changes the label.
        assert_eq!(said.label("ana", |_, _| true), (4, 2));
        assert!(said.problems().is_empty());

        assert_eq!(said.rename("ana", "Ana"), Ok(2));
        assert!(
            said.rename("nobody", "x")
                .unwrap_err()
                .contains("speakers: Ana")
        );
        said.label("ben", |i, _| i == 3);
        assert!(said.rename("Ana", "ben").unwrap_err().contains("already"));
    }

    #[test]
    fn merging_interleaves_by_time_and_drops_bleed() {
        // Ana's microphone also picks up Ben's "Sure", faintly.
        let ana = transcript(vec![
            vec![word("So,", 0.0, 0.3, 0.95), word("ready?", 0.4, 0.8, 0.9)],
            vec![word("Sure.", 1.0, 1.3, 0.4), word("Great.", 2.5, 2.9, 0.9)],
        ]);
        // Ben's recording started 0.5 s later.
        let ben = transcript(vec![vec![
            word("Sure.", 0.55, 0.85, 0.97),
            word("Let's", 1.0, 1.2, 0.9),
            word("go.", 1.2, 1.5, 0.9),
        ]]);
        let (merged, report) = merge(&[
            Input {
                transcript: ana,
                speaker: "ana".into(),
                offset: 0.0,
            },
            Input {
                transcript: ben,
                speaker: "ben".into(),
                offset: 0.5,
            },
        ]);
        assert_eq!(
            turns(&merged),
            [
                (Some("ana"), "So, ready?"),
                (Some("ben"), "Sure. Let's go."),
                (Some("ana"), "Great."),
            ]
        );
        assert_eq!(
            report.bleed,
            [Bleed {
                start: 1.0,
                end: 1.3,
                text: "Sure.".into(),
                kept: "ben".into(),
                dropped: "ana".into()
            }]
        );
        assert_eq!(report.words["ana"], 3);
        assert_eq!(report.words["ben"], 3);
        let ben_words: Vec<(f64, f64)> = merged.segments[1]
            .words
            .iter()
            .map(|w| (w.start, w.end))
            .collect();
        assert_eq!(ben_words, [(1.05, 1.35), (1.5, 1.7), (1.7, 2.0)]);
        assert_eq!(merged.language.as_deref(), Some("en"));
        assert!(merged.problems().is_empty());
    }
}
