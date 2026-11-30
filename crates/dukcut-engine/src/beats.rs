//! Finding the rhythm of a sound: onsets, tempo, beats and bars.
//!
//! 1. **Onset envelope.** The sound, mixed to mono at 22 050 Hz, is cut
//!    into Hann windows of 1024 samples every 128 (5.8 ms). Each window's
//!    spectrum is summed into about 30 bands a quarter octave wide,
//!    log-compressed, and the envelope is how much the bands grew since
//!    the previous window (spectral flux): high where something starts.
//! 2. **Onsets** are its peaks above the local average, with a strength
//!    relative to the file's strongest; an **accent** is an onset where
//!    the sound gets much louder and stays so (the next second at least
//!    4 dB above the two before): a drop, a new section, the music
//!    coming in.
//! 3. **Tempo.** The envelope's autocorrelation over 8 s windows, every
//!    2 s, averaged; each lag is scored with half its double's
//!    correlation (so a pulse is preferred to its half) and a prior
//!    centred on 120 BPM, which settles octave errors. Each window's own
//!    best lag near the overall one gives the local tempo, so a tempo
//!    that drifts is followed.
//! 4. **Beats** by dynamic programming (Ellis 2007): the best chain of
//!    moments that sit on onsets and are spaced by the local beat period,
//!    penalized by how far each gap strays from it. Beats in silence at
//!    the edges are dropped.
//! 5. **Bars** when one beat in every 4 (or 3) is clearly and
//!    consistently stronger; otherwise none are reported.
//!
//! Everything runs in one thread, in a fixed order, with fixed sizes, so
//! the same samples give the same answer. Only `sin`/`cos` (for the FFT
//! twiddles and the window), `ln`, `exp` and `sqrt` come from the
//! platform's math library.

use dukcut_core::beats::{Beat, Onset, Rhythm};

/// The sample rate the sound is analyzed at.
pub const RATE: u32 = 22_050;
const WINDOW: usize = 1024;
const HOP: usize = 128;
/// Envelope values per second.
const FPS: f64 = RATE as f64 / HOP as f64;
/// Seconds from where the envelope peaks for an onset to the onset
/// itself: the flux rises as a sound enters the window, before the
/// window's middle reaches it (measured on clicks and tones).
const LATENCY: f64 = 0.013;

/// Below this confidence there is no steady pulse to report.
pub const MIN_CONFIDENCE: f64 = 0.1;

