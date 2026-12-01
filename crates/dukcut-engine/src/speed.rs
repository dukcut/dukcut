//! The sound of a clip played faster or slower than its source.
//!
//! Both ways of following the speed read the source from the clip's first
//! sample on, always in the same blocks, so a clip's sound is the same
//! sample for sample however far into it the mix starts: the mix is asked
//! to skip ahead rather than to seek.
//!
//! - [`Pitch::Shift`] resamples with a windowed sinc, low-passed when sped
//!   up so nothing folds back: the pitch moves with the speed.
//!
//! - [`Pitch::Keep`] stretches in time with WSOLA (waveform-similarity
//!   overlap-add): 20 ms pieces of the source, taken at the speed's pace
//!   and nudged by up to 5 ms to where they line up best with what was
//!   already played, are cross-faded at their own pitch.
//!
//! Along a speed ramp both follow the [`Pace`]: where in the source each
//! output sample falls. Played backwards, the source is read backwards in
//! chunks and both work on it as on a source of its own, played forwards
//! at the speed's size.

use std::collections::VecDeque;
use std::path::Path;

use anyhow::Result;
use dukcut_core::Time;
use dukcut_core::project::{Animated, Pitch};
use dukcut_core::time::FLICKS_PER_SECOND;
use dukcut_media::{AudioReader, ReverseAudioReader, Tap};

/// Zero crossings of the resampling kernel on each side.
const CROSSINGS: f64 = 12.0;
/// Kernel values per input sample, interpolated linearly in between.
const OVERSAMPLE: usize = 256;

/// How a clip moves through its source: fixed, or along a speed ramp.
pub(crate) struct Pace {
    speed: Animated<f64>,
    /// Seconds from the clip's start to the first sample heard; negative
    /// when a transition brings the clip in early.
    start: f64,
    /// Source seconds played from the clip's start to `start`.
    played: f64,
    rate: f64,
}

impl Pace {
    /// The pace of a clip at `speed` heard from `start` seconds after its
    /// own start on, at `rate` Hz.
    pub fn new(speed: &Animated<f64>, start: f64, rate: u32) -> Self {
        Pace {
            speed: speed.clone(),
            start,
            played: speed.integral(start),
            rate: rate as f64,
        }
    }

    /// Source samples played before output sample `n`.
    fn position(&self, n: i64) -> f64 {
        match self.speed.fixed() {
            Some(speed) => n as f64 * speed,
            None => {
                let seconds = self.start + n as f64 / self.rate;
                (self.speed.integral(seconds) - self.played) * self.rate
            }
        }
    }

    /// The speed at output sample `n`.
    fn speed(&self, n: i64) -> f64 {
        self.speed
            .at(self.start + n as f64 / self.rate)
            .unwrap_or(1.0)
    }

    fn fastest(&self) -> f64 {
        self.speed.values().into_iter().fold(0.0, f64::max)
    }
}

/// Where the samples of an [`Input`] come from.
enum Feed {
    Forward(AudioReader),
    /// The source backwards: each sample is the one before the last.
    Backward(ReverseAudioReader),
}

impl Feed {
    /// Fills `out` and returns how many sample frames were written; fewer
    /// than asked for at the end of the source.
    fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        match self {
            Feed::Forward(reader) => reader.read(out),
            // Backwards, the source runs into silence and never ends.
            Feed::Backward(reader) => reader.read(out).map(|()| out.len() / 2),
        }
    }
}

/// Source samples around the clip's audio, as interleaved stereo. Index 0
/// is the sample where the clip starts in its source; earlier ones are read
/// too, and after the end of the source every sample is silent. Played
/// backwards, indices go down the source from there.
struct Input {
    reader: Feed,
    data: Vec<f32>,
    /// Index of the first sample in `data`.
    base: i64,
    ended: bool,
    chunk: Vec<f32>,
}

