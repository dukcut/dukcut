//! Lining up two recordings of the same moment by their sound.
//!
//! Two recordings of one scene can sound very different: a camera's mic
//! far away, with the room's echo and noise, and a lavalier close to the
//! mouth. So their samples are not compared directly. Each file is first
//! reduced to how its loudness rises in four frequency bands, 200 times a
//! second (the onsets of syllables, steps, clicks); that is the same in
//! both whatever the gain, noise floor or tone of each, and is kept in
//! `.dukcut/analysis` beside the file. The two are cross-correlated over
//! every offset at once with an FFT, so hour-long files take seconds; the
//! offset with the highest correlation is the match, and how far it
//! stands above the next best one, away from it, is its confidence.
//!
//! That offset is good to a few milliseconds. It is then refined on the
//! sound itself, at 16 kHz, around it: GCC-PHAT (the cross-spectrum of the
//! two stretches, whitened so every frequency counts alike and the room's
//! colouring drops out, back to a correlation whose peak is sharp) gives it
//! to a fraction of a sample. Where the two share more than 20 seconds this
//! is done near the start and near the end of what they share, and the
//! difference between the two is the drift between their clocks.

use std::path::Path;

use anyhow::{Context, Result, bail};
use dukcut_core::Time;
use dukcut_core::sync::Match;
use dukcut_media::AudioReader;

use crate::analyze::{analysis_folder, file_key};
use crate::beats::Fft;

/// Sample rate the bands are measured at.
const RATE: u32 = 8_000;
/// Samples per feature frame: 5 ms, so 200 frames a second.
const HOP: usize = 40;
/// Feature frames per second.
const FRAMES: f64 = RATE as f64 / HOP as f64;
/// The bands, in Hz: their onsets are correlated side by side.
const BANDS: [(f64, f64); 4] = [
    (150.0, 400.0),
    (400.0, 1000.0),
    (1000.0, 2000.0),
    (2000.0, 3500.0),
];
/// Sample rate the offset is refined at.
const FINE_RATE: u32 = 16_000;
/// The frequencies the refining listens to, in Hz.
const FINE_BAND: (f64, f64) = (100.0, 4000.0);
/// How far from the first estimate the refined offset may be, in seconds.
const FINE_REACH: f64 = 0.02;
/// How whitened the cross-spectrum is: 1 is plain PHAT, which lets the
/// bins where one recording has nothing but noise count as much as the
/// rest; a little less keeps the sharp peak and leans on what both hear.
const PHAT: f64 = 0.8;
/// Offsets closer than this to the best match count as the same one when
/// finding the next best, in seconds.
const GUARD: f64 = 0.1;
/// The least shared sound for drift to be measured, in seconds.
const DRIFT_OVERLAP: f64 = 20.0;
/// The longest stretch refined at once, in seconds.
const WINDOW: f64 = 10.0;
/// Changes whenever the features would come out differently.
const FEATURES_VERSION: u32 = 1;

/// The onsets of a file's sound in each band, 200 frames a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Features {
    pub bands: Vec<Vec<f32>>,
    /// Seconds of sound.
    pub duration: f64,
}