/// Takes mono samples at [`RATE`] in pieces, keeping only the onset
/// envelope, so memory does not grow with the sound but by 4 bytes per
/// 5.8 ms of it.
pub struct Analyzer {
    fft: Fft,
    window: Vec<f64>,
    /// Bin ranges of the bands.
    bands: Vec<(usize, usize)>,
    /// Samples not yet consumed; the next window starts at `offset`.
    pending: Vec<f32>,
    offset: usize,
    previous: Vec<f64>,
    flux: Vec<f32>,
    /// Mean square of the samples around each frame's time.
    energy: Vec<f32>,
    samples: u64,
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Self {
        let window = (0..WINDOW)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / WINDOW as f64).cos())
            .collect();
        // Quarter-octave bands from 30 Hz, merged where bins are coarser.
        let bin = |hz: f64| (hz * WINDOW as f64 / RATE as f64).round() as usize;
        let mut edges: Vec<usize> = Vec::new();
        let mut hz = 30.0;
        while hz < RATE as f64 / 2.0 {
            let b = bin(hz).max(1);
            if edges.last() != Some(&b) {
                edges.push(b);
            }
            hz *= 2f64.powf(0.25);
        }
        if edges.last() != Some(&(WINDOW / 2)) {
            edges.push(WINDOW / 2);
        }
        let bands: Vec<(usize, usize)> = edges.windows(2).map(|e| (e[0], e[1])).collect();
        Analyzer {
            fft: Fft::new(WINDOW),
            window,
            previous: vec![0.0; bands.len()],
            bands,
            // Windows are centred on their time: the first on 0.
            pending: vec![0.0; WINDOW / 2],
            offset: 0,
            flux: Vec::new(),
            energy: Vec::new(),
            samples: 0,
            re: vec![0.0; WINDOW],
            im: vec![0.0; WINDOW],
        }
    }

    /// Adds the next mono samples.
    pub fn push(&mut self, samples: &[f32]) {
        self.samples += samples.len() as u64;
        self.pending.extend_from_slice(samples);
        self.run();
    }

    fn run(&mut self) {
        while self.pending.len() - self.offset >= WINDOW {
            self.frame();
            self.offset += HOP;
        }
        self.pending.drain(..self.offset);
        self.offset = 0;
    }

    fn frame(&mut self) {
        let frame = &self.pending[self.offset..self.offset + WINDOW];
        let middle = &frame[(WINDOW - HOP) / 2..(WINDOW + HOP) / 2];
        let energy = middle.iter().map(|&x| x as f64 * x as f64).sum::<f64>() / HOP as f64;
        self.energy.push(energy as f32);
        for ((re, im), (&x, &w)) in self
            .re
            .iter_mut()
            .zip(self.im.iter_mut())
            .zip(frame.iter().zip(&self.window))
        {
            *re = x as f64 * w;
            *im = 0.0;
        }
        self.fft.run(&mut self.re, &mut self.im);
        // A full-scale sine has magnitude 1.
        let scale = 4.0 / (WINDOW as f64 * WINDOW as f64);
        let mut flux = 0.0;
        for (band, previous) in self.bands.iter().zip(self.previous.iter_mut()) {
            let power: f64 = (band.0..band.1)
                .map(|k| self.re[k] * self.re[k] + self.im[k] * self.im[k])
                .sum();
            let level = (1.0 + 1000.0 * (power * scale).sqrt()).ln();
            flux += (level - *previous).max(0.0);
            *previous = level;
        }
        // Windows that reach back before the first sample see the sound
        // come in from silence however it starts: no onset there.
        let flux = match self.flux.len() < WINDOW / 2 / HOP {
            true => 0.0,
            false => flux / self.bands.len() as f64,
        };
        self.flux.push(flux as f32);
    }

    /// The rhythm of everything pushed.
    pub fn finish(mut self) -> Rhythm {
        // Windows until the one centred past the last sample.
        let frames = self.samples as usize / HOP + 1;
        while self.flux.len() < frames {
            self.pending.resize(self.pending.len() + WINDOW, 0.0);
            self.run();
        }
        self.flux.truncate(frames);
        self.energy.truncate(frames);
        let envelope: Vec<f64> = self.flux.iter().map(|&v| v as f64).collect();
        let energy: Vec<f64> = self.energy.iter().map(|&v| v as f64).collect();
        rhythm(&envelope, &energy, self.samples as f64 / RATE as f64)
    }
}

/// The rhythm of mono samples at [`RATE`].
pub fn analyze(samples: &[f32]) -> Rhythm {
    let mut analyzer = Analyzer::new();
    for chunk in samples.chunks(8192) {
        analyzer.push(chunk);
    }
    analyzer.finish()
}

/// An in-place radix-2 FFT of one size.
pub(crate) struct Fft {
    twiddles: Vec<(f64, f64)>,
    reversed: Vec<usize>,
}

impl Fft {
    pub(crate) fn new(size: usize) -> Self {
        let bits = size.trailing_zeros();
        let twiddles = (0..size / 2)
            .map(|k| {
                let angle = -2.0 * std::f64::consts::PI * k as f64 / size as f64;
                (angle.cos(), angle.sin())
            })
            .collect();
        let reversed = (0..size)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        Fft { twiddles, reversed }
    }

