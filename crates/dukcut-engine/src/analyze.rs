//! Finding structure in a media file: where it is silent and where the
//! picture cuts. Both are heuristics meant to suggest edit points.

use std::path::Path;

use anyhow::Result;
use dukcut_core::Time;
use dukcut_media::{AudioReader, VideoReader};

use crate::dynamics::LoudnessMeter;

/// Stretches of at least `min_seconds` where the audio stays below
/// `threshold_db` (decibels relative to full scale), as `(start, end)` seconds.
pub fn silences(path: &Path, threshold_db: f64, min_seconds: f64) -> Result<Vec<(f64, f64)>> {
    // Speech-band resolution is plenty for loudness, and faster to decode into.
    const RATE: u32 = 16_000;
    const WINDOW: usize = RATE as usize / 50;
    let threshold = 10f64.powf(threshold_db / 20.0) as f32;
    let mut reader = AudioReader::open(path, RATE, Time::ZERO)?;
    let mut samples = vec![0f32; WINDOW * 2];
    let mut found: Vec<(f64, f64)> = Vec::new();
    let mut quiet_since: Option<usize> = None;
    let mut window = 0;
    let at = |window: usize| (window * WINDOW) as f64 / RATE as f64;
    loop {
        let read = reader.read(&mut samples)?;
        let heard = &samples[..read * 2];
        let rms = (heard.iter().map(|sample| sample * sample).sum::<f32>()
            / heard.len().max(1) as f32)
            .sqrt();
        let ended = read < WINDOW;
        if read > 0 && rms < threshold {
            quiet_since.get_or_insert(window);
        } else if let Some(start) = quiet_since.take() {
            found.push((at(start), at(window)));
        }
        if ended {
            if let Some(start) = quiet_since.take() {
                found.push((at(start), at(window) + read as f64 / RATE as f64));
            }
            break;
        }
        window += 1;
    }
    found.retain(|(start, end)| end - start >= min_seconds);
    Ok(found)
}

/// Integrated loudness of the file's sound in LUFS (ITU-R BS.1770),
/// measured as dukcut plays it: in stereo at 48 kHz, so a mono file counts
/// in both channels. `None` when it is too short or too quiet to measure.
pub fn loudness(path: &Path) -> Result<Option<f64>> {
    const RATE: u32 = 48_000;
    const CHUNK: usize = RATE as usize / 10;
    let mut reader = AudioReader::open(path, RATE, Time::ZERO)?;
    let mut meter = LoudnessMeter::new(RATE);
    let mut samples = vec![0f32; CHUNK * 2];
    loop {
        let read = reader.read(&mut samples)?;
        meter.push(&samples[..read * 2]);
        if read < CHUNK {
            return Ok(meter.integrated());
        }
    }
}

/// Times, in seconds, of frames that look like the first of a new shot:
/// their brightness distribution differs from the previous frame's by more
/// than `threshold` (0 = identical, 1 = nothing in common).
pub fn scenes(path: &Path, threshold: f64) -> Result<Vec<f64>> {
    const BINS: usize = 32;
    let mut reader = VideoReader::open(path)?;
    let mut previous: Option<[f64; BINS]> = None;
    let mut cuts = Vec::new();
    while let Some((time, picture)) = reader.next_frame()? {
        let (width, height, stride) = (
            picture.width() as usize,
            picture.height() as usize,
            picture.stride(0),
        );
        let luma = picture.data(0);
        let mut histogram = [0f64; BINS];
        let mut count = 0.0;
        // Every 8th pixel in each direction is enough to characterize a frame.
        for row in (0..height).step_by(8) {
            for &value in luma[row * stride..row * stride + width].iter().step_by(8) {
                histogram[value as usize * BINS / 256] += 1.0;
                count += 1.0;
            }
        }
        histogram.iter_mut().for_each(|bin| *bin /= count);
        if let Some(before) = &previous {
            let distance = histogram
                .iter()
                .zip(before)
                .map(|(a, b)| (a - b).abs())
                .sum::<f64>()
                / 2.0;
            if distance > threshold {
                cuts.push(time.as_secs_f64());
            }
        }
        previous = Some(histogram);
    }
    Ok(cuts)
}
