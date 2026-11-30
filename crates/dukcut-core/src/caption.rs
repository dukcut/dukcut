//! When the words of a caption are said, in output frames: which are said,
//! which one is being said and which are still coming in.
//!
//! A text clip's `words` carry seconds from the start of the clip; each
//! is rounded to the nearest frame from the clip's own first frame, so
//! what a clip shows does not depend on where it sits on the timeline.
//! The state at a frame is all that the picture depends on, so render
//! cache keys and diffs compare it instead of the times themselves.

use std::fmt;

use crate::project::{Entrance, Text};
use crate::{FrameRate, Time};

/// How far the words of a caption have got at one frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct WordsAt {
    /// How many words have started to be said.
    pub started: usize,
    /// The word being said.
    pub active: Option<usize>,
    /// Words whose entrance is under way, each with the frames since it
    /// began (from 0).
    pub entering: Vec<(usize, i64)>,
}

/// `3` (three started, none being said), `3*` (the third being said),
/// `3* 2+0` (and word 2 on its first frame of its entrance).
impl fmt::Display for WordsAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.started)?;
        if self.active.is_some() {
            write!(f, "*")?;
        }
        for (word, step) in &self.entering {
            write!(f, " {word}+{step}")?;
        }
        Ok(())
    }
}

/// The frames, from the clip's first, at which each timed word starts and
/// ends, and how many frames an entrance takes (0 without one).
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub words: Vec<(i64, i64)>,
    pub entrance: i64,
}

impl Timing {
    /// The timing of a text clip that styles its words as they are said.
    pub fn of(text: &Text, fps: FrameRate) -> Option<Timing> {
        let karaoke = text.karaoke.as_ref()?;
        if !text.is_timed() {
            return None;
        }
        let frame = |seconds: f64| Time::from_secs_f64(seconds).round_to_frame(fps);
        let words = text
            .words
            .iter()
            .map(|word| {
                let start = frame(word.start.unwrap_or(0.0));
                (start, frame(word.end.unwrap_or(0.0)).max(start))
            })
            .collect();
        let entrance = match karaoke.entrance {
            Entrance::None => 0,
            Entrance::Pop | Entrance::Fade => frame(karaoke.entrance_duration).max(1),
        };
        Some(Timing { words, entrance })
    }

    /// The state `frame` frames after the clip's first.
    pub fn at(&self, frame: i64) -> WordsAt {
        let started = self.words.partition_point(|(start, _)| *start <= frame);
        let active = started
            .checked_sub(1)
            .filter(|&last| frame < self.words[last].1);
        let mut entering = Vec::new();
        if self.entrance > 0 {
            for index in (0..started).rev() {
                let step = frame - self.words[index].0;
                if step >= self.entrance {
                    break;
                }
                entering.push((index, step));
            }
            entering.reverse();
        }
        WordsAt {
            started,
            active,
            entering,
        }
    }

    /// Every frame, from the clip's first, at which the state changes from
    /// the frame before: where words start and end, and each frame of an
    /// entrance. Sorted, without repeats.
    pub fn changes(&self) -> Vec<i64> {
        let mut frames = Vec::new();
        for &(start, end) in &self.words {
            frames.extend([start, end]);
            frames.extend((1..=self.entrance).map(|step| start + step));
        }
        frames.sort_unstable();
        frames.dedup();
        frames
    }
}

/// What a run of frames of a caption shows, from `from` to `to` frames
/// after the clip's first: each state with the number of frames it lasts,
/// `5x2* 12x3`.
pub fn runs(timing: &Timing, from: i64, to: i64) -> String {
    let mut out: Vec<(i64, WordsAt)> = Vec::new();
    for frame in from..to {
        let now = timing.at(frame);
        match out.last_mut() {
            Some((count, last)) if *last == now => *count += 1,
            _ => out.push((1, now)),
        }
    }
    out.iter()
        .map(|(count, state)| format!("{count}x{state}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Karaoke, Word};

    fn text(words: &[(&str, f64, f64)], entrance: Entrance) -> Text {
        let json = r#"{"content": "x"}"#;
        let mut text: Text = serde_json::from_str(json).unwrap();
        text.content.clear();
        text.words = words
            .iter()
            .map(|&(word, start, end)| Word {
                text: word.into(),
                start: Some(start),
                end: Some(end),
                color: None,
                size: 1.0,
                background: None,
                font: None,
            })
            .collect();
        text.karaoke = Some(Karaoke {
            entrance,
            entrance_duration: 0.2,
            ..Karaoke::default()
        });
        text
    }

    #[test]
    fn the_state_follows_the_words_frame_by_frame() {
        let fps = FrameRate::new(10, 1);
        let caption = text(
            &[("one", 0.0, 0.5), ("two", 0.5, 0.8), ("three", 1.2, 1.5)],
            Entrance::None,
        );
        assert_eq!(caption.shown(), "one two three");
        let timing = Timing::of(&caption, fps).unwrap();
        assert_eq!(timing.words, [(0, 5), (5, 8), (12, 15)]);
        let at = |frame| timing.at(frame).to_string();
        assert_eq!(at(-1), "0");
        assert_eq!(at(0), "1*");
        assert_eq!(at(4), "1*");
        assert_eq!(at(5), "2*");
        // A pause: two words said, none being said.
        assert_eq!(at(9), "2");
        assert_eq!(at(12), "3*");
        assert_eq!(at(30), "3");
        assert_eq!(timing.changes(), [0, 5, 8, 12, 15]);
        assert_eq!(runs(&timing, 3, 10), "2x1* 3x2* 2x2");

        // Without karaoke nothing changes over time.
        let plain = Text {
            karaoke: None,
            ..caption.clone()
        };
        assert!(Timing::of(&plain, fps).is_none());
    }

    #[test]
    fn an_entrance_lasts_its_frames_even_past_the_word() {
        let fps = FrameRate::new(10, 1);
        let caption = text(&[("a", 0.0, 0.1), ("b", 0.1, 1.0)], Entrance::Pop);
        let timing = Timing::of(&caption, fps).unwrap();
        assert_eq!(timing.entrance, 2);
        assert_eq!(timing.at(0).entering, [(0, 0)]);
        assert_eq!(timing.at(1).entering, [(0, 1), (1, 0)]);
        assert_eq!(timing.at(2).entering, [(1, 1)]);
        assert!(timing.at(3).entering.is_empty());
        assert_eq!(timing.changes(), [0, 1, 2, 3, 10]);
    }
}
