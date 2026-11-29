//! Builds small source clips and sounds whose content is known exactly.

use std::f64::consts::PI;
use std::path::Path;

use dukcut_core::FrameRate;
use dukcut_engine::EncodeOptions;
use dukcut_media::Writer;

use super::{RATE, options};

/// A 320×180 clip of flat gray pictures: frame `n` has brightness `luma(n)`
/// and plays a 600 Hz tone of amplitude `volume(n)`.
pub fn make_clip(
    path: &Path,
    fps: u32,
    frames: u32,
    options: &EncodeOptions,
    luma: impl Fn(u32) -> u8,
    volume: impl Fn(u32) -> f32,
) {
    let mut writer =
        Writer::create(path, 320, 180, FrameRate::new(fps, 1), Some(RATE), options).unwrap();
    let per_frame = RATE / fps;
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                y.fill(luma(n));
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
        let tone: Vec<f32> = (0..per_frame)
            .flat_map(|i| {
                let phase =
                    (n * per_frame + i) as f32 * 2.0 * std::f32::consts::PI * 600.0 / RATE as f32;
                [volume(n) * phase.sin(); 2]
            })
            .collect();
        writer.write_audio(&tone).unwrap();
    }
    writer.finish().unwrap();
}

/// Frame `n` has luma `base + step * n`, with a half-scale tone throughout.
pub fn make_source(path: &Path, fps: u32, frames: u32, base: u32, step: u32) {
    make_clip(
        path,
        fps,
        frames,
        &options(),
        |n| (base + step * n) as u8,
        |_| 0.5,
    );
}

/// A 16-bit stereo WAV file, `seconds` long, whose left and right samples
/// at each second are `left(t)` and `right(t)`.
pub fn wav(path: &Path, seconds: f64, left: impl Fn(f64) -> f64, right: impl Fn(f64) -> f64) {
    wav_at(path, RATE, seconds, left, right);
}

/// [`wav`] sampled at `rate` Hz.
pub fn wav_at(
    path: &Path,
    rate: u32,
    seconds: f64,
    left: impl Fn(f64) -> f64,
    right: impl Fn(f64) -> f64,
) {
    let count = (seconds * rate as f64) as u32;
    let data = count * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for n in 0..count {
        let t = n as f64 / rate as f64;
        for value in [left(t), right(t)] {
            let value = (value * 32767.0).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap();
}

/// A sine at `hz` of `amplitude`, as a function of seconds.
pub fn sine(hz: f64, amplitude: f64) -> impl Fn(f64) -> f64 {
    move |t| amplitude * (2.0 * PI * hz * t).sin()
}

/// A 16-bit stereo WAV file of a sine at `hz`, whose amplitude at each
/// second is `volume(seconds)`.
pub fn tone(path: &Path, seconds: f64, hz: f64, volume: impl Fn(f64) -> f64) {
    let sound = |t: f64| volume(t) * (2.0 * PI * hz * t).sin();
    wav(path, seconds, sound, sound);
}
