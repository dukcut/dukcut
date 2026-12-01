//! Broadband noise reduction of a clip's sound: a short-time Fourier
//! transform, a gain per frequency, overlap-add back.
//!
//! The noise is a power spectrum measured once on the clip's whole source
//! (its quietest tenth, or a stretch the project names), kept in
//! `.dukcut/analysis` next to it, so a clip sounds the same wherever the
//! render starts and however it is trimmed or moved. Each frame's gain per
//! frequency is a Wiener gain from the decision-directed estimate of the
//! signal-to-noise ratio (Ephraim and Malah, 1984): the previous frame's
//! cleaned power weighs 98% against what this frame adds above the noise,
//! which keeps lone noise peaks from popping up as "musical noise". The
//! noise is over-estimated by `1 + amount`, the gains are smoothed across
//! neighbouring frequencies and never go below a floor of `amount × 40` dB
//! down, so what is left of the noise stays a quieter, even hiss.
//!
//! Frames are Hann-windowed, 1024 samples at 48 kHz (about 21 ms), and
//! overlap by 75%; both channels go through one complex transform and get
//! the same gains, so the stereo image stays put. The output is late by
//! [`Denoiser::latency`]: [`Cleaned`] reads that much further ahead of the
//! clip and drops it, so what comes out lines up with the source to the
//! sample.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use dukcut_core::Time;
use dukcut_media::{AudioReader, Tap};

use crate::analyze::{analysis_folder, file_key, keep};
use crate::beats::Fft;

/// How much the previous frame's cleaned power counts in the estimate of
/// this frame's signal-to-noise ratio.
const SMOOTHING: f64 = 0.98;
/// Decibels the noise comes down by at most, at `amount` 1.
const MOST_DB: f64 = 40.0;
/// The share of a source's frames, its quietest, that the noise is
/// measured on.
const QUIETEST: f64 = 0.1;
/// Frames whose mean square is below this (−100 dBFS) are digital silence,
/// not noise.
const SILENT: f64 = 1e-10;
/// Frames read before the clip's first sample, so that its first frames
/// have sound before them as they do in the middle of the source.
const PREROLL_FRAMES: usize = 4;

/// Frame length at `rate` Hz: a power of two of about 20 ms.
fn size(rate: u32) -> usize {
    (rate as usize / 50).next_power_of_two().max(64)
}

/// The periodic Hann window: with a hop of a quarter of its length, its
/// squares overlap to exactly 1.5 everywhere.
fn hann(size: usize) -> Vec<f64> {
    (0..size)
        .map(|n| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / size as f64).cos())
        .collect()
}

/// The power of each frequency 0..=size/2, the mean of both channels, of
/// `re` and `im` after one transform of the left channel as the real part
/// and the right as the imaginary part.
fn powers(re: &[f64], im: &[f64], out: &mut [f64]) {
    let size = re.len();
    for (k, power) in out.iter_mut().enumerate() {
        let mirror = (size - k) % size;
        *power =
            (re[k] * re[k] + im[k] * im[k] + re[mirror] * re[mirror] + im[mirror] * im[mirror])
                / 4.0;
    }
}

/// Changes whenever [`estimate`] gives another answer for the same file.
const PROFILE_VERSION: u32 = 1;

/// The noise of each source, by its cache key, measured once per run.
static PROFILES: Mutex<BTreeMap<String, Arc<Vec<f64>>>> = Mutex::new(BTreeMap::new());

/// The power spectrum of the noise in `path`, as heard at `rate` Hz with
/// frames of [`size`]: of the stretch `profile` (seconds of the file), or
/// of the quietest tenth of it. Kept next to the file under a name made of
/// its path, size and modification time.
pub(crate) fn profile(
    path: &Path,
    tap: Tap,
    rate: u32,
    profile: Option<[f64; 2]>,
) -> Result<Arc<Vec<f64>>> {
    let mut what = format!("noise {PROFILE_VERSION} {rate} {profile:?}");
    // The sound the clip plays of the file, when it is not the main
    // stream as it is.
    if tap != Tap::default() {
        what.push_str(&format!(" {tap:?}"));
    }
    let key = file_key(path, &what)?;
    if let Some(found) = PROFILES.lock().unwrap().get(&key) {
        return Ok(found.clone());
    }
    let folder = analysis_folder(path);
    let entry = folder.join(format!("{key}.json"));
    let bins = size(rate) / 2 + 1;
    // As bits, so the numbers come back exactly.
    let kept = std::fs::read_to_string(&entry)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<u64>>(&text).ok())
        .filter(|bits| bits.len() == bins)
        .map(|bits| bits.into_iter().map(f64::from_bits).collect());
    let found = match kept {
        Some(found) => found,
        None => {
            let found = estimate(path, tap, rate, profile)?;
            let bits: Vec<u64> = found.iter().map(|power| power.to_bits()).collect();
            keep(&folder, &entry, &serde_json::to_string(&bits)?);
            found
        }
    };
    let found = Arc::new(found);
    PROFILES.lock().unwrap().insert(key, found.clone());
    Ok(found)
}