impl Input {
    /// Makes samples up to index `end` (exclusive) available.
    fn ensure(&mut self, end: i64) -> Result<()> {
        while self.end() < end {
            if self.ended {
                let missing = end - self.end();
                self.data
                    .resize(self.data.len() + missing as usize * 2, 0.0);
                break;
            }
            // Always the same block size, so the samples never depend on
            // how much was asked for.
            self.chunk.resize(4096 * 2, 0.0);
            let read = self.reader.read(&mut self.chunk)?;
            self.data.extend_from_slice(&self.chunk[..read * 2]);
            self.ended = read * 2 < self.chunk.len();
        }
        Ok(())
    }

    /// One past the last sample read so far.
    fn end(&self) -> i64 {
        self.base + (self.data.len() / 2) as i64
    }

    /// Samples from index `from` on; `ensure` must have covered what is read.
    fn from(&self, from: i64) -> &[f32] {
        &self.data[(from - self.base) as usize * 2..]
    }

    /// Drops what comes before index `index`.
    fn forget_before(&mut self, index: i64) {
        let drop = (index - self.base).clamp(0, (self.data.len() / 2) as i64);
        if drop > 8192 {
            self.data.drain(..drop as usize * 2);
            self.base += drop;
        }
    }
}

enum Process {
    Resample {
        /// Where the clip's `in` falls between source samples, from 0 to 1.
        offset: f64,
        /// Furthest the kernel reaches, in input samples: at the top speed.
        half: i64,
        /// The kernel for speeds up to 1, from 0 to `CROSSINGS`,
        /// `OVERSAMPLE` values per sample. Faster, it is read stretched,
        /// which lowers its cutoff.
        kernel: Vec<f32>,
        /// The next output sample.
        next: i64,
    },
    Stretch(Box<Wsola>),
}

/// A clip's sound at its speed, from its first sample on.
pub(crate) struct Sped {
    input: Input,
    pace: Pace,
    process: Process,
    /// Output samples made but not handed out, interleaved stereo.
    ready: VecDeque<f32>,
}

impl Sped {
    /// The sound of a clip that plays `path` from `source_in` at `pace`,
    /// at `rate` Hz; `backwards` down from `source_in`, with `pace` the
    /// size of its speed.
    pub fn open(
        path: &Path,
        tap: Tap,
        rate: u32,
        source_in: Time,
        pace: Pace,
        pitch: Pitch,
        backwards: bool,
    ) -> Result<Self> {
        let position = source_in.0 as i128 * rate as i128;
        let mut first = position.div_euclid(FLICKS_PER_SECOND as i128) as i64;
        let mut offset =
            position.rem_euclid(FLICKS_PER_SECOND as i128) as f64 / FLICKS_PER_SECOND as f64;
        if backwards {
            // Output sample n takes the source where the clip is at the end
            // of it, as a frame does: `source_in` less the pace up to n + 1,
            // about the speed at the start plus the pace up to n. Index j of
            // the reversed source is sample `first - j`, and `offset` is
            // where output sample 0 falls, between j = 0 and 1.
            let below = offset - pace.speed(0);
            let up = below.ceil();
            first += up as i64;
            offset = up - below;
        }
        let process = match pitch {
            Pitch::Shift => {
                let kernel = (0..=(CROSSINGS as usize + 1) * OVERSAMPLE)
                    .map(|k| {
                        let t = k as f64 / OVERSAMPLE as f64;
                        if t >= CROSSINGS {
                            return 0.0;
                        }
                        let x = std::f64::consts::PI * t;
                        let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                        // Blackman window over -CROSSINGS..CROSSINGS.
                        let w = 2.0 * std::f64::consts::PI * (t / CROSSINGS + 1.0) / 2.0;
                        let window = 0.42 - 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
                        (sinc * window) as f32
                    })
                    .collect();
                let half = (CROSSINGS * pace.fastest().max(1.0)).ceil() as i64;
                Process::Resample {
                    offset,
                    half,
                    kernel,
                    next: 0,
                }
            }
            Pitch::Keep => Process::Stretch(Box::new(Wsola::new(rate))),
        };
        let margin = match &process {
            Process::Resample { half, .. } => half + 2,
            Process::Stretch(wsola) => (wsola.hop + wsola.reach + 2) as i64,
        };
        let reader = match backwards {
            // Index -margin is sample `first + margin`.
            true => Feed::Backward(ReverseAudioReader::open(
                path,
                tap,
                rate,
                first + margin + 1,
            )?),
            false => {
                // The exact time of sample `first - margin`, so the reader starts on it.
                let start = first - margin;
                let start_time = Time(
                    (start as i128 * FLICKS_PER_SECOND as i128 + rate as i128 - 1)
                        .div_euclid(rate as i128) as i64,
                );
                Feed::Forward(AudioReader::tapped(path, tap, rate, start_time)?)
            }
        };
        Ok(Sped {
            input: Input {
                reader,
                data: Vec::new(),
                base: -margin,
                ended: false,
                chunk: Vec::new(),
            },
            pace,
            process,
            ready: VecDeque::new(),
        })
    }

