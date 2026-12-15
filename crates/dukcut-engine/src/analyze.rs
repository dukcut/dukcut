//! Finding structure in a media file: where it is silent, where the
//! picture cuts, and the rhythm of its sound. All are heuristics meant to
//! suggest edit points.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use dukcut_core::Time;
use dukcut_core::beats::Rhythm;
use dukcut_media::{AudioReader, VideoReader};
use serde::{Deserialize, Serialize};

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
    let key = file_key(path, &RHYTHM_VERSION.to_string())?;
    let entry = folder.join(format!("{key}.json"));
    if let Ok(text) = std::fs::read_to_string(&entry)
        && let Ok(found) = serde_json::from_str::<Rhythm>(&text)
    {
        return Ok((found, true));
    }
    let found = rhythm(path)?;
    keep(folder, &entry, &serde_json::to_string(&found)?);
    Ok((found, false))
}

thread_local! {
    static WRITE_CACHE: Cell<bool> = const { Cell::new(true) };
}

/// Allow synchronous analysis to reuse caches without publishing new entries.
pub fn without_cache_writes<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WRITE_CACHE.set(self.0);
        }
    }
    let _restore = Restore(WRITE_CACHE.replace(false));
    f()
}

/// Writes `bytes` to `entry` in `folder` whole or not at all. Not being able
/// to keep it is no reason to fail.
pub(crate) fn keep(folder: &Path, entry: &Path, bytes: impl AsRef<[u8]>) {
    if WRITE_CACHE.get() && std::fs::create_dir_all(folder).is_ok() {
        let temporary = entry.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&temporary, bytes).is_ok() {
            let _ = std::fs::rename(&temporary, entry);
        }
    }
}

/// Where a project keeps the rhythm of its media: `.dukcut/beats` next to it.
pub fn rhythm_folder(project: &Path) -> PathBuf {
    project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("beats")
}

/// The name of a file's cached analysis: its full path, size and
/// modification time, and `what` (the analysis, its version and settings).
pub(crate) fn file_key(path: &Path, what: &str) -> Result<String> {
    let metadata =
        std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let identity = format!("{what} {} {} {modified}", full.display(), metadata.len());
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

/// [`silences`] of any length, kept in `folder` (`.dukcut/analysis` next to
/// the file, see [`analysis_folder`]) under a name made of the file's path,
/// size and modification time and the threshold, so asking again about an
/// unchanged file is instant. Also says whether the answer came from there.
pub fn silences_cached(
    path: &Path,
    threshold_db: f64,
    folder: &Path,
) -> Result<(Vec<(f64, f64)>, bool)> {
    let key = file_key(
        path,
        &format!("silences {SILENCES_VERSION} {threshold_db:?}"),
    )?;
    let entry = folder.join(format!("{key}.json"));
    if let Ok(text) = std::fs::read_to_string(&entry)
        && let Ok(found) = serde_json::from_str::<Vec<(f64, f64)>>(&text)
    {
        return Ok((found, true));
    }
    let found = silences(path, threshold_db, 0.0)?;
    keep(folder, &entry, &serde_json::to_string(&found)?);
    Ok((found, false))
}

/// Changes whenever [`silences`] would give another answer for the same
/// file, so older cached answers are not used.
const SILENCES_VERSION: u32 = 1;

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

/// Where the picture changes to another shot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Seconds of the file: the first frame of the new shot after a cut,
    /// the middle of a gradual change.
    pub time: f64,
    /// A dissolve, fade or wipe rather than a cut.
    pub gradual: bool,
}

/// Bins of the brightness histograms frames are compared by.
pub(crate) const BINS: usize = 32;
/// A gradual change is found by comparing each frame with the one this
/// many seconds before it: longer than a dissolve usually is, and short
/// enough that the picture does not drift far by moving.
const GRADUAL_SPAN: f64 = 0.5;
/// The longest gradual change found, in seconds. Longer ones are a slow
/// drift: a pan, light changing.
const LONGEST_GRADUAL: f64 = 1.5;
/// Frames each worker decodes at least.
const LEAST_PER_WORKER: f64 = 4.0;

