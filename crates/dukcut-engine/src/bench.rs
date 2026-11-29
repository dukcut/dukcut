//! The standard project of `dukcut bench`: the same work on every machine,
//! made from footage and sound generated on the spot, so that it needs no
//! media and no fonts.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use anyhow::Result;
use dukcut_core::FrameRate;
use dukcut_media::{AudioWriter, EncodeOptions, Writer};
use serde_json::json;

/// Seconds of the standard project's timeline.
pub const SECONDS: u32 = 10;
/// Its frame rate.
const FPS: u32 = 30;
/// Seconds of generated footage: each clip plays 5 of them, and the half
/// second the dissolve needs beyond.
const FOOTAGE_SECONDS: u32 = 6;
/// How far the footage pans each frame, in pixels at 1920 × 1080.
const PAN: (u32, u32) = (4, 2);
/// Sound samples per second.
const SAMPLE_RATE: u32 = 48_000;

/// Writes the standard project into `directory` at `width` × `height`
/// (1920 × 1080 for the benchmark), with its footage and sound beside it,
/// and returns the project file.
///
/// Two clips of footage that pans, with a moving patch of finer detail,
/// dissolve into each other: the first is graded and vignetted, the
/// second slowly pushed in. A rounded box with transparency fades in and
/// out over them, and a tone plays under it all, brought to -14 LUFS.
pub fn standard_project(directory: &Path, width: u32, height: u32) -> Result<PathBuf> {
    anyhow::ensure!(
        width >= 16 && height >= 16 && width.is_multiple_of(2) && height.is_multiple_of(2),
        "the standard project's size must be even and at least 16 × 16"
    );
    write_footage(&directory.join("footage.mp4"), width, height)?;
    write_tone(&directory.join("tone.wav"))?;
    let project = json!({
        "version": 1,
        "output": {"width": width, "height": height, "fps": FPS, "loudness": -14},
        "assets": {
            "footage": {"path": "footage.mp4"},
            "tone": {"path": "tone.wav"},
        },
        "tracks": [
            {"id": "main", "kind": "video", "clips": [
                {"id": "graded", "asset": "footage", "start": 0, "in": 0, "duration": 5,
                 "grade": {"contrast": 1.1, "saturation": 1.2, "temperature": 0.1},
                 "effects": {"vignette": 0.3}},
                {"id": "push_in", "asset": "footage", "start": 5, "in": 0.5, "duration": 5,
                 "transition": {"kind": "dissolve", "duration": 1},
                 "scale": [{"t": 0, "v": 1}, {"t": 5, "v": 1.15}]},
            ]},
            {"id": "overlay", "kind": "video", "clips": [
                {"id": "box", "start": 1, "duration": 8, "fade_in": 0.5, "fade_out": 0.5,
                 "opacity": 0.85, "position": [0, 0.7],
                 "shape": {"size": [0.6, 0.14], "color": "#101418", "radius": 0.02}},
            ]},
            {"id": "music", "kind": "audio", "clips": [
                {"id": "tone", "asset": "tone", "start": 0, "duration": SECONDS, "fade_out": 1},
            ]},
        ],
    });
    let path = directory.join("project.json");
    std::fs::write(&path, serde_json::to_string_pretty(&project)?)?;
    Ok(path)
}

/// Footage-like detail at several scales that pans across the picture,
/// with a patch of its own moving the other way, encoded as a camera
/// would: H.264 at the render's default settings.
fn write_footage(path: &Path, width: u32, height: u32) -> Result<()> {
    let frames = FOOTAGE_SECONDS * FPS;
    // The pan, scaled to the picture, and even so that the color planes
    // move with the brightness.
    let step = (
        ((PAN.0 * width / 1920) & !1).max(2),
        (PAN.1 * height / 1080) & !1,
    );
    let luma = Texture::new(width + step.0 * frames, height + step.1 * frames, 1, 16, 1);
    let chroma = [2, 3].map(|seed| Texture::new(luma.width / 2, luma.height / 2, seed, 96, 3));
    let patch = (width / 8).max(2) & !1;
    let mut writer = Writer::create(
        path,
        width,
        height,
        FrameRate::new(FPS, 1),
        None,
        &EncodeOptions::default(),
    )?;
    for n in 0..frames {
        let shift = (step.0 * n, step.1 * n);
        // The patch crosses the picture from right to left.
        let travel = width - patch;
        let corner = (travel - travel * n / frames, (height - patch) / 2);
        writer.write_video(|planes, strides| {
            for (p, plane) in planes.into_iter().enumerate() {
                let (texture, scale) = match p {
                    0 => (&luma, 1),
                    _ => (&chroma[p - 1], 2),
                };
                let (w, h) = (width / scale, height / scale);
                for y in 0..h {
                    let row = &mut plane[y as usize * strides[p]..][..w as usize];
                    texture.copy_row(row, shift.0 / scale, y + shift.1 / scale);
                    // Finer detail where the patch is.
                    let (left, top, side) = (corner.0 / scale, corner.1 / scale, patch / scale);
                    if (top..top + side).contains(&y) {
                        for x in left..left + side {
                            row[x as usize] =
                                texture.at((x - left) * 7, (y - top) * 7).wrapping_add(40);
                        }
                    }
                }
            }
            Ok(())
        })?;
    }
    writer.finish()
}

/// A plane of blocky noise at three scales, as the compositor benchmark
/// draws footage.
struct Texture {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Texture {
    /// Values from `low` up, `low + 190 / divide` at most.
    fn new(width: u32, height: u32, seed: u64, low: u32, divide: u32) -> Self {
        let noise = |x: u32, y: u32, cell: u32, seed: u64| {
            let mut z = (((x / cell) as u64) << 32 ^ (y / cell) as u64)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ seed;
            z = (z ^ (z >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            (z >> 56) as u32
        };
        let seed = seed * 3;
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let detail = noise(x, y, 64, seed) / 3
                    + noise(x, y, 16, seed + 1) / 4
                    + noise(x, y, 4, seed + 2) / 6;
                (low + detail / divide) as u8
            })
            .collect();
        Texture {
            width,
            height,
            pixels,
        }
    }

    fn at(&self, x: u32, y: u32) -> u8 {
        self.pixels[((y % self.height) * self.width + x % self.width) as usize]
    }

    /// Copies the row `y`, from `x` on, into `row`.
    fn copy_row(&self, row: &mut [u8], x: u32, y: u32) {
        let start = (y * self.width + x) as usize;
        row.copy_from_slice(&self.pixels[start..start + row.len()]);
    }
}

/// A chord of three soft tones, a little apart in the two channels.
fn write_tone(path: &Path) -> Result<()> {
    let mut writer = AudioWriter::create(path, SAMPLE_RATE, &EncodeOptions::default())?;
    let rate = SAMPLE_RATE as f64;
    let chord = [220.0, 277.18, 329.63];
    let samples: Vec<f32> = (0..SECONDS * SAMPLE_RATE)
        .flat_map(|n| {
            let t = n as f64 / rate;
            let side = |detune: f64| {
                let sum: f64 = chord.iter().map(|f| (TAU * f * detune * t).sin()).sum();
                (0.2 * sum / chord.len() as f64) as f32
            };
            [side(1.0), side(1.003)]
        })
        .collect();
    // A second at a time, as a render writes it.
    for second in samples.chunks(2 * SAMPLE_RATE as usize) {
        writer.write(second)?;
    }
    writer.finish()
}