    /// Passes over the next `samples` sample frames.
    pub fn skip(&mut self, mut samples: usize) -> Result<()> {
        while samples > 0 {
            if self.ready.is_empty() {
                self.produce()?;
            }
            let dropped = (self.ready.len() / 2).min(samples);
            self.ready.drain(..dropped * 2);
            samples -= dropped;
        }
        Ok(())
    }

    /// Fills `out` (interleaved stereo) with the next samples. It never runs
    /// short: past the end of the source the sound is silent.
    pub fn read(&mut self, out: &mut [f32]) -> Result<()> {
        while self.ready.len() < out.len() {
            self.produce()?;
        }
        let wanted = out.len();
        for (out, sample) in out.iter_mut().zip(self.ready.drain(..wanted)) {
            *out = sample;
        }
        Ok(())
    }

    /// Adds a block of output to `ready`.
    fn produce(&mut self) -> Result<()> {
        let pace = &self.pace;
        match &mut self.process {
            Process::Resample {
                offset,
                half,
                kernel,
                next,
            } => {
                const BLOCK: i64 = 1024;
                let last = *offset + pace.position(*next + BLOCK - 1);
                self.input.ensure(last.floor() as i64 + *half + 2)?;
                for n in *next..*next + BLOCK {
                    let x = *offset + pace.position(n);
                    // Sped up, the kernel is wider and so cuts off lower.
                    let cutoff = (1.0 / pace.speed(n)).min(1.0);
                    let reach = (CROSSINGS / cutoff).min(*half as f64);
                    let low = (x - reach).floor() as i64 + 1;
                    let high = (x + reach).floor() as i64;
                    let samples = self.input.from(low);
                    let (mut left, mut right, mut total) = (0.0f32, 0.0f32, 0.0f32);
                    for (i, pair) in (low..=high).zip(samples.as_chunks::<2>().0) {
                        let at = (x - i as f64).abs() * cutoff * OVERSAMPLE as f64;
                        let k = at as usize;
                        let fraction = (at - k as f64) as f32;
                        let weight = kernel[k] + (kernel[k + 1] - kernel[k]) * fraction;
                        left += pair[0] * weight;
                        right += pair[1] * weight;
                        total += weight;
                    }
                    // Normalized, so a steady level stays exactly steady.
                    let scale = if total > 0.0 { 1.0 / total } else { 0.0 };
                    self.ready.extend([left * scale, right * scale]);
                }
                *next += BLOCK;
                let oldest = (*offset + pace.position(*next)).floor() as i64 - *half - 2;
                self.input.forget_before(oldest);
            }
            Process::Stretch(wsola) => wsola.produce(pace, &mut self.input, &mut self.ready)?,
        }
        Ok(())
    }
}