/// Shot changes in the file: frames whose brightness distribution differs
/// from the previous frame's by more than `threshold` (0 = identical,
/// 1 = nothing in common) are cuts, and changes as large over about half
/// a second that no cut explains are gradual ones (dissolves, fades),
/// reported once, at their middle.
pub fn scenes(path: &Path, threshold: f64) -> Result<Vec<Scene>> {
    let (times, histograms) = histograms(path)?;
    Ok(changes(&times, &histograms, threshold))
}

/// [`scenes`], kept in `folder` (`.dukcut/analysis` next to the file, see
/// [`analysis_folder`]) under a name made of the file's path, size and
/// modification time and the threshold, so asking again about an unchanged
/// file is instant. Also says whether the answer came from there.
pub fn scenes_cached(path: &Path, threshold: f64, folder: &Path) -> Result<(Vec<Scene>, bool)> {
    let key = file_key(path, &format!("scenes {SCENES_VERSION} {threshold:?}"))?;
    let entry = folder.join(format!("{key}.json"));
    if let Ok(text) = std::fs::read_to_string(&entry)
        && let Ok(found) = serde_json::from_str::<Vec<Scene>>(&text)
    {
        return Ok((found, true));
    }
    let found = scenes(path, threshold)?;
    keep(folder, &entry, &serde_json::to_string(&found)?);
    Ok((found, false))
}

/// Changes whenever [`scenes`] would give another answer for the same
/// file, so older cached answers are not used.
const SCENES_VERSION: u32 = 1;

/// Where the analysis of a media file is kept: `.dukcut/analysis` in its
/// folder.
pub fn analysis_folder(file: &Path) -> PathBuf {
    file.parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("analysis")
}

