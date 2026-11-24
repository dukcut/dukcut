//! Builds small source clips whose content is known exactly.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use dukcut_core::FrameRate;
use dukcut_engine::EncodeOptions;
use dukcut_media::Writer;

pub const RATE: u32 = 48_000;

/// A fresh directory for one test.
pub fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Near-lossless and fast, so decoded pixels match what was written.
pub fn options() -> EncodeOptions {
    EncodeOptions {
        preset: Some("ultrafast".into()),
        crf: Some(8),
        ..Default::default()
    }
}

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
