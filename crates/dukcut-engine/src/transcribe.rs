//! Speech recognition: what is said in a media file, word by word, with
//! whisper.cpp. Only in builds with the `whisper` feature; without it,
//! [`transcribe`] says how to get it.

use std::path::{Path, PathBuf};

use anyhow::Result;
use dukcut_core::transcript::Transcript;

/// Whether this build can recognize speech itself.
pub const AVAILABLE: bool = cfg!(feature = "whisper");

/// The environment variable that names the model when `--model` does not.
pub const MODEL_VARIABLE: &str = "DUKCUT_WHISPER_MODEL";

/// How to recognize speech.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// A whisper.cpp model file (`ggml-*.bin`).
    pub model: PathBuf,
    /// What is spoken, e.g. `en`; detected when `None` (English for the
    /// English-only `.en` models).
    pub language: Option<String>,
    /// Threads to use; up to 8 of the machine's cores by default.
    pub threads: Option<usize>,
    /// Translate the speech into English instead of writing it down.
    pub translate: bool,
    /// Text the speech is said to follow, which steers spelling: proper
    /// names, jargon (whisper's initial prompt).
    pub prompt: Option<String>,
    /// Told how far recognition has got, now and then.
    pub progress: Option<Reporter>,
}

/// How far recognition has got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// Seconds of the sound written down so far.
    pub done: f64,
    /// Seconds of sound in all.
    pub total: f64,
}

/// What is told the [`Progress`] of recognition; called on the thread
/// that recognizes.
#[derive(Clone)]
pub struct Reporter(pub std::sync::Arc<dyn Fn(Progress) + Send + Sync>);

impl std::fmt::Debug for Reporter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Reporter")
    }
}

/// Writes down what is said in the file at `media`.
#[cfg(not(feature = "whisper"))]
pub fn transcribe(_media: &Path, _options: &Options) -> Result<Transcript> {
    anyhow::bail!(
        "this dukcut was built without speech recognition; build it with `cargo build --release --features whisper` (needs cmake and a C++ compiler), or convert a transcript made elsewhere with --import (whisper.cpp or OpenAI Whisper JSON, .srt, .vtt)"
    )
}

/// Writes down what is said in the file at `media`.
#[cfg(feature = "whisper")]
pub fn transcribe(media: &Path, options: &Options) -> Result<Transcript> {
    let samples = speech(media)?;
    whisper::recognize(&samples, options)
}

/// Sample rate whisper listens at.
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
const RATE: u32 = 16_000;

/// The file's sound as whisper wants it: 16 kHz mono `f32`.
#[cfg(feature = "whisper")]
fn speech(media: &Path) -> Result<Vec<f32>> {
    use anyhow::Context;
    let mut reader = dukcut_media::AudioReader::open(media, RATE, dukcut_core::Time::ZERO)
        .with_context(|| format!("cannot read the sound of {}", media.display()))?;
    let mut samples = Vec::new();
    let mut chunk = vec![0f32; RATE as usize * 2];
    loop {
        let read = reader.read(&mut chunk)?;
        samples.extend(
            chunk[..read * 2]
                .chunks(2)
                .map(|pair| (pair[0] + pair[1]) / 2.0),
        );
        if read < RATE as usize {
            return Ok(samples);
        }
    }
}