/// The brightness histogram of every frame of the file, with its time.
/// The file is cut at keyframes into stretches decoded side by side.
fn histograms(path: &Path) -> Result<(Vec<Time>, Vec<[f64; BINS]>)> {
    let reader = VideoReader::open(path)?;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    // Keyframes far enough apart to be worth a worker each, spread evenly.
    let keyframes = reader.keyframes().to_vec();
    let length = keyframes.last().map_or(0.0, |last| last.as_secs_f64());
    let workers = ((length / LEAST_PER_WORKER) as usize).clamp(1, cores);
    let mut starts: Vec<Time> = Vec::new();
    for n in 1..workers {
        let at = keyframes[keyframes
            .partition_point(|key| key.as_secs_f64() < length * n as f64 / workers as f64)
            .min(keyframes.len() - 1)];
        if starts.last().is_none_or(|last| *last < at) && at > Time::ZERO {
            starts.push(at);
        }
    }
    drop(reader);
    // Each worker takes the frames shown from its start to the next one's.
    let stretch = |from: Option<Time>, to: Option<Time>| -> Result<(Vec<Time>, Vec<[f64; BINS]>)> {
        let threads = match workers {
            1 => 0,
            _ => 1,
        };
        let mut reader = VideoReader::open_with_threads(path, threads)?;
        let (mut times, mut found) = (Vec::new(), Vec::new());
        let mut take = |time: Time, picture: &dukcut_media::VideoFrame| {
            if from.is_none_or(|from| time >= from) {
                times.push(time);
                found.push(histogram(picture));
            }
        };
        if let Some(from) = from {
            let at = reader.frames_around(from)?;
            let (time, picture) = (at.at, at.frame);
            take(time, picture);
        }
        while let Some((time, picture)) = reader.next_frame()? {
            if to.is_some_and(|to| time >= to) {
                break;
            }
            take(time, picture);
        }
        Ok((times, found))
    };
    let bounds: Vec<(Option<Time>, Option<Time>)> = std::iter::once(None)
        .chain(starts.iter().copied().map(Some))
        .zip(starts.iter().copied().map(Some).chain([None]))
        .collect();
    let parts: Vec<Result<_>> = std::thread::scope(|scope| {
        let handles: Vec<_> = bounds
            .iter()
            .map(|&(from, to)| scope.spawn(move || stretch(from, to)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("a scene worker panicked"))
            .collect()
    });
    let (mut times, mut all) = (Vec::new(), Vec::new());
    for part in parts {
        let (part_times, part) = part?;
        times.extend(part_times);
        all.extend(part);
    }
    Ok((times, all))
}

/// The brightness distribution of a picture, from every 8th pixel in each
/// direction: enough to characterize a frame.
pub(crate) fn histogram(picture: &dukcut_media::VideoFrame) -> [f64; BINS] {
    let (width, height, stride) = (
        picture.width() as usize,
        picture.height() as usize,
        picture.stride(0),
    );
    let luma = picture.data(0);
    let mut histogram = [0f64; BINS];
    let mut count = 0.0;
    for row in (0..height).step_by(8) {
        for &value in luma[row * stride..row * stride + width].iter().step_by(8) {
            histogram[value as usize * BINS / 256] += 1.0;
            count += 1.0;
        }
    }
    histogram.iter_mut().for_each(|bin| *bin /= count);
    histogram
}

/// How different two brightness distributions are, from 0 to 1.
fn distance(a: &[f64; BINS], b: &[f64; BINS]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f64>() / 2.0
}

/// The shot changes in frames shown at `times` with these histograms.
pub(crate) fn changes(times: &[Time], histograms: &[[f64; BINS]], threshold: f64) -> Vec<Scene> {
    let seconds: Vec<f64> = times.iter().map(|time| time.as_secs_f64()).collect();
    let cut: Vec<bool> = (0..histograms.len())
        .map(|i| i > 0 && distance(&histograms[i], &histograms[i - 1]) > threshold)
        .collect();
    let mut found: Vec<Scene> = (0..histograms.len())
        .filter(|&i| cut[i])
        .map(|i| Scene {
            time: seconds[i],
            gradual: false,
        })
        .collect();
    // Each frame against the one about half a second before it: the runs
    // of frames far from it.
    let earlier = |i: usize| seconds.partition_point(|&t| t <= seconds[i] - GRADUAL_SPAN + 1e-6);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for i in 0..histograms.len() {
        let before = earlier(i);
        if before == 0 && seconds[i] - seconds[0] < GRADUAL_SPAN - 1e-6 {
            continue;
        }
        let j = before.saturating_sub(1);
        if distance(&histograms[i], &histograms[j]) <= threshold {
            continue;
        }
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == i => *end = i,
            _ => runs.push((i, i)),
        }
    }
    let mut folded = Vec::new();
    for (first, last) in runs {
        if seconds[last] - seconds[first] > GRADUAL_SPAN + LONGEST_GRADUAL {
            continue;
        }
        // The cuts among the frames the run compares: one explains it; a
        // change in several steps is one gradual change.
        let reach = earlier(first).saturating_sub(1);
        let steps: Vec<usize> = (reach + 1..=last).filter(|&i| cut[i]).collect();
        if steps.len() == 1 {
            continue;
        }
        folded.extend(steps.iter().map(|&i| seconds[i]));
        found.push(Scene {
            time: ((seconds[first] + seconds[last] - GRADUAL_SPAN) / 2.0).max(seconds[0]),
            gradual: true,
        });
    }
    found.retain(|scene| scene.gradual || !folded.contains(&scene.time));
    found.sort_by(|a, b| a.time.total_cmp(&b.time));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use dukcut_media::testing::{Tags, Video, write_video};

    #[test]
    fn a_file_decoded_in_stretches_has_every_frame_once_in_order() {
        let path =
            std::env::temp_dir().join(format!("dukcut-stretches-{}.mp4", std::process::id()));
        let video = Video {
            encoder: "libx264",
            format: "yuv420p",
            width: 64,
            height: 64,
            frames: 600,
            gop: 25,
            tags: Tags::default(),
        };
        let written = write_video(&path, &video, |n, frame| {
            frame.data_mut(0).fill((16 + n % 200) as u8);
            frame.data_mut(1).fill(128);
            frame.data_mut(2).fill(128);
        })
        .unwrap();
        if !written {
            return;
        }
        let (times, found) = histograms(&path).unwrap();
        let expected: Vec<Time> = (0..600).map(|n| Time::from_timebase(n, 1, 30)).collect();
        assert_eq!(times, expected);
        for (n, histogram) in found.iter().enumerate() {
            let bin = (16 + n % 200) * BINS / 256;
            assert!(histogram[bin] > 0.99, "frame {n}");
        }
        let _ = std::fs::remove_file(&path);
    }
}