/// Time-stretching that keeps pitch.
struct Wsola {
    /// Output hop: where each piece starts after the last, in samples.
    hop: usize,
    /// How far a piece may be moved from its nominal place to line up.
    reach: usize,
    /// Hann window over two hops; overlapping halves add up to 1.
    window: Vec<f32>,
    /// The next piece to place; the piece before the clip is -1.
    piece: i64,
    /// Where in the input the last piece was taken from.
    last: i64,
    /// Output being added up, from sample `piece × hop` on.
    sum: Vec<f32>,
}

impl Wsola {
    fn new(rate: u32) -> Self {
        let hop = (rate as usize / 100).max(16);
        let length = 2 * hop;
        Wsola {
            hop,
            reach: hop / 2,
            window: (0..length)
                .map(|j| {
                    (0.5 - 0.5 * (2.0 * std::f64::consts::PI * j as f64 / length as f64).cos())
                        as f32
                })
                .collect(),
            piece: -1,
            last: 0,
            sum: vec![0.0; length * 2],
        }
    }

    /// Places one more piece and hands out the `hop` samples it completes.
    fn produce(&mut self, pace: &Pace, input: &mut Input, ready: &mut VecDeque<f32>) -> Result<()> {
        let (hop, length) = (self.hop as i64, 2 * self.hop);
        let from = match self.piece {
            // The piece before the clip and the first piece are the source
            // as it is, so the clip starts exactly on its `in`.
            -1 => -hop,
            0 => 0,
            piece => {
                let nominal = pace.position(piece * hop).round() as i64;
                let reach = self.reach as i64;
                input.ensure(nominal.max(self.last + hop) + reach + length as i64 + 1)?;
                self.best_match(input, nominal - reach, nominal + reach)
            }
        };
        input.ensure(from + length as i64)?;
        let source = input.from(from);
        for (j, (sum, pair)) in self
            .sum
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(source.as_chunks::<2>().0)
            .enumerate()
        {
            let w = self.window[j];
            sum[0] += pair[0] * w;
            sum[1] += pair[1] * w;
        }
        self.last = from;
        // The first hop is complete: no later piece reaches back into it.
        if self.piece >= 0 {
            ready.extend(&self.sum[..self.hop * 2]);
        }
        self.sum.copy_within(self.hop * 2.., 0);
        self.sum[self.hop * 2..].fill(0.0);
        self.piece += 1;
        let next = pace.position(self.piece * hop).round() as i64;
        input.forget_before(next.min(self.last) - self.reach as i64 - 2);
        Ok(())
    }

    /// The start between `low` and `high` whose piece best continues the
    /// last one, judged on both channels added together.
    fn best_match(&self, input: &Input, low: i64, high: i64) -> i64 {
        let length = 2 * self.hop;
        // What would follow the last piece if the source played on.
        let follow = self.last + self.hop as i64;
        let target: Vec<f32> = input.from(follow)[..length * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[0] + pair[1])
            .collect();
        let mono: Vec<f32> = input.from(low)[..(length + (high - low) as usize + 1) * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[0] + pair[1])
            .collect();
        let score = |offset: usize, step: usize| {
            let (mut cross, mut energy) = (0.0f32, 1e-9f32);
            for j in (0..length).step_by(step) {
                let x = mono[offset + j];
                cross += x * target[j];
                energy += x * x;
            }
            cross / energy.sqrt()
        };
        // A coarse look over every fourth position, then a close one.
        let span = (high - low) as usize;
        let mut best = (f32::MIN, 0);
        for offset in (0..=span).step_by(4) {
            let value = score(offset, 4);
            if value > best.0 {
                best = (value, offset);
            }
        }
        let around = best.1;
        let mut best = (f32::MIN, around);
        for offset in around.saturating_sub(3)..=(around + 3).min(span) {
            let value = score(offset, 1);
            if value > best.0 {
                best = (value, offset);
            }
        }
        low + best.1 as i64
    }
}
