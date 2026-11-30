//! Telling two speakers apart by channel: one file with a person on each
//! channel (two lavalier mics recorded left and right, a call recorded as
//! dual mono). Each word goes to the channel that is louder while it is
//! said; when the two are close, the word is marked unsure.
//!
//! The level of each channel is measured once on a 100 Hz grid and kept in
//! `.dukcut/analysis` beside the file.

use std::path::Path;

use anyhow::Result;
use dukcut_core::Time;
use dukcut_media::AudioReader;

use crate::analyze::{analysis_folder, file_key, keep};

/// Measured at this rate, which keeps speech's syllables apart.
const RATE: u32 = 16_000;
/// Windows of 10 ms.
const WINDOW: usize = RATE as usize / 100;
/// Changes whenever the levels would come out otherwise.
const LEVELS_VERSION: u32 = 1;
/// Below this, in dB relative to full scale, neither channel says anything.
const SILENT_DB: f64 = -60.0;

/// The mean square of each channel's samples, window by window.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Levels {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Reads the levels of the left and right channels of `path` (a mono file
/// has the same on both).
pub fn levels(path: &Path) -> Result<Levels> {
    let mut reader = AudioReader::open(path, RATE, Time::ZERO)?;
    let mut samples = vec![0f32; WINDOW * 2];
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        let read = reader.read(&mut samples)?;
        if read > 0 {
            let heard = &samples[..read * 2];
            let mean = |channel: usize| {
                heard
                    .iter()
                    .skip(channel)
                    .step_by(2)
                    .map(|s| s * s)
                    .sum::<f32>()
                    / read as f32
            };
            left.push(mean(0));
            right.push(mean(1));
        }
        if read < WINDOW {
            return Ok(Levels { left, right });
        }
    }
}

/// [`levels`], kept in `.dukcut/analysis` beside the file. Also says
/// whether they came from there.
pub fn levels_cached(path: &Path) -> Result<(Levels, bool)> {
    let folder = analysis_folder(path);
    let key = file_key(path, &format!("channels {LEVELS_VERSION}"))?;
    let entry = folder.join(format!("{key}.json"));
    if let Ok(text) = std::fs::read_to_string(&entry)
        && let Ok(found) = serde_json::from_str::<Levels>(&text)
    {
        return Ok((found, true));
    }
    let found = levels(path)?;
    keep(&folder, &entry, &serde_json::to_string(&found)?);
    Ok((found, false))
}

/// Which channel a word is said on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// 0 for left, 1 for right: the louder while the word is said.
    pub channel: usize,
    /// How much louder, in dB, at most 99 (the other channel silent).
    pub louder_db: f64,
    /// Closer than the margin, or both silent: a guess.
    pub unsure: bool,
}

/// The channel each of `words` (start and end, in seconds of the file) is
/// said on: louder by `margin_db` or more for sure, otherwise unsure.
pub fn by_channel(levels: &Levels, words: &[(f64, f64)], margin_db: f64) -> Vec<Channel> {
    let windows = levels.left.len().min(levels.right.len());
    words
        .iter()
        .map(|&(start, end)| {
            let from = ((start * 100.0).floor().max(0.0) as usize).min(windows);
            let to = ((end * 100.0).ceil() as usize).clamp(from, windows);
            let to = match to == from {
                true => (from + 1).min(windows),
                false => to,
            };
            let energy = |channel: &[f32]| {
                channel[from..to].iter().map(|&x| x as f64).sum::<f64>() / (to - from).max(1) as f64
            };
            let (left, right) = (energy(&levels.left), energy(&levels.right));
            let db = |energy: f64| 10.0 * energy.max(1e-20).log10();
            let silent = db(left.max(right)) < SILENT_DB;
            let louder_db = (db(left) - db(right)).abs().min(99.0);
            Channel {
                channel: usize::from(right > left),
                louder_db: (louder_db * 10.0).round() / 10.0,
                unsure: silent || louder_db < margin_db,
            }
        })
        .collect()
}