    pub(crate) fn run(&self, re: &mut [f64], im: &mut [f64]) {
        let n = re.len();
        for (i, &j) in self.reversed.iter().enumerate() {
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut size = 2;
        while size <= n {
            let half = size / 2;
            let step = n / size;
            for start in (0..n).step_by(size) {
                for k in 0..half {
                    let (wr, wi) = self.twiddles[k * step];
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            size *= 2;
        }
    }
}

/// Seconds of envelope frame `frame` (fractional).
fn seconds(frame: f64) -> f64 {
    ((frame / FPS + LATENCY).max(0.0) * 1000.0).round() / 1000.0
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Where the peak near `at` really is, between frames: the vertex of the
/// parabola through it and its neighbours.
fn refine(values: &[f64], at: usize) -> f64 {
    if at == 0 || at + 1 >= values.len() {
        return at as f64;
    }
    let (a, b, c) = (values[at - 1], values[at], values[at + 1]);
    let bend = a - 2.0 * b + c;
    if bend >= 0.0 {
        return at as f64;
    }
    at as f64 + (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() % 2 {
        1 => values[middle],
        _ => (values[middle - 1] + values[middle]) / 2.0,
    }
}

fn percentile(values: &mut [f64], fraction: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let at = ((values.len() - 1) as f64 * fraction).round() as usize;
    values[at]
}

/// The rhythm of a sound `duration` seconds long from its onset envelope
/// `o` and its `energy` at the same frames.
fn rhythm(o: &[f64], energy: &[f64], duration: f64) -> Rhythm {
    let peak = o.iter().copied().fold(0.0, f64::max);
    let mut found = Rhythm {
        duration: (duration * 1000.0).round() / 1000.0,
        ..Rhythm::default()
    };
    if peak <= 1e-6 {
        return found;
    }
    found.onsets = onsets(o, energy, peak);
    let Some(tempo) = tempo(o) else {
        return found;
    };
    found.confidence = round2(tempo.confidence.clamp(0.0, 1.0));
    if tempo.confidence < MIN_CONFIDENCE {
        return found;
    }
    let beats = track(o, &tempo);
    if beats.len() < 4 {
        return found;
    }
    // The tempo is what the beats keep: the median of their spacing,
    // between beats that follow each other.
    let times: Vec<f64> = beats.iter().map(|&b| b / FPS).collect();
    let gaps: Vec<f64> = times
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|gap| *gap < 1.5 * tempo.period / FPS)
        .collect();
    if gaps.is_empty() {
        return found;
    }
    let bpm = 60.0 / median(&mut gaps.clone());
    found.tempo = Some(round2(bpm));
    // Local tempo, over 8 beats at a time.
    if gaps.len() >= 16 {
        let mut local: Vec<f64> = gaps
            .windows(8)
            .map(|run| 60.0 / median(&mut run.to_vec()))
            .collect();
        let (low, high) = (percentile(&mut local, 0.1), percentile(&mut local, 0.9));
        if (high - low) / bpm > 0.04 {
            found.tempo_range = Some([round2(low), round2(high)]);
        }
    }
    let strengths: Vec<f64> = beats
        .iter()
        .map(|&b| {
            let at = b.round() as usize;
            let from = at.saturating_sub(3);
            let to = (at + 4).min(o.len());
            o[from..to].iter().copied().fold(0.0, f64::max)
        })
        .collect();
    let bars = bars(&strengths);
    found.meter = bars.map(|(meter, _)| meter as u32);
    found.beats = beats
        .iter()
        .zip(&strengths)
        .enumerate()
        .map(|(index, (&frame, &strength))| {
            let (bar, position) = match bars {
                Some((meter, phase)) => {
                    // Bar 1 starts at the first downbeat.
                    let shifted = index as i64 - phase as i64;
                    let bar = shifted.div_euclid(meter as i64) + 1;
                    let position = shifted.rem_euclid(meter as i64) + 1;
                    (Some(bar.max(0) as u32), Some(position as u32))
                }
                None => (None, None),
            };
            Beat {
                time: seconds(frame),
                strength: round2(strength / peak),
                bar,
                position,
            }
        })
        .collect();
    found
}

/// Peaks of the envelope above its local average.
fn onsets(o: &[f64], energy: &[f64], peak: f64) -> Vec<Onset> {
    // In frames: 30 ms to either side must be lower, the average is over
    // 100 ms before to 70 ms after, and onsets are at least 50 ms apart.
    const AROUND: usize = 5;
    const BEFORE: usize = 17;
    const AFTER: usize = 12;
    const APART: usize = 9;
    const DELTA: f64 = 0.06;
    let n: Vec<f64> = o.iter().map(|v| v / peak).collect();
    let mut found: Vec<(f64, f64)> = Vec::new();
    let mut last: Option<usize> = None;
    for t in 0..n.len() {
        let value = n[t];
        if value < 0.05 {
            continue;
        }
        let (from, to) = (t.saturating_sub(AROUND), (t + AROUND + 1).min(n.len()));
        // The first of equal values counts.
        if n[from..t].iter().any(|v| *v >= value) || n[t + 1..to].iter().any(|v| *v > value) {
            continue;
        }
        let (from, to) = (t.saturating_sub(BEFORE), (t + AFTER + 1).min(n.len()));
        let mean = n[from..to].iter().sum::<f64>() / (to - from) as f64;
        if value < mean + DELTA {
            continue;
        }
        if last.is_some_and(|last| t - last < APART) {
            continue;
        }
        last = Some(t);
        found.push((refine(&n, t), value));
    }
    let accents = accents(&found, energy);
    found
        .into_iter()
        .zip(accents)
        .map(|((at, strength), accent)| Onset {
            time: seconds(at),
            strength: round2(strength),
            accent,
        })
        .collect()
}

/// Which of the `onsets` (frame, strength) are accents: where the sound
/// gets much louder (the next second at least 4 dB above the two before)
/// and stays loud, as at a drop, a new section or the music coming in.
/// When several are close, the one that rises most within 2 s.
fn accents(onsets: &[(f64, f64)], energy: &[f64]) -> Vec<bool> {
    const RISE_DB: f64 = 4.0;
    let mut sums = vec![0.0; energy.len() + 1];
    for (i, e) in energy.iter().enumerate() {
        sums[i + 1] = sums[i] + e;
    }
    let mean = |from: f64, to: f64| {
        let from = (from.max(0.0) as usize).min(energy.len());
        let to = (to.max(0.0) as usize).min(energy.len());
        match to > from {
            true => (sums[to] - sums[from]) / (to - from) as f64,
            false => 0.0,
        }
    };
    // Loud enough to matter: within 30 dB of the loudest second.
    let second = FPS as usize;
    let loudest = (0..energy.len().saturating_sub(second).max(1))
        .step_by(second / 4)
        .map(|start| mean(start as f64, (start + second) as f64))
        .fold(0.0, f64::max);
    let rises: Vec<Option<f64>> = onsets
        .iter()
        .map(|&(at, strength)| {
            let before = mean(at - 2.0 * FPS, at - 0.05 * FPS);
            let after = mean(at, at + FPS);
            let rise = 10.0 * ((after + 1e-12) / (before + 1e-12)).log10();
            (strength >= 0.3 && rise >= RISE_DB && after >= loudest * 1e-3).then_some(rise)
        })
        .collect();
    (0..onsets.len())
        .map(|i| {
            let Some(rise) = rises[i] else {
                return false;
            };
            // The biggest rise among those within 2 s wins (the first on a tie).
            !(0..onsets.len()).any(|j| {
                j != i
                    && (onsets[j].0 - onsets[i].0).abs() <= 2.0 * FPS
                    && rises[j].is_some_and(|other| other > rise || (other == rise && j < i))
            })
        })
        .collect()
}

/// The beat period found in the envelope, in frames.
struct Tempo {
    /// Overall.
    period: f64,
    /// At each frame, following the local tempo.
    local: Vec<f64>,
    confidence: f64,
}

/// Slowest and fastest tempo considered, BPM.
const SLOWEST: f64 = 40.0;
const FASTEST: f64 = 240.0;

/// How much a tempo is preferred: a log-normal bump around 120 BPM, 0.8
/// octave wide.
fn prior(bpm: f64) -> f64 {
    let octaves = (bpm / 120.0).log2() / 0.8;
    (-0.5 * octaves * octaves).exp()
}

/// `r[l]` plus half of `r` at twice `l`: a lag whose double also repeats
/// is the beat rather than a subdivision of it.
fn harmonic(r: &[f64], lag: usize) -> f64 {
    if lag == 0 {
        return 0.0;
    }
    let at = |l: usize| r.get(l).copied().unwrap_or(0.0);
    at(lag) + 0.5 * at(2 * lag) + 0.25 * (at(2 * lag - 1) + at(2 * lag + 1))
}

fn tempo(o: &[f64]) -> Option<Tempo> {
    let span = (8.0 * FPS) as usize;
    let step = (2.0 * FPS) as usize;
    let shortest = (FPS * 60.0 / FASTEST).floor() as usize;
    let longest = (FPS * 60.0 / SLOWEST).ceil() as usize;
    let span = span.min(o.len());
    let lags = (2 * longest + 2).min(span / 2);
    if lags <= 2 * shortest + 2 {
        return None;
    }
    let mut starts: Vec<usize> = (0..=o.len() - span).step_by(step).collect();
    if starts.last() != Some(&(o.len() - span)) {
        starts.push(o.len() - span);
    }
    // Windows with something going on: silence has no tempo.
    let means: Vec<f64> = starts
        .iter()
        .map(|&s| o[s..s + span].iter().sum::<f64>() / span as f64)
        .collect();
    let loudest = means.iter().copied().fold(0.0, f64::max);
    let mut windows: Vec<(usize, Vec<f64>)> = Vec::new();
    for (&start, &mean) in starts.iter().zip(&means) {
        if mean < 0.1 * loudest {
            continue;
        }
        let x: Vec<f64> = o[start..start + span].iter().map(|v| v - mean).collect();
        let energy = x.iter().map(|v| v * v).sum::<f64>() / span as f64;
        if energy <= 1e-12 {
            continue;
        }
        let r: Vec<f64> = (0..lags)
            .map(|lag| {
                let sum: f64 = x[..span - lag]
                    .iter()
                    .zip(&x[lag..])
                    .map(|(a, b)| a * b)
                    .sum();
                sum / (span - lag) as f64 / energy
            })
            .collect();
        windows.push((start + span / 2, r));
    }
    if windows.is_empty() {
        return None;
    }
    let average: Vec<f64> = (0..lags)
        .map(|lag| windows.iter().map(|(_, r)| r[lag]).sum::<f64>() / windows.len() as f64)
        .collect();
    let longest = longest.min((lags - 2) / 2);
    let scores: Vec<f64> = (0..=longest)
        .map(|lag| match lag >= shortest {
            true => harmonic(&average, lag).max(0.0) * prior(60.0 * FPS / lag as f64),
            false => 0.0,
        })
        .collect();
    let best =
        (shortest..=longest).max_by(|&a, &b| scores[a].total_cmp(&scores[b]).then(b.cmp(&a)))?;
    if scores[best] <= 0.0 {
        return None;
    }
    let period = refine(&scores, best);
    let confidence = interpolate(&average, period);
    // Each window's own period, near the overall one.
    let mut centres: Vec<(f64, f64)> = Vec::new();
    for (centre, r) in &windows {
        let low = ((period * 0.87).floor() as usize).max(shortest);
        let high = ((period * 1.15).ceil() as usize).min((lags - 2) / 2);
        let Some(own) =
            (low..=high).max_by(|&a, &b| harmonic(r, a).total_cmp(&harmonic(r, b)).then(b.cmp(&a)))
        else {
            continue;
        };
        let scores: Vec<f64> = (0..=high + 1).map(|lag| harmonic(r, lag)).collect();
        centres.push((*centre as f64, refine(&scores, own)));
    }
    // Steadied by the median of each three neighbouring windows.
    let steadied: Vec<(f64, f64)> = (0..centres.len())
        .map(|i| {
            let from = i.saturating_sub(1);
            let to = (i + 2).min(centres.len());
            let mut near: Vec<f64> = centres[from..to].iter().map(|c| c.1).collect();
            (centres[i].0, median(&mut near))
        })
        .collect();
    let local = (0..o.len())
        .map(|t| {
            let t = t as f64;
            match steadied.iter().position(|(centre, _)| *centre > t) {
                None => steadied.last().map_or(period, |c| c.1),
                Some(0) => steadied[0].1,
                Some(i) => {
                    let ((a, pa), (b, pb)) = (steadied[i - 1], steadied[i]);
                    pa + (pb - pa) * (t - a) / (b - a)
                }
            }
        })
        .collect();
    Some(Tempo {
        period,
        local,
        confidence,
    })
}

/// `values` at a fractional index, linearly.
fn interpolate(values: &[f64], at: f64) -> f64 {
    let low = at.floor() as usize;
    let high = (low + 1).min(values.len() - 1);
    let fraction = at - low as f64;
    values[low] * (1.0 - fraction) + values[high] * fraction
}

/// How strongly the tracker keeps to the tempo (Ellis's tightness).
const TIGHTNESS: f64 = 100.0;

/// Beats, in fractional envelope frames.
fn track(o: &[f64], tempo: &Tempo) -> Vec<f64> {
    let count = o.len() as f64;
    let mean = o.iter().sum::<f64>() / count;
    let deviation = (o.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (count - 1.0).max(1.0))
        .sqrt()
        .max(1e-12);
    // The envelope, smoothed over a 32nd of a beat.
    let reach = tempo.period.round() as i64;
    let kernel: Vec<f64> = (-reach..=reach)
        .map(|i| {
            let x = i as f64 * 32.0 / tempo.period;
            (-0.5 * x * x).exp()
        })
        .collect();
    let n = o.len();
    let local: Vec<f64> = (0..n as i64)
        .map(|t| {
            kernel
                .iter()
                .enumerate()
                .filter_map(|(k, w)| {
                    let at = t + k as i64 - reach;
                    (0..n as i64)
                        .contains(&at)
                        .then(|| w * o[at as usize] / deviation)
                })
                .sum()
        })
        .collect();
    let mut total = vec![0.0; n];
    let mut back: Vec<Option<usize>> = vec![None; n];
    for t in 0..n {
        let period = tempo.local[t];
        let nearest = (period / 2.0).round() as usize;
        let farthest = (2.0 * period).round() as usize;
        let mut best: Option<(f64, usize)> = None;
        if t >= nearest {
            let from = t.saturating_sub(farthest);
            for (j, &before) in total.iter().enumerate().take(t - nearest + 1).skip(from) {
                let stray = ((t - j) as f64 / period).ln();
                let score = before - TIGHTNESS * stray * stray;
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, j));
                }
            }
        }
        // A chain that would cost more than it brings is not followed:
        // a beat there starts a chain of its own.
        let best = best.filter(|(score, _)| *score > 0.0);
        total[t] = local[t] + best.map_or(0.0, |(score, _)| score);
        back[t] = best.map(|(_, j)| j);
    }
    // The last beat: the last local maximum of the total that is not far
    // below the typical one.
    let maxima: Vec<usize> = (1..n.saturating_sub(1))
        .filter(|&t| total[t] > total[t - 1] && total[t] >= total[t + 1])
        .collect();
    let mut tops: Vec<f64> = maxima.iter().map(|&t| total[t]).collect();
    let typical = median(&mut tops);
    let Some(&last) = maxima.iter().rev().find(|&&t| total[t] * 2.0 > typical) else {
        return Vec::new();
    };
    let mut beats = vec![last];
    while let Some(previous) = back[*beats.last().unwrap()] {
        beats.push(previous);
    }
    beats.reverse();
    let at_beats: Vec<f64> = beats.iter().map(|&b| local[b]).collect();
    // Beats where little sounds, at the start and the end, go: those
    // under half the typical (root mean square) strength at the beats.
    let threshold =
        0.5 * (at_beats.iter().map(|v| v * v).sum::<f64>() / at_beats.len() as f64).sqrt();
    let first = at_beats.iter().position(|v| *v >= threshold);
    let end = at_beats.iter().rposition(|v| *v >= threshold);
    let (Some(first), Some(end)) = (first, end) else {
        return Vec::new();
    };
    // Inside, runs of two or more beats in silence go too.
    let quiet: Vec<bool> = at_beats.iter().map(|v| *v < 0.1 * threshold).collect();
    let mut kept = Vec::new();
    for i in first..=end {
        let run = quiet[i] && (i > 0 && quiet[i - 1] || i + 1 < quiet.len() && quiet[i + 1]);
        if !run {
            kept.push(refine(&local, beats[i]));
        }
    }
    kept
}

/// The meter and the index of the first downbeat, when one beat in
/// every 4 (or 3) is clearly and consistently the strongest.
fn bars(strengths: &[f64]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, f64)> = None;
    for meter in [4, 3] {
        if strengths.len() < 4 * meter {
            continue;
        }
        let means: Vec<f64> = (0..meter)
            .map(|phase| {
                let picked: Vec<f64> = strengths
                    .iter()
                    .skip(phase)
                    .step_by(meter)
                    .copied()
                    .collect();
                picked.iter().sum::<f64>() / picked.len() as f64
            })
            .collect();
        let phase = (0..meter).max_by(|&a, &b| means[a].total_cmp(&means[b]).then(b.cmp(&a)))?;
        let second = (0..meter)
            .filter(|&p| p != phase)
            .map(|p| means[p])
            .fold(0.0, f64::max);
        if means[phase] < 1.2 * second {
            continue;
        }
        // In how many whole bars is the downbeat the strongest beat.
        let whole: Vec<&[f64]> = strengths[phase..].chunks_exact(meter).collect();
        let led = whole
            .iter()
            .filter(|bar| bar[1..].iter().all(|s| *s < bar[0]))
            .count() as f64
            / whole.len() as f64;
        if led < 0.6 {
            continue;
        }
        if best.is_none_or(|(_, _, b)| led > b) {
            best = Some((meter, phase, led));
        }
    }
    best.map(|(meter, phase, _)| (meter, phase))
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = RATE as f64;