/// Measures the noise of `path`: frames of half-overlapping windows, each
/// sorted by its level into steps of 1 dB, and the mean spectrum of the
/// quietest steps that together hold a tenth of the frames (digital silence
/// left out). With `profile`, the mean spectrum of every frame in it.
fn estimate(path: &Path, tap: Tap, rate: u32, profile: Option<[f64; 2]>) -> Result<Vec<f64>> {
    let size = size(rate);
    let hop = size / 2;
    let bins = size / 2 + 1;
    let window = hann(size);
    let fft = Fft::new(size);
    let start = profile.map_or(0.0, |[start, _]| start);
    let mut left = profile.map(|[start, end]| ((end - start) * rate as f64).round() as usize);
    let mut reader = AudioReader::tapped(path, tap, rate, Time::from_secs_f64(start))?;
    // Sums of spectra and counts of frames, by level from -100 dB up.
    let mut steps: Vec<(Vec<f64>, usize)> = vec![(Vec::new(), 0); 101];
    let mut all = (vec![0.0; bins], 0usize);
    let (mut frame, mut chunk) = (vec![0f32; size * 2], vec![0f32; hop * 2]);
    let (mut re, mut im, mut power) = (vec![0.0; size], vec![0.0; size], vec![0.0; bins]);
    let mut filled = 0;
    loop {
        let wanted = left.map_or(hop, |left| left.min(hop));
        let read = match wanted {
            0 => 0,
            _ => reader.read(&mut chunk[..wanted * 2])?,
        };
        if let Some(left) = &mut left {
            *left -= read;
        }
        frame.copy_within(read * 2.., 0);
        frame[(size - read) * 2..].copy_from_slice(&chunk[..read * 2]);
        filled += read;
        if read < hop || filled < size {
            if read < wanted || wanted == 0 {
                break;
            }
            continue;
        }
        let mut square = 0.0;
        for (n, pair) in frame.as_chunks::<2>().0.iter().enumerate() {
            let [l, r] = pair.map(f64::from);
            square += (l * l + r * r) / 2.0;
            re[n] = l * window[n];
            im[n] = r * window[n];
        }
        let square = square / size as f64;
        fft.run(&mut re, &mut im);
        powers(&re, &im, &mut power);
        if profile.is_some() {
            all.0.iter_mut().zip(&power).for_each(|(sum, p)| *sum += p);
            all.1 += 1;
        } else if square >= SILENT {
            let step = ((10.0 * square.log10()).floor() + 100.0).clamp(0.0, 100.0) as usize;
            let (sum, count) = &mut steps[step];
            if sum.is_empty() {
                sum.resize(bins, 0.0);
            }
            sum.iter_mut().zip(&power).for_each(|(sum, p)| *sum += p);
            *count += 1;
        }
    }
    if profile.is_none() {
        let total: usize = steps.iter().map(|(_, count)| count).sum();
        let wanted = ((total as f64 * QUIETEST).ceil() as usize).max(1);
        for (sum, count) in steps {
            if all.1 >= wanted {
                break;
            }
            if count > 0 {
                all.0.iter_mut().zip(&sum).for_each(|(all, s)| *all += s);
                all.1 += count;
            }
        }
    } else if all.1 == 0 {
        let [start, end] = profile.unwrap_or_default();
        bail!(
            "audio.denoise.profile [{start}, {end}] holds less than {:.3} s of {}: name a stretch inside the source",
            size as f64 / rate as f64,
            path.display()
        );
    }
    let count = all.1.max(1) as f64;
    Ok(all.0.into_iter().map(|sum| sum / count).collect())
}

/// Takes the noise out of interleaved stereo, one hop of a quarter frame
/// at a time.
pub(crate) struct Denoiser {
    size: usize,
    hop: usize,
    fft: Fft,
    window: Vec<f64>,
    /// The noise's power per frequency, over-estimated by `1 + amount`.
    noise: Vec<f64>,
    floor: f64,
    /// The last `size` samples in, per channel; the newest `filled` of the
    /// last hop are still coming in.
    frame: [Vec<f64>; 2],
    filled: usize,
    /// Overlap-added output, per channel; its first hop is finished.
    sum: [Vec<f64>; 2],
    /// Cleaned power per frequency of the last frame.
    clean: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    power: Vec<f64>,
    gains: Vec<f64>,
}