/// Pulls each word's edges in from silence: a start in the pause before
/// the word moves forward to where sound begins, an end in the pause after
/// it back to where sound stops. Recognizers place word edges only
/// roughly, often inside the pauses around them, where a cut would leave
/// a gap or clip the next word. With DTW timing a word often begins where
/// the one before it ended, so its span holds the whole pause between
/// them, sometimes with the other word's tail, a breath or a click at its
/// start: a word that has a pause of at least [`PAUSE`] inside starts
/// after the last such pause, and one whose sound after a pause is only a
/// blip ends before it. Shorter stops (a stop consonant) stay inside.
/// Words only shrink, so neighbours that did not overlap still do not.
/// `samples` are mono at `rate`.
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
fn tighten(words: &mut [dukcut_core::transcript::Word], samples: &[f32], rate: u32) {
    // Levels in 10 ms steps.
    let step = (rate / 100) as usize;
    let levels: Vec<f64> = samples
        .chunks(step)
        .map(|chunk| {
            let power = chunk.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / chunk.len() as f64;
            10.0 * power.max(1e-12).log10()
        })
        .collect();
    if levels.is_empty() {
        return;
    }
    // Quiet is near the recording's own floor: within 15 dB of its
    // quietest tenth, and never above -30 dBFS.
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let floor = sorted[sorted.len() / 10];
    let threshold = (floor + 15.0).min(-30.0);
    let below = |index: i64, threshold: f64| {
        usize::try_from(index)
            .ok()
            .and_then(|index| levels.get(index))
            .is_none_or(|level| *level < threshold)
    };
    let quiet_step = |index: i64| below(index, threshold);
    // A pause inside a word may be noisier, a room's hum or hiss that
    // flickers about that line: within 20 dB of the floor counts, never
    // above -35 dBFS (where `dukcut analyze` draws silence).
    let pause_threshold = (floor + 20.0).min(-35.0).max(threshold);
    let pause_step = |index: i64| below(index, pause_threshold);
    // Shortest word, in 10 ms steps.
    const SHORTEST: i64 = 5;
    for word in words {
        if word.estimated {
            continue;
        }
        let (mut start, mut end) = (
            (word.start * 100.0).floor() as i64,
            (word.end * 100.0).ceil() as i64,
        );
        let original = (start, end);
        loop {
            while end - start > SHORTEST && quiet_step(start) {
                start += 1;
            }
            while end - start > SHORTEST && quiet_step(end - 1) {
                end -= 1;
            }
            let pauses = pauses_in(start, end, &pause_step);
            let Some(&(from, to)) = pauses.last() else {
                break;
            };
            if end - to < SPEECH {
                if from <= start {
                    // Nothing but the pause and a blip.
                    break;
                }
                // Only a blip after the last pause: the word ends before it.
                end = from;
            } else {
                // Speech after the last pause: the word is that.
                start = to;
                break;
            }
        }
        // Nothing heard at all: leave it as the recognizer placed it.
        if end - start <= SHORTEST && quiet_step(start) {
            continue;
        }
        if (start, end) == original {
            continue;
        }
        word.start = (start.max(0) as f64 / 100.0).max(word.start);
        word.end = (end as f64 / 100.0).min(word.end);
        if word.end - word.start < SHORTEST as f64 / 100.0 {
            word.end = (word.start + SHORTEST as f64 / 100.0).min(original.1 as f64 / 100.0);
        }
        word.start = (word.start * 1000.0).round() / 1000.0;
        word.end = (word.end * 1000.0).round() / 1000.0;
    }
}

/// The shortest quiet stretch inside a word that counts as a pause, in
/// 10 ms steps: longer than the closure of a stop consonant.
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
const PAUSE: i64 = 18;

/// Sound after a pause shorter than this, in 10 ms steps, is a click
/// rather than the word. (With DTW a word's end is placed well, so sound
/// at the end of its span is nearly always the word itself, however short.)
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
const SPEECH: i64 = 4;

/// Sound this short, in 10 ms steps, does not end a pause: a click.
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
const BLIP: i64 = 2;

/// The quiet runs of at least [`PAUSE`] steps in `[start, end)`, through
/// blips, each followed by sound: `[from, to)` with `to` the first step
/// heard after it. A run quiet to `end` is no pause (the edges are trimmed
/// apart).
#[cfg_attr(not(feature = "whisper"), allow(dead_code))]
fn pauses_in(start: i64, end: i64, quiet: &impl Fn(i64) -> bool) -> Vec<(i64, i64)> {
    let mut pauses = Vec::new();
    // Where the run began, and its last quiet step.
    let mut run: Option<(i64, i64)> = None;
    for index in start..end {
        if quiet(index) {
            run = Some((run.map_or(index, |(from, _)| from), index));
        } else if let Some((from, last)) = run
            && index - last > BLIP
        {
            run = None;
            if last + 1 - from >= PAUSE {
                pauses.push((from, last + 1));
            }
        }
    }
    if let Some((from, last)) = run
        && last + 1 < end
        && last + 1 - from >= PAUSE
    {
        pauses.push((from, last + 1));
    }
    pauses
}

