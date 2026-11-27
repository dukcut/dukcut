//! Reads sound back from the mix and from rendered files, and measures it.

use std::f64::consts::PI;
use std::path::Path;

use dukcut_core::{Time, Timeline};
use dukcut_engine::mix::Master;
use dukcut_media::AudioReader;

use super::RATE;

/// Every sample of the mix from sample `from` on.
pub fn pull(timeline: &Timeline, from: i64) -> Vec<f32> {
    let total = timeline.fps.frame_time(timeline.frames).sample_index(RATE);
    let mut master = Master::new(timeline).unwrap();
    master.samples(from..total).unwrap().to_vec()
}

/// Every sample of the timeline's mix from sample `from` on, pulled
/// `chunk` samples at a time.
pub fn pull_in_chunks(timeline: &Timeline, from: i64, chunk: i64) -> Vec<f32> {
    let total = timeline.fps.frame_time(timeline.frames).sample_index(RATE);
    let mut master = Master::new(timeline).unwrap();
    let mut out = Vec::new();
    let mut at = from;
    while at < total {
        let end = (at + chunk).min(total);
        out.extend_from_slice(master.samples(at..end).unwrap());
        at = end;
    }
    out
}

/// Amplitude of the `hz` component of `channel` (0 left, 1 right) over
/// `from..to` seconds.
pub fn component(samples: &[f32], channel: usize, hz: f64, from: f64, to: f64) -> f64 {
    let range = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
    let (mut re, mut im) = (0.0, 0.0);
    for n in range.clone() {
        let phase = 2.0 * PI * hz * n as f64 / RATE as f64;
        re += samples[2 * n + channel] as f64 * phase.cos();
        im += samples[2 * n + channel] as f64 * phase.sin();
    }
    2.0 * (re * re + im * im).sqrt() / range.len() as f64
}

/// An amplitude in decibels.
pub fn db(amplitude: f64) -> f64 {
    20.0 * amplitude.log10()
}

/// RMS of `seconds` of the file's sound from `from`, which must be there.
pub fn loudness(path: &Path, from: f64, seconds: f64) -> f32 {
    let mut reader = AudioReader::open(path, RATE, Time::from_secs_f64(from)).unwrap();
    let mut samples = vec![0f32; (seconds * RATE as f64) as usize * 2];
    let read = reader.read(&mut samples).unwrap();
    assert_eq!(read * 2, samples.len(), "audio ends early");
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}