impl Denoiser {
    /// `amount` from 0 to 1 (exclusive of 0, which leaves the sound alone
    /// and so is not run); `noise` from [`profile`] at the same `rate`.
    pub fn new(rate: u32, amount: f64, noise: &[f64]) -> Self {
        let size = size(rate);
        let bins = size / 2 + 1;
        assert_eq!(noise.len(), bins, "a noise profile of another size");
        let over = 1.0 + amount;
        Denoiser {
            size,
            hop: size / 4,
            fft: Fft::new(size),
            window: hann(size),
            noise: noise
                .iter()
                .map(|power| (power * over).max(1e-30))
                .collect(),
            floor: 10f64.powf(-MOST_DB * amount / 20.0),
            frame: [vec![0.0; size], vec![0.0; size]],
            filled: 0,
            sum: [vec![0.0; size], vec![0.0; size]],
            clean: vec![0.0; bins],
            re: vec![0.0; size],
            im: vec![0.0; size],
            power: vec![0.0; bins],
            gains: vec![0.0; bins],
        }
    }

    /// How many samples the output lags the input.
    pub fn latency(&self) -> usize {
        self.size - self.hop
    }

    /// Takes interleaved stereo `input` and appends to `out` every sample
    /// it finishes: one hop each time a hop has come in, `latency()` late,
    /// the first standing for the silence before the input began.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let start = self.size - self.hop;
        for &[left, right] in input.as_chunks::<2>().0 {
            self.frame[0][start + self.filled] = left as f64;
            self.frame[1][start + self.filled] = right as f64;
            self.filled += 1;
            if self.filled == self.hop {
                self.run(out);
                self.filled = 0;
            }
        }
    }

    fn run(&mut self, out: &mut Vec<f32>) {
        let (size, hop) = (self.size, self.hop);
        for n in 0..size {
            self.re[n] = self.frame[0][n] * self.window[n];
            self.im[n] = self.frame[1][n] * self.window[n];
        }
        self.fft.run(&mut self.re, &mut self.im);
        powers(&self.re, &self.im, &mut self.power);
        let bins = self.power.len();
        for k in 0..bins {
            let posterior = self.power[k] / self.noise[k];
            let prior = SMOOTHING * self.clean[k] / self.noise[k]
                + (1.0 - SMOOTHING) * (posterior - 1.0).max(0.0);
            self.gains[k] = prior / (1.0 + prior);
        }
        // Smoothed across neighbouring frequencies, then held above the floor.
        let mut before = self.gains[0];
        for k in 0..bins {
            let here = self.gains[k];
            let after = self.gains[(k + 1).min(bins - 1)];
            let gain = (0.25 * before + 0.5 * here + 0.25 * after).max(self.floor);
            before = here;
            self.gains[k] = gain;
            self.clean[k] = gain * gain * self.power[k];
        }
        for k in 0..size {
            let gain = self.gains[k.min(size - k)];
            // The inverse transform as a forward one of the conjugate.
            self.re[k] *= gain;
            self.im[k] *= -gain;
        }
        self.fft.run(&mut self.re, &mut self.im);
        // 1.5 for the overlapping squared windows, `size` for the transform.
        let scale = 1.0 / (1.5 * size as f64);
        for n in 0..size {
            let w = self.window[n] * scale;
            self.sum[0][n] += self.re[n] * w;
            self.sum[1][n] -= self.im[n] * w;
        }
        for n in 0..hop {
            out.extend([self.sum[0][n] as f32, self.sum[1][n] as f32]);
        }
        for channel in 0..2 {
            self.sum[channel].copy_within(hop.., 0);
            self.sum[channel][size - hop..].fill(0.0);
            self.frame[channel].copy_within(hop.., 0);
        }
    }
}

/// A clip's sound read through a [`Denoiser`], lined up with it: it reads
/// `latency()` samples ahead and drops what stands for before the clip.
pub(crate) struct Cleaned {
    denoiser: Denoiser,
    /// Samples out still to drop.
    skip: usize,
    ready: VecDeque<f32>,
    /// Samples read of the clip itself, and handed out.
    read: u64,
    handed: u64,
    ended: bool,
    scratch: Vec<f32>,
    made: Vec<f32>,
}