#[cfg(feature = "whisper")]
mod whisper {
    use anyhow::{Context, Result, anyhow};
    use dukcut_core::transcript::{self, Segment, Token, Transcript};
    use whisper_rs::{
        DtwMode, DtwModelPreset, FullParams, SamplingStrategy, WhisperContext,
        WhisperContextParameters,
    };

    use super::{Options, Progress, RATE, Reporter, tighten};

    /// The alignment heads of the official models, found by the model
    /// file's name, which DTW needs to time each token. `None` for others.
    fn preset(model: &std::path::Path) -> Option<DtwModelPreset> {
        let name = model.file_name()?.to_str()?.to_lowercase();
        let name = name.trim_start_matches("ggml-").trim_end_matches(".bin");
        // Quantized files (`ggml-base.en-q5_1.bin`) have the same heads.
        let name = name.split("-q").next()?;
        Some(match name {
            "tiny.en" => DtwModelPreset::TinyEn,
            "tiny" => DtwModelPreset::Tiny,
            "base.en" => DtwModelPreset::BaseEn,
            "base" => DtwModelPreset::Base,
            "small.en" => DtwModelPreset::SmallEn,
            "small" => DtwModelPreset::Small,
            "medium.en" => DtwModelPreset::MediumEn,
            "medium" => DtwModelPreset::Medium,
            "large-v1" => DtwModelPreset::LargeV1,
            "large-v2" => DtwModelPreset::LargeV2,
            "large-v3" | "large" => DtwModelPreset::LargeV3,
            "large-v3-turbo" => DtwModelPreset::LargeV3Turbo,
            _ => return None,
        })
    }

    pub(super) fn recognize(samples: &[f32], options: &Options) -> Result<Transcript> {
        // whisper.cpp reports its progress on stderr; keep it quiet.
        whisper_rs::install_logging_hooks();
        let model = &options.model;
        anyhow::ensure!(
            model.is_file(),
            "no model at {}; download one, e.g. ggml-base.en.bin from https://huggingface.co/ggerganov/whisper.cpp",
            model.display()
        );
        let dtw = preset(model);
        let timed_by_dtw = dtw.is_some();
        let mut parameters = WhisperContextParameters::default();
        if let Some(model_preset) = dtw {
            parameters.dtw_parameters.mode = DtwMode::ModelPreset { model_preset };
        }
        let path = model.to_str().context("the model path is not UTF-8")?;
        let context = WhisperContext::new_with_params(path, parameters)
            .map_err(|error| anyhow!("cannot load the model {}: {error}", model.display()))?;
        let mut state = context
            .create_state()
            .map_err(|error| anyhow!("cannot start whisper: {error}"))?;

        let language = match (&options.language, context.is_multilingual()) {
            (Some(language), _) => language.clone(),
            (None, true) => "auto".into(),
            (None, false) => "en".into(),
        };
        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: 5,
            patience: -1.0,
        });
        let threads = options
            .threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get().min(8)));
        params.set_n_threads(threads as i32);
        params.set_language(Some(&language));
        params.set_translate(options.translate);
        // tinydiarize models (`ggml-small.en-tdrz.bin`) mark where the
        // speaker changes.
        let turns = model
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("tdrz"));
        params.set_tdrz_enable(turns);
        params.set_token_timestamps(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if let Some(prompt) = &options.prompt {
            anyhow::ensure!(
                !prompt.contains('\0'),
                "the prompt cannot hold a NUL character"
            );
            params.set_initial_prompt(prompt);
        }
        let total = samples.len() as f64 / RATE as f64;
        if let Some(Reporter(report)) = options.progress.clone() {
            report(Progress { done: 0.0, total });
            params.set_progress_callback_safe(move |percent: i32| {
                let done = total * f64::from(percent.clamp(0, 100)) / 100.0;
                report(Progress { done, total });
            });
        }
        state
            .full(params, samples)
            .map_err(|error| anyhow!("whisper failed: {error}"))?;
        if let Some(Reporter(report)) = &options.progress {
            report(Progress { done: total, total });
        }

        let end_of_text = context.token_eot();
        let mut segments = Vec::new();
        // Where the last timed piece ended: with DTW, each token is placed
        // at one moment, near its end, so it runs from the one before.
        let mut previous = 0.0f64;
        // With turns: who speaks, S1 or S2, changed at each turn.
        let mut speaker = 1;
        for segment in state.as_iter() {
            let start = segment.start_timestamp() as f64 / 100.0;
            let end = segment.end_timestamp() as f64 / 100.0;
            previous = previous.max(start).min(end);
            let mut tokens = Vec::new();
            for index in 0..segment.n_tokens() {
                let Some(token) = segment.get_token(index) else {
                    continue;
                };
                let data = token.token_data();
                // Timestamps, the start of text and the like.
                if data.id >= end_of_text {
                    continue;
                }
                let text =
                    String::from_utf8_lossy(token.to_bytes().unwrap_or_default()).into_owned();
                let times = match (timed_by_dtw, data.t_dtw) {
                    (true, moment) if moment >= 0 => {
                        let moment = (moment as f64 / 100.0).max(previous);
                        let times = (previous, moment);
                        previous = moment;
                        times
                    }
                    _ => {
                        let times = (
                            data.t0 as f64 / 100.0,
                            (data.t1.max(data.t0)) as f64 / 100.0,
                        );
                        previous = previous.max(times.1);
                        times
                    }
                };
                tokens.push(Token {
                    text,
                    times: Some(times),
                    probability: Some(data.p as f64),
                });
            }
            let mut words = transcript::words_from_tokens(&tokens, start, end);
            tighten(&mut words, samples, RATE);
            if options.translate {
                // English words placed on speech in another language: the
                // times say where the sentence is, not where each word is.
                words.iter_mut().for_each(|word| word.estimated = true);
            }
            let text = words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if !words.is_empty() {
                segments.push(Segment {
                    start: (start * 1000.0).round() / 1000.0,
                    end: (end * 1000.0).round() / 1000.0,
                    text,
                    speaker: turns.then(|| format!("S{speaker}")),
                    // A turn is heard; that the next speaker is the other
                    // of two is a guess.
                    speaker_unsure: turns,
                    words,
                });
            }
            if turns && segment.next_segment_speaker_turn() {
                speaker = 3 - speaker;
            }
        }
        let detected = whisper_rs::get_lang_str(state.full_lang_id_from_state()).map(String::from);
        let name = model.file_name().map_or_else(
            || model.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        Ok(Transcript {
            version: transcript::VERSION,
            language: if options.translate {
                Some("en".into())
            } else {
                detected.or(Some(language)).filter(|l| l != "auto")
            },
            origin: Some(format!(
                "whisper.cpp {name}{}{}",
                if timed_by_dtw {
                    ""
                } else {
                    "; word times rough (no DTW heads for this model)"
                },
                match (options.translate, turns) {
                    (true, _) => "; translated to English, word times estimated",
                    (false, true) => "; speakers from tinydiarize turns",
                    (false, false) => "",
                }
            )),
            speakers: Default::default(),
            segments,
        })
    }
}

