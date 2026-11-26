//! Finding structure in a media file: where it is silent, where the
//! picture cuts, and the rhythm of its sound. All are heuristics meant to
//! suggest edit points.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use dukcut_core::Time;
use dukcut_core::beats::Rhythm;
use dukcut_media::{AudioReader, VideoReader};

use crate::beats::{Analyzer, RATE};
use crate::dynamics::LoudnessMeter;

/// The tempo, beats, bars and onsets of the file's sound, in seconds of
/// the file (see [`crate::beats`]). Its channels are mixed to one.
pub fn rhythm(path: &Path) -> Result<Rhythm> {
    const CHUNK: usize = 8192;
    let mut reader = AudioReader::open(path, RATE, Time::ZERO)?;
    let mut analyzer = Analyzer::new();
    let mut stereo = vec![0f32; CHUNK * 2];
    let mut mono = vec![0f32; CHUNK];
    loop {
        let read = reader.read(&mut stereo)?;
        for (out, [left, right]) in mono.iter_mut().zip(stereo[..read * 2].as_chunks::<2>().0) {
            *out = 0.5 * (left + right);
        }
        analyzer.push(&mono[..read]);
        if read < CHUNK {
            return Ok(analyzer.finish());
        }
    }
}

/// Changes whenever the analysis would give another answer for the same
/// file, so older cached answers are not used.
const RHYTHM_VERSION: u32 = 1;

/// [`rhythm`], kept in `folder` (a project's `.dukcut/beats`) under a name
/// made of the file's path, size and modification time, so asking again
/// about an unchanged file is instant. Also says whether the answer came
/// from there.
pub fn rhythm_cached(path: &Path, folder: &Path) -> Result<(Rhythm, bool)> {
    let entry = folder.join(format!("{}.json", rhythm_key(path)?));
    if let Ok(text) = std::fs::read_to_string(&entry)
        && let Ok(found) = serde_json::from_str::<Rhythm>(&text)
    {
        return Ok((found, true));
    }
    let found = rhythm(path)?;
    // Not being able to keep it is no reason to fail.
    if std::fs::create_dir_all(folder).is_ok() {
        let temporary = entry.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&temporary, serde_json::to_string(&found)?).is_ok() {
            let _ = std::fs::rename(&temporary, &entry);
        }
    }
    Ok((found, false))
}

/// Where a project keeps the rhythm of its media: `.dukcut/beats` next to it.
pub fn rhythm_folder(project: &Path) -> PathBuf {
    project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("beats")
}

/// The name of a file's cached rhythm: its full path, size and
/// modification time, and the analysis version.
fn rhythm_key(path: &Path) -> Result<String> {
    let metadata =
        std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let identity = format!(
        "{RHYTHM_VERSION} {} {} {modified}",
        full.display(),
        metadata.len()
    );
    let digest = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, &identity).hash(&mut hasher);
        hasher.finish()
    };
    Ok(format!("{:016x}{:016x}", digest(0), digest(1)))
}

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