impl Cleaned {
    /// Starts with `preroll` (interleaved stereo), the source just before
    /// the clip's first sample; silence where there is none.
    pub fn new(denoiser: Denoiser, preroll: &[f32]) -> Self {
        let skip = preroll.len() / 2 + denoiser.latency();
        let mut cleaned = Cleaned {
            denoiser,
            skip,
            ready: VecDeque::new(),
            read: 0,
            handed: 0,
            ended: false,
            scratch: Vec::new(),
            made: Vec::new(),
        };
        cleaned.feed(preroll);
        cleaned
    }

    /// How many samples to read before a clip: a few frames.
    pub fn preroll(rate: u32) -> usize {
        PREROLL_FRAMES * size(rate)
    }

    fn feed(&mut self, input: &[f32]) {
        self.made.clear();
        self.denoiser.push(input, &mut self.made);
        let dropped = (self.skip * 2).min(self.made.len());
        self.skip -= dropped / 2;
        self.ready.extend(&self.made[dropped..]);
    }

    /// Fills `out` (silent, interleaved stereo) with the next cleaned
    /// samples, reading the clip's sound through `pull` (which fills its
    /// silent buffer and gives how many samples it read, fewer once the
    /// source ends), and gives how many it filled.
    pub fn read(
        &mut self,
        out: &mut [f32],
        mut pull: impl FnMut(&mut [f32]) -> Result<usize>,
    ) -> Result<usize> {
        let wanted = out.len() / 2;
        loop {
            let owed = (self.read - self.handed) as usize;
            let have = self.ready.len() / 2;
            if have >= wanted.min(owed) && (have >= wanted || self.ended) {
                break;
            }
            self.scratch.clear();
            self.scratch.resize(out.len(), 0.0);
            let read = match self.ended {
                true => 0,
                false => pull(&mut self.scratch)?,
            };
            self.read += read as u64;
            self.ended |= read < wanted;
            // After the end, silence pushes the last samples through.
            let fed = match self.ended {
                true => self.scratch.len().max(2 * self.denoiser.hop),
                false => read * 2,
            };
            self.scratch.resize(fed, 0.0);
            self.scratch[read * 2..].fill(0.0);
            let input = std::mem::take(&mut self.scratch);
            self.feed(&input);
            self.scratch = input;
        }
        let count = wanted
            .min(self.ready.len() / 2)
            .min((self.read - self.handed) as usize);
        for (out, sample) in out.iter_mut().zip(self.ready.drain(..count * 2)) {
            *out = sample;
        }
        self.handed += count as u64;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    #[test]
    fn with_no_noise_the_sound_comes_out_as_it_went_in_one_latency_late() {
        let bins = size(RATE) / 2 + 1;
        let mut denoiser = Denoiser::new(RATE, 0.5, &vec![0.0; bins]);
        let latency = denoiser.latency();
        let input: Vec<f32> = (0..RATE as usize / 4)
            .flat_map(|n| {
                let t = n as f64 / RATE as f64;
                [
                    (0.5 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()) as f32,
                    ((n % 97) as f32 / 97.0 - 0.5) * 0.3,
                ]
            })
            .collect();
        let mut out = Vec::new();
        for part in input.chunks(2 * 333) {
            denoiser.push(part, &mut out);
        }
        assert!(out[..latency * 2].iter().all(|s| s.abs() < 1e-6));
        for (n, (out, wanted)) in out[latency * 2..].iter().zip(&input).enumerate() {
            assert!((out - wanted).abs() < 1e-5, "sample {n}: {out} vs {wanted}");
        }
    }

    #[test]
    fn cleaned_sound_lines_up_and_ends_with_its_source() {
        let bins = size(RATE) / 2 + 1;
        let source: Vec<f32> = (0..3000).flat_map(|n| [n as f32 * 1e-4, 0.0]).collect();
        let preroll = vec![0.0; 2 * 100];
        let mut cleaned = Cleaned::new(Denoiser::new(RATE, 0.5, &vec![0.0; bins]), &preroll);
        let mut at = 0;
        let mut got = Vec::new();
        loop {
            let mut out = vec![0.0; 2 * 1600];
            let count = cleaned
                .read(&mut out, |buffer| {
                    let take = (source.len() - at).min(buffer.len());
                    buffer[..take].copy_from_slice(&source[at..at + take]);
                    at += take;
                    Ok(take / 2)
                })
                .unwrap();
            got.extend_from_slice(&out[..count * 2]);
            if count < 1600 {
                break;
            }
        }
        assert_eq!(got.len(), source.len());
        for (found, wanted) in got.iter().zip(&source) {
            assert!((found - wanted).abs() < 1e-5);
        }
    }
}