    /// A short decaying burst of noise-like clicks at `times`, each with
    /// its gain.
    fn clicks(seconds: f64, hits: &[(f64, f32)]) -> Vec<f32> {
        let mut out = vec![0f32; (seconds * R) as usize];
        let mut seed = 1u32;
        for &(time, gain) in hits {
            let start = (time * R).round() as usize;
            for i in 0..(0.03 * R) as usize {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
                let decay = (-(i as f32) / (0.005 * R as f32)).exp();
                if let Some(sample) = out.get_mut(start + i) {
                    *sample += gain * noise * decay;
                }
            }
        }
        out
    }

    fn grid(bpm: f64, from: f64, to: f64) -> Vec<f64> {
        let period = 60.0 / bpm;
        (0..)
            .map(|i| from + i as f64 * period)
            .take_while(|t| *t < to)
            .collect()
    }

    /// Every expected beat has a found one within 20 ms, and nothing else
    /// was found.
    fn assert_beats(found: &Rhythm, expected: &[f64]) {
        let times: Vec<f64> = found.beats.iter().map(|b| b.time).collect();
        let missing: Vec<f64> = expected
            .iter()
            .copied()
            .filter(|e| !times.iter().any(|t| (t - e).abs() <= 0.02))
            .collect();
        let extra: Vec<f64> = times
            .iter()
            .copied()
            .filter(|t| !expected.iter().any(|e| (t - e).abs() <= 0.02))
            .collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "missing {missing:?}, extra {extra:?}; found {times:?}"
        );
    }

    #[test]
    fn a_click_track_has_its_tempo_and_every_beat() {
        for bpm in [120.0, 90.0, 150.0] {
            let beats = grid(bpm, 0.5, 20.0);
            let hits: Vec<(f64, f32)> = beats.iter().map(|&t| (t, 0.8)).collect();
            let found = analyze(&clicks(20.5, &hits));
            let tempo = found.tempo.expect("a tempo");
            assert!((tempo - bpm).abs() <= 1.0, "{bpm}: {tempo}");
            assert!(found.confidence > 0.5, "{bpm}: {}", found.confidence);
            assert_eq!(found.tempo_range, None);
            assert_eq!(found.meter, None, "even clicks have no bars");
            assert_beats(&found, &beats);
            assert_eq!(found.onsets.len(), beats.len());
            // Only the first click is an accent: where the sound comes in.
            let accents: Vec<f64> = found
                .onsets
                .iter()
                .filter(|o| o.accent)
                .map(|o| o.time)
                .collect();
            assert!(
                accents.len() == 1 && (accents[0] - 0.5).abs() < 0.01,
                "{accents:?}"
            );
        }
    }
    #[test]
    fn an_accent_every_fourth_beat_makes_bars() {
        // The first downbeat is the third click: two beats of pickup.
        let beats = grid(120.0, 0.5, 20.0);
        let hits: Vec<(f64, f32)> = beats
            .iter()
            .enumerate()
            .map(|(i, &t)| (t, if i % 4 == 2 { 0.9 } else { 0.3 }))
            .collect();
        let found = analyze(&clicks(20.5, &hits));
        assert_beats(&found, &beats);
        assert_eq!(found.meter, Some(4));
        let downbeats: Vec<f64> = found
            .beats
            .iter()
            .filter(|b| b.downbeat())
            .map(|b| b.time)
            .collect();
        assert!(downbeats.len() >= 9, "{downbeats:?}");
        for (k, time) in downbeats.iter().enumerate() {
            assert!(
                (time - (1.5 + 2.0 * k as f64)).abs() <= 0.02,
                "{downbeats:?}"
            );
        }
        assert_eq!(found.beats[0].bar, Some(0));
        assert_eq!(found.beats[0].position, Some(3));
        assert_eq!(found.beats[2].bar, Some(1));
        // Clicks at an even level have no accent but the first.
        let accents: Vec<f64> = found
            .onsets
            .iter()
            .filter(|o| o.accent)
            .map(|o| o.time)
            .collect();
        assert!(
            accents.len() == 1 && (accents[0] - 0.5).abs() < 0.01,
            "{accents:?}"
        );
    }

    #[test]
    fn accents_are_where_the_music_gets_louder() {
        // Quiet clicks, then from 8 s loud ones over a noise bed: a drop.
        let beats = grid(120.0, 0.5, 16.0);
        let hits: Vec<(f64, f32)> = beats
            .iter()
            .map(|&t| (t, if t < 8.0 { 0.15 } else { 0.9 }))
            .collect();
        let mut samples = clicks(16.5, &hits);
        let mut seed = 11;
        for sample in &mut samples[(8.0 * R) as usize..] {
            *sample += 0.1 * noise(&mut seed);
        }
        let found = analyze(&samples);
        let accents: Vec<f64> = found
            .onsets
            .iter()
            .filter(|o| o.accent)
            .map(|o| o.time)
            .collect();
        assert_eq!(accents.len(), 2, "{accents:?}");
        assert!(
            (accents[0] - 0.5).abs() < 0.01 && (accents[1] - 8.0).abs() < 0.01,
            "{accents:?}"
        );
    }

    /// A pseudo-random generator, so test signals are the same every run.
    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }

    #[test]
    fn kick_and_hihat_over_noise_and_a_held_chord() {
        let bpm = 112.0;
        let beats = grid(bpm, 0.3, 24.0);
        let length = (24.5 * R) as usize;
        let mut out = vec![0f32; length];
        let mut seed = 7;
        for (i, sample) in out.iter_mut().enumerate() {
            let t = i as f32 / R as f32;
            // A sustained chord and a bed of noise underneath.
            *sample = 0.15 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
                + 0.1 * (2.0 * std::f32::consts::PI * 277.2 * t).sin()
                + 0.05 * noise(&mut seed);
        }
        let period = 60.0 / bpm;
        for &beat in &beats {
            // Kick: a falling sine sweep.
            let start = (beat * R) as usize;
            for i in 0..(0.15 * R) as usize {
                let t = i as f32 / R as f32;
                let phase = 2.0
                    * std::f32::consts::PI
                    * (50.0 * t + 60.0 * (1.0 - (-t / 0.03).exp()) * 0.03);
                if let Some(s) = out.get_mut(start + i) {
                    *s += 0.7 * phase.sin() * (-t / 0.08).exp();
                }
            }
            // Hi-hats on the eighths: short bursts of noise, quieter.
            for eighth in [0.0, 0.5] {
                let start = ((beat + eighth * period) * R) as usize;
                for i in 0..(0.04 * R) as usize {
                    let t = i as f32 / R as f32;
                    if let Some(s) = out.get_mut(start + i) {
                        *s += 0.2 * noise(&mut seed) * (-t / 0.01).exp();
                    }
                }
            }
        }
        let found = analyze(&out);
        let tempo = found.tempo.expect("a tempo");
        assert!((tempo - bpm).abs() <= 1.0, "{tempo}");
        assert_beats(&found, &beats);
    }

    #[test]
    fn a_tempo_ramp_is_followed() {
        // 100 BPM rising steadily to 110 over 40 s.
        let mut beats = Vec::new();
        let mut t = 0.5;
        while t < 40.0 {
            beats.push(t);
            let bpm = 100.0 + 10.0 * t / 40.0;
            t += 60.0 / bpm;
        }
        let hits: Vec<(f64, f32)> = beats.iter().map(|&t| (t, 0.8)).collect();
        let found = analyze(&clicks(40.5, &hits));
        assert_beats(&found, &beats);
        let tempo = found.tempo.unwrap();
        assert!((100.0..=110.0).contains(&tempo), "{tempo}");
        let [low, high] = found.tempo_range.expect("it varies");
        assert!(low < 103.0 && high > 107.0, "{low}-{high}");
    }

    #[test]
    fn silence_and_noise_have_no_beats() {
        let silence = analyze(&vec![0.0; (10.0 * R) as usize]);
        assert_eq!(silence.tempo, None);
        assert!(silence.beats.is_empty() && silence.onsets.is_empty());
        assert_eq!(silence.confidence, 0.0);
        assert_eq!(silence.duration, 10.0);

        let mut seed = 3;
        let white: Vec<f32> = (0..(20.0 * R) as usize)
            .map(|_| 0.3 * noise(&mut seed))
            .collect();
        let found = analyze(&white);
        assert_eq!(found.tempo, None, "confidence {}", found.confidence);
        assert!(found.beats.is_empty());
        assert!(found.confidence < MIN_CONFIDENCE, "{}", found.confidence);
    }

    #[test]
    fn music_that_starts_late_and_stops_early() {
        // Silence until 2 s, clicks to 12 s, then silence again to 16 s.
        let beats = grid(128.0, 2.0, 12.0);
        let hits: Vec<(f64, f32)> = beats.iter().map(|&t| (t, 0.8)).collect();
        let found = analyze(&clicks(16.0, &hits));
        assert!((found.tempo.unwrap() - 128.0).abs() <= 1.0);
        assert_beats(&found, &beats);
    }

    #[test]
    fn pieces_of_any_size_give_the_same_answer() {
        let beats = grid(120.0, 0.5, 8.0);
        let hits: Vec<(f64, f32)> = beats.iter().map(|&t| (t, 0.8)).collect();
        let samples = clicks(8.0, &hits);
        let whole = analyze(&samples);
        let mut analyzer = Analyzer::new();
        for piece in samples.chunks(1000) {
            analyzer.push(piece);
        }
        assert_eq!(analyzer.finish(), whole);
    }
}