/// A two-pole band-pass filter (RBJ's, 0 dB at its centre).
struct BandPass {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl BandPass {
    fn new(low: f64, high: f64, rate: f64) -> Self {
        let centre = (low * high).sqrt();
        let q = centre / (high - low);
        let w = 2.0 * std::f64::consts::PI * centre / rate;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        BandPass {
            b: [alpha / a0, 0.0, -alpha / a0],
            a: [-2.0 * w.cos() / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The sound of `path` from `from` seconds, `seconds` long (or to its end),
/// mixed to mono at `rate`.
fn mono(path: &Path, rate: u32, from: f64, seconds: Option<f64>) -> Result<Vec<f32>> {
    const CHUNK: usize = 8192;
    let mut reader = AudioReader::open(path, rate, Time::from_secs_f64(from.max(0.0)))
        .with_context(|| hint_no_sound(path))?;
    let wanted = seconds.map(|seconds| (seconds * rate as f64).round() as usize);
    let mut out = Vec::new();
    let mut stereo = vec![0f32; CHUNK * 2];
    loop {
        let read = reader.read(&mut stereo)?;
        out.extend(
            stereo[..read * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[left, right]| 0.5 * (left + right)),
        );
        if wanted.is_some_and(|wanted| out.len() >= wanted) {
            out.truncate(wanted.unwrap());
            return Ok(out);
        }
        if read < CHUNK {
            return Ok(out);
        }
    }
}

fn hint_no_sound(path: &Path) -> String {
    format!(
        "cannot hear {}: sync lines files up by their sound, so each needs an audio stream",
        path.display()
    )
}

/// The onsets of the sound of `path` in each band.
pub fn features(path: &Path) -> Result<Features> {
    let samples = mono(path, RATE, 0.0, None)?;
    Ok(features_of(&samples))
}

/// [`features`] of mono samples at [`RATE`].
fn features_of(samples: &[f32]) -> Features {
    let frames = samples.len() / HOP;
    let bands = BANDS
        .iter()
        .map(|&(low, high)| {
            let mut filter = BandPass::new(low, high, RATE as f64);
            let energy: Vec<f64> = samples[..frames * HOP]
                .as_chunks::<HOP>()
                .0
                .iter()
                .map(|hop| {
                    hop.iter()
                        .map(|&x| {
                            let y = filter.run(x as f64);
                            y * y
                        })
                        .sum::<f64>()
                })
                .collect();
            // Over 10 ms, in decibels: the same rise whatever the gain.
            let level: Vec<f64> = (0..frames)
                .map(|n| {
                    let e = energy[n] + if n > 0 { energy[n - 1] } else { 0.0 };
                    (e + 1e-9).ln()
                })
                .collect();
            (0..frames)
                .map(|n| match n >= 2 {
                    true => (level[n] - level[n - 2]).max(0.0) as f32,
                    false => 0.0,
                })
                .collect()
        })
        .collect();
    Features {
        bands,
        duration: samples.len() as f64 / RATE as f64,
    }
}

/// [`features`], kept in `.dukcut/analysis` beside the file under a name
/// made of its path, size and modification time. Also says whether they
/// came from there.
pub fn features_cached(path: &Path) -> Result<(Features, bool)> {
    let folder = analysis_folder(path);
    let key = file_key(path, &format!("sync {FEATURES_VERSION}"))?;
    let entry = folder.join(format!("{key}.sync"));
    if let Ok(bytes) = std::fs::read(&entry)
        && let Some(found) = read_features(&bytes)
    {
        return Ok((found, true));
    }
    let found = features(path)?;
    if std::fs::create_dir_all(&folder).is_ok() {
        let temporary = entry.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&temporary, write_features(&found)).is_ok() {
            let _ = std::fs::rename(&temporary, &entry);
        }
    }
    Ok((found, false))
}

fn write_features(features: &Features) -> Vec<u8> {
    let frames = features.bands.first().map_or(0, Vec::len);
    let mut bytes = Vec::with_capacity(24 + frames * features.bands.len() * 4);
    bytes.extend_from_slice(&features.duration.to_le_bytes());
    bytes.extend_from_slice(&(features.bands.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(frames as u64).to_le_bytes());
    for band in &features.bands {
        for value in band {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

fn read_features(bytes: &[u8]) -> Option<Features> {
    let number = |at: usize| -> Option<[u8; 8]> { bytes.get(at..at + 8)?.try_into().ok() };
    let duration = f64::from_le_bytes(number(0)?);
    let count = u64::from_le_bytes(number(8)?) as usize;
    let frames = u64::from_le_bytes(number(16)?) as usize;
    let values = bytes.get(24..)?;
    if count != BANDS.len() || values.len() != count * frames * 4 {
        return None;
    }
    let all: Vec<f32> = values
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    Some(Features {
        bands: all
            .chunks(frames.max(1))
            .take(count)
            .map(<[f32]>::to_vec)
            .collect(),
        duration,
    })
}

/// A band with its mean taken out and scaled to a deviation of 1; all
/// zero when it never changes.
fn normalized(band: &[f32]) -> Vec<f64> {
    let n = band.len().max(1) as f64;
    let mean = band.iter().map(|&x| x as f64).sum::<f64>() / n;
    let deviation = (band.iter().map(|&x| (x as f64 - mean).powi(2)).sum::<f64>() / n).sqrt();
    match deviation > 1e-12 {
        true => band
            .iter()
            .map(|&x| (x as f64 - mean) / deviation)
            .collect(),
        false => vec![0.0; band.len()],
    }
}

/// The best offset over the whole of two files, in frames (the other
/// begins this many frames into the reference), and how sure it is.
struct Coarse {
    lag: i64,
    confidence: f64,
}

fn coarse(reference: &[Vec<f64>], other: &[Vec<f64>]) -> Option<Coarse> {
    let (na, nb) = (reference[0].len(), other[0].len());
    if na < 2 || nb < 2 {
        return None;
    }
    let size = (na + nb).next_power_of_two();
    let fft = Fft::new(size);
    let (mut sum_re, mut sum_im) = (vec![0.0; size], vec![0.0; size]);
    let (mut ar, mut ai, mut br, mut bi) = (
        vec![0.0; size],
        vec![0.0; size],
        vec![0.0; size],
        vec![0.0; size],
    );
    // Two bands in each transform, one as its real part and one as its
    // imaginary part, told apart again by symmetry.
    let pairs = reference.len().div_ceil(2);
    for pair in 0..pairs {
        let (first, second) = (2 * pair, 2 * pair + 1);
        for (re, im, bands, n) in [
            (&mut ar, &mut ai, reference, na),
            (&mut br, &mut bi, other, nb),
        ] {
            re.fill(0.0);
            im.fill(0.0);
            re[..n].copy_from_slice(&bands[first]);
            if let Some(band) = bands.get(second) {
                im[..n].copy_from_slice(band);
            }
            fft.run(re, im);
        }
        for k in 0..size {
            let m = (size - k) % size;
            // The first band's spectrum is (Z[k] + conj Z[-k]) / 2, the
            // second's (Z[k] - conj Z[-k]) / 2i.
            let split = |re: &[f64], im: &[f64]| {
                (
                    (0.5 * (re[k] + re[m]), 0.5 * (im[k] - im[m])),
                    (0.5 * (im[k] + im[m]), -0.5 * (re[k] - re[m])),
                )
            };
            let (a1, a2) = split(&ar, &ai);
            let (b1, b2) = split(&br, &bi);
            for ((xr, xi), (yr, yi)) in [(a1, b1), (a2, b2)] {
                sum_re[k] += xr * yr + xi * yi;
                sum_im[k] += xi * yr - xr * yi;
            }
        }
    }
    // The inverse, as the forward transform of the conjugate.
    sum_im.iter_mut().for_each(|v| *v = -*v);
    fft.run(&mut sum_re, &mut sum_im);
    // Offsets where the two share at least a few seconds (or half of the
    // shorter one).
    let shortest = na.min(nb);
    let least = ((3.0 * FRAMES) as usize).min(shortest / 2).max(1) as i64;
    let lags: Vec<i64> = (-(nb as i64) + least..=na as i64 - least).collect();
    let score = |lag: i64| sum_re[lag.rem_euclid(size as i64) as usize];
    let scores: Vec<f64> = lags.iter().map(|&lag| score(lag)).collect();
    let (best, &peak) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    let lag = lags[best];
    let guard = (GUARD * FRAMES) as i64;
    let second = lags
        .iter()
        .zip(&scores)
        .filter(|(other, _)| (**other - lag).abs() > guard)
        .map(|(_, &score)| score)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut sorted = scores.clone();
    let middle = sorted.len() / 2;
    let median = *sorted.select_nth_unstable_by(middle, f64::total_cmp).1;
    let mut spread: Vec<f64> = scores.iter().map(|s| (s - median).abs()).collect();
    let mad = *spread.select_nth_unstable_by(middle, f64::total_cmp).1;
    Some(Coarse {
        lag,
        confidence: confidence(peak, second, median, mad),
    })
}

/// How sure a correlation peak is: how far it stands above the next best
/// offset, scaled down where it stands out little from the correlation's
/// spread (as the highest of many unrelated offsets does).
fn confidence(peak: f64, second: f64, median: f64, mad: f64) -> f64 {
    if peak <= median {
        return 0.0;
    }
    let apart = match second.is_finite() {
        true => (1.0 - (second - median).max(0.0) / (peak - median)).clamp(0.0, 1.0),
        false => 1.0,
    };
    let z = (peak - median) / (1.4826 * mad).max(1e-12);
    let standing = ((z - 5.0) / 5.0).clamp(0.0, 1.0);
    apart * standing
}

/// The best offset in frames within `reach` of `around`, from reference
/// frames `from..to` only.
fn local(
    reference: &[Vec<f64>],
    other: &[Vec<f64>],
    from: usize,
    to: usize,
    around: i64,
    reach: i64,
) -> i64 {
    let nb = other[0].len() as i64;
    (around - reach..=around + reach)
        .map(|lag| {
            let score: f64 = reference
                .iter()
                .zip(other)
                .map(|(a, b)| {
                    (from..to)
                        .filter_map(|i| {
                            let j = i as i64 - lag;
                            (0..nb).contains(&j).then(|| a[i] * b[j as usize])
                        })
                        .sum::<f64>()
                })
                .sum();
            (lag, score)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(around, |(lag, _)| lag)
}

/// One moment of both files, refined on the sound of `seconds` from `at`
/// seconds into the reference, given that the other is about `guess`
/// seconds behind there and its clock runs `pace` times the reference's:
/// GCC-PHAT at [`FINE_RATE`]. Gives the reference's and the other's
/// seconds of the middle of the stretch, or `None` without a clear peak.
fn fine(
    reference: &Path,
    other: &Path,
    at: f64,
    seconds: f64,
    guess: f64,
    pace: f64,
) -> Result<Option<(f64, f64)>> {
    let x = mono(reference, FINE_RATE, at, Some(seconds))?;
    let from = at - guess;
    let raw = mono(other, FINE_RATE, from, Some(seconds * pace + 0.01))?;
    // At the reference's pace, by linear interpolation.
    let y: Vec<f32> = match pace == 1.0 {
        true => raw,
        false => (0..x.len())
            .map_while(|k| {
                let place = k as f64 * pace;
                let i = place as usize;
                let part = (place - i as f64) as f32;
                Some(raw.get(i)? * (1.0 - part) + raw.get(i + 1)? * part)
            })
            .collect(),
    };
    let n = x.len().min(y.len());
    if n < FINE_RATE as usize / 2 {
        return Ok(None);
    }
    let size = (2 * n).next_power_of_two();
    let fft = Fft::new(size);
    // Both in one transform: the reference as its real part, the other as
    // its imaginary part, told apart again by symmetry.
    let (mut zr, mut zi) = (vec![0.0; size], vec![0.0; size]);
    // A Hann window, so the edges of the stretch do not count as sound.
    let hann = |k: usize| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / n as f64).cos();
    for k in 0..n {
        zr[k] = x[k] as f64 * hann(k);
        zi[k] = y[k] as f64 * hann(k);
    }
    fft.run(&mut zr, &mut zi);
    let rate = FINE_RATE as f64;
    let (mut gr, mut gi) = (vec![0.0; size], vec![0.0; size]);
    for k in 0..size {
        let hz = k.min(size - k) as f64 * rate / size as f64;
        if !(FINE_BAND.0..=FINE_BAND.1).contains(&hz) {
            continue;
        }
        let m = (size - k) % size;
        // X = (Z[k] + conj Z[-k]) / 2, Y = (Z[k] - conj Z[-k]) / 2i.
        let (xr, xi) = (0.5 * (zr[k] + zr[m]), 0.5 * (zi[k] - zi[m]));
        let (yr, yi) = (0.5 * (zi[k] + zi[m]), -0.5 * (zr[k] - zr[m]));
        let re = xr * yr + xi * yi;
        let im = xi * yr - xr * yi;
        let weight = (re * re + im * im).sqrt().powf(PHAT).max(1e-20);
        gr[k] = re / weight;
        gi[k] = -im / weight;
    }
    fft.run(&mut gr, &mut gi);
    let reach = (FINE_REACH * rate) as i64;
    let at_lag = |lag: i64| gr[lag.rem_euclid(size as i64) as usize];
    let Some(best) = (-reach..=reach).max_by(|a, b| at_lag(*a).total_cmp(&at_lag(*b))) else {
        return Ok(None);
    };
    if at_lag(best) <= 0.0 || best.abs() == reach {
        return Ok(None);
    }
    // Between samples, from the parabola through the peak and its neighbours.
    let (before, peak, after) = (at_lag(best - 1), at_lag(best), at_lag(best + 1));
    let bend = before - 2.0 * peak + after;
    let shift = match bend < 0.0 {
        true => (0.5 * (before - after) / bend).clamp(-0.5, 0.5),
        false => 0.0,
    };
    // Sample n + lag of the reference's stretch is sample n of the other's.
    let middle = n as f64 / 2.0;
    Ok(Some((
        at + (middle + best as f64 + shift) / rate,
        from + middle * pace / rate,
    )))
}

/// The stretch `at..at + seconds` of the reference, first against the
/// features within `reach` seconds of `guess`, then on the sound itself
/// (see [`fine`]), kept inside both files: the reference's and the
/// other's seconds of one moment.
#[allow(clippy::too_many_arguments)]
fn refined(
    paths: (&Path, &Path),
    features: (&[Vec<f64>], &[Vec<f64>]),
    durations: (f64, f64),
    at: f64,
    seconds: f64,
    guess: f64,
    reach: f64,
    pace: f64,
) -> Result<(f64, f64)> {
    let (reference, other) = features;
    let from = (at.max(0.0) * FRAMES) as usize;
    let to = (((at + seconds) * FRAMES) as usize).min(reference[0].len());
    let guess = match reach > 0.0 {
        true => {
            let lag = local(
                reference,
                other,
                from,
                to,
                (guess * FRAMES).round() as i64,
                (reach * FRAMES).ceil() as i64,
            );
            lag as f64 / FRAMES
        }
        false => guess,
    };
    // Inside both files, against this guess.
    let at = at
        .max(guess)
        .min(durations.0 - seconds)
        .min(guess + durations.1 / pace - seconds)
        .max(0.0);
    Ok(fine(paths.0, paths.1, at, seconds, guess, pace)?.unwrap_or((at, at - guess)))
}

/// How the sound of `other` lines up with that of `reference`.
pub fn align(reference: &Path, other: &Path) -> Result<Match> {
    let (a, _) = features_cached(reference)?;
    let (b, _) = features_cached(other)?;
    align_features(reference, other, &a, &b)
}

fn align_features(reference: &Path, other: &Path, a: &Features, b: &Features) -> Result<Match> {
    if a.duration < 0.5 || b.duration < 0.5 {
        bail!(
            "{} is too short to sync by its sound: it needs at least half a second",
            match a.duration < 0.5 {
                true => reference,
                false => other,
            }
            .display()
        );
    }
    let na: Vec<Vec<f64>> = a.bands.iter().map(|band| normalized(band)).collect();
    let nb: Vec<Vec<f64>> = b.bands.iter().map(|band| normalized(band)).collect();
    let Some(found) = coarse(&na, &nb) else {
        bail!(
            "{} and {} have too little sound to sync",
            reference.display(),
            other.display()
        );
    };
    let guess = found.lag as f64 / FRAMES;
    let durations = (a.duration, b.duration);
    let shared = |offset: f64| (a.duration.min(offset + b.duration) - offset.max(0.0)).max(0.0);
    let overlap = shared(guess);
    let mut answer = Match {
        offset: guess,
        confidence: found.confidence,
        drift_ppm: None,
        overlap,
        reference_duration: a.duration,
        duration: b.duration,
    };
    // Not worth refining what does not match.
    if found.confidence < 0.1 || overlap < 0.5 {
        return Ok(answer);
    }
    let start = guess.max(0.0);
    let paths = (reference, other);
    let features = (na.as_slice(), nb.as_slice());
    if overlap >= DRIFT_OVERLAP {
        let seconds = WINDOW.min(overlap / 4.0);
        // Up to 500 ppm over what is shared, either way.
        let reach = (overlap * 500e-6).max(0.05);
        let margin = (overlap * 0.01).min(2.0);
        let ats = [start + margin, start + overlap - margin - seconds];
        // Once at the same pace, then at the pace that finds, so that the
        // drift within each stretch does not blur its peak.
        let mut pace = 1.0;
        let mut offset = guess;
        for pass in 0..2 {
            let mut moments = [(0.0, 0.0); 2];
            for (moment, &at) in moments.iter_mut().zip(&ats) {
                // How far behind the other is at `at`, by what was found.
                let behind = at - (at - offset) * pace;
                let reach = if pass == 0 { reach } else { 0.0 };
                *moment = refined(paths, features, durations, at, seconds, behind, reach, pace)?;
            }
            let [(ta1, tb1), (ta2, tb2)] = moments;
            pace = (tb2 - tb1) / (ta2 - ta1);
            offset = ta1 - tb1 / pace;
        }
        answer.drift_ppm = Some((pace - 1.0) * 1e6);
        answer.offset = offset;
    } else {
        let seconds = WINDOW.min(overlap);
        let at = start + (overlap - seconds) / 2.0;
        let (ta, tb) = refined(paths, features, durations, at, seconds, guess, 0.05, 1.0)?;
        answer.offset = ta - tb;
    }
    answer.overlap = shared(answer.offset);
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_survive_being_kept() {
        let samples: Vec<f32> = (0..RATE as usize)
            .map(|n| ((n * 7919) % 101) as f32 / 101.0 - 0.5)
            .collect();
        let found = features_of(&samples);
        assert_eq!(read_features(&write_features(&found)), Some(found));
        assert_eq!(read_features(&[1, 2, 3]), None);
    }
}
