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
/// a gap or clip the next word. `samples` are mono at `rate`.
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
    let quiet = |seconds: f64| {
        let index = (seconds * 100.0).floor() as usize;
        levels.get(index).is_none_or(|level| *level < threshold)
    };
    const SHORTEST: f64 = 0.05;
    for word in words {
        if word.estimated {
            continue;
        }
        let (mut start, mut end) = (word.start, word.end);
        while end - start > SHORTEST && quiet(start) {
            start += 0.01;
        }
        while end - start > SHORTEST && quiet(end - 0.01) {
            end -= 0.01;
        }
        // Nothing heard at all: leave it as the recognizer placed it.
        if end - start <= SHORTEST && quiet(start) {
            continue;
        }
        word.start = (start * 1000.0).round() / 1000.0;
        word.end = (end * 1000.0).round() / 1000.0;
    }
}

#[cfg(feature = "whisper")]
mod whisper {
    use anyhow::{Context, Result, anyhow};
    use dukcut_core::transcript::{self, Segment, Token, Transcript};
    use whisper_rs::{
        DtwMode, DtwModelPreset, FullParams, SamplingStrategy, WhisperContext,
        WhisperContextParameters,
    };

    use super::{Options, RATE, tighten};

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
        params.set_token_timestamps(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        state
            .full(params, samples)
            .map_err(|error| anyhow!("whisper failed: {error}"))?;

        let end_of_text = context.token_eot();
        let mut segments = Vec::new();
        // Where the last timed piece ended: with DTW, each token is placed
        // at one moment, near its end, so it runs from the one before.
        let mut previous = 0.0f64;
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
                    words,
                });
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
                "whisper.cpp {name}{}",
                if timed_by_dtw {
                    ""
                } else {
                    "; word times rough (no DTW heads for this model)"
                }
            )),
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

    #[cfg(not(feature = "whisper"))]
    #[test]
    fn without_the_feature_it_says_how_to_get_it() {
        let error = transcribe(Path::new("talk.mp4"), &Options::default()).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("--features whisper") && message.contains("--import"));
    }
}