#[cfg(test)]
mod tests {
    use dukcut_core::transcript::Word;

    use super::*;

    #[test]
    fn word_edges_move_out_of_silence() {
        // Silence, then 1 s of tone from 1 s, then silence to 3 s, with a
        // little noise throughout.
        let rate = 16_000;
        let samples: Vec<f32> = (0..3 * rate)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let noise = ((i * 7919 % 101) as f32 / 101.0 - 0.5) * 0.002;
                let tone = if (1.0..2.0).contains(&t) {
                    0.3 * (t * 440.0 * std::f32::consts::TAU).sin()
                } else {
                    0.0
                };
                tone + noise
            })
            .collect();
        let word = |start: f64, end: f64, estimated: bool| Word {
            text: "w".into(),
            start,
            end,
            probability: None,
            estimated,
        };
        let mut words = [
            word(0.4, 1.5, false),
            word(1.5, 2.6, false),
            word(0.2, 0.6, false),
            word(0.4, 1.5, true),
        ];
        tighten(&mut words, &samples, rate as u32);
        assert_eq!((words[0].start, words[0].end), (1.0, 1.5));
        assert_eq!((words[1].start, words[1].end), (1.5, 2.0));
        // In silence throughout, or only guessed: left alone.
        assert_eq!((words[2].start, words[2].end), (0.2, 0.6));
        assert_eq!((words[3].start, words[3].end), (0.4, 1.5));
    }

    /// Low noise for `seconds`, with tone over each `(from, to)` stretch.
    fn sound(seconds: f64, tones: &[(f64, f64)]) -> Vec<f32> {
        let rate = 16_000;
        (0..(seconds * rate as f64) as usize)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let noise = ((i * 7919 % 101) as f32 / 101.0 - 0.5) * 0.002;
                let heard = tones.iter().any(|(from, to)| (*from..*to).contains(&t));
                let tone = if heard {
                    0.3 * (t as f32 * 440.0 * std::f32::consts::TAU).sin()
                } else {
                    0.0
                };
                tone + noise
            })
            .collect()
    }

    fn tightened(samples: &[f32], start: f64, end: f64) -> (f64, f64) {
        let mut words = [Word {
            text: "w".into(),
            start,
            end,
            probability: None,
            estimated: false,
        }];
        tighten(&mut words, samples, 16_000);
        (words[0].start, words[0].end)
    }

    #[test]
    fn a_word_starts_after_the_pause_before_it() {
        // The previous word's tail until 1.0, a pause, the word from 2.0.
        let samples = sound(4.0, &[(0.0, 1.0), (2.0, 2.5)]);
        assert_eq!(tightened(&samples, 0.6, 2.5), (2.0, 2.5));
    }

    #[test]
    fn a_click_before_the_pause_does_not_hold_the_start() {
        // A 20 ms click at 1.0, a second of quiet, the word from 2.0.
        let samples = sound(4.0, &[(1.0, 1.02), (2.0, 2.4)]);
        assert_eq!(tightened(&samples, 1.0, 2.4), (2.0, 2.4));
        // Two blips with short gaps, then the pause, then the word.
        let samples = sound(4.0, &[(1.0, 1.05), (1.1, 1.15), (1.6, 2.0)]);
        assert_eq!(tightened(&samples, 1.0, 2.0), (1.6, 2.0));
    }

    #[test]
    fn a_noisy_pause_still_counts() {
        // Between the previous word's tail and the word, a room's hum that
        // flickers between -47 dB (30 ms) and -52 dB (20 ms), around the
        // line edges are trimmed to (15 dB over a floor near -66 dB).
        let mut samples = sound(4.0, &[(1.0, 1.5), (2.3, 2.8)]);
        for (i, sample) in samples.iter_mut().enumerate() {
            let t = i as f64 / 16_000.0;
            if (1.5..2.3).contains(&t) {
                let level: f64 = if (i / 160) % 5 < 3 { -47.0 } else { -52.0 };
                let amplitude = 10f64.powf(level / 20.0) * std::f64::consts::SQRT_2;
                *sample += (amplitude * (t * 120.0 * std::f64::consts::TAU).sin()) as f32;
            }
        }
        assert_eq!(tightened(&samples, 1.2, 2.8), (2.3, 2.8));
    }

    #[test]
    fn a_short_stop_inside_a_word_stays_inside() {
        // "a-ta": sound, 100 ms closure, sound.
        let samples = sound(3.0, &[(1.0, 1.2), (1.3, 1.5)]);
        assert_eq!(tightened(&samples, 0.9, 1.6), (1.0, 1.5));
    }

    #[test]
    fn a_word_ends_before_a_pause_after_it() {
        // The word, then a pause with a click at its end.
        let samples = sound(3.0, &[(1.0, 1.4), (1.9, 1.92)]);
        assert_eq!(tightened(&samples, 1.0, 1.92), (1.0, 1.4));
        // The word, then quiet to the end of its span.
        let samples = sound(3.0, &[(1.0, 1.4)]);
        assert_eq!(tightened(&samples, 1.0, 2.2), (1.0, 1.4));
    }

    #[test]
    fn a_short_word_after_a_pause_keeps_the_shortest_length() {
        // 30 ms heard after the pause: kept, and at least 50 ms long.
        let samples = sound(3.0, &[(0.5, 1.0), (1.5, 1.55)]);
        let (start, end) = tightened(&samples, 0.5, 1.55);
        assert_eq!(start, 1.5);
        assert!(end - start >= 0.05 - 1e-9, "{start}..{end}");
    }

    #[cfg(not(feature = "whisper"))]
    #[test]
    fn without_the_feature_it_says_how_to_get_it() {
        let error = transcribe(Path::new("talk.mp4"), &Options::default()).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("--features whisper") && message.contains("--import"));
    }
}
