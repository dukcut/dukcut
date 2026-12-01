//! Sound processing of a clip or a track: channel selection, filters and
//! EQ, a noise gate, a compressor, a delay and a reverb, and pan.
//!
//! Everything works on interleaved stereo, one sample at a time, and keeps
//! its state between calls, so its output does not depend on how the sound
//! is divided into chunks. A chain starts from the state silence leaves.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use dukcut_core::project::{Chain, Channels, Compressor, EqKind, Gate};

use crate::dynamics::amplitude;
use crate::space::Space;

/// Filter state this small is flushed to zero, so a filter left ringing
/// out in silence does not crawl through subnormal numbers.
const TINY: f64 = 1e-25;

/// A second-order IIR filter, from the RBJ Audio EQ Cookbook, with
/// coefficients normalized so that `a0` is 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

impl Biquad {
    /// From the cookbook's raw coefficients.
    fn normalized([b0, b1, b2]: [f64; 3], [a0, a1, a2]: [f64; 3]) -> Self {
        Biquad {
            b: [b0 / a0, b1 / a0, b2 / a0],
            a: [a1 / a0, a2 / a0],
        }
    }

    /// `cos(w0)` and `alpha` for a filter at `freq` Hz with quality `q`.
    fn angle(rate: u32, freq: f64, q: f64) -> (f64, f64) {
        let w0 = 2.0 * PI * freq / rate as f64;
        (w0.cos(), w0.sin() / (2.0 * q))
    }

    pub fn lowpass(rate: u32, freq: f64, q: f64) -> Self {
        let (cos, alpha) = Biquad::angle(rate, freq, q);
        Biquad::normalized(
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    pub fn highpass(rate: u32, freq: f64, q: f64) -> Self {
        let (cos, alpha) = Biquad::angle(rate, freq, q);
        Biquad::normalized(
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    pub fn band(rate: u32, kind: EqKind, freq: f64, gain_db: f64, q: f64) -> Self {
        let (cos, alpha) = Biquad::angle(rate, freq, q);
        let a = 10f64.powf(gain_db / 40.0);
        let shelf = 2.0 * a.sqrt() * alpha;
        match kind {
            EqKind::Peak => Biquad::normalized(
                [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
                [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
            ),
            EqKind::LowShelf => Biquad::normalized(
                [
                    a * ((a + 1.0) - (a - 1.0) * cos + shelf),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - shelf),
                ],
                [
                    (a + 1.0) + (a - 1.0) * cos + shelf,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - shelf,
                ],
            ),
            EqKind::HighShelf => Biquad::normalized(
                [
                    a * ((a + 1.0) + (a - 1.0) * cos + shelf),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - shelf),
                ],
                [
                    (a + 1.0) - (a - 1.0) * cos + shelf,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - shelf,
                ],
            ),
        }
    }

    /// How much the filter scales a sine at `freq` Hz, from its transfer
    /// function on the unit circle.
    #[cfg(test)]
    pub fn response(&self, rate: u32, freq: f64) -> f64 {
        let w = 2.0 * PI * freq / rate as f64;
        // H(z) at z = e^{jw}: polynomials in z^-1.
        let poly = |c: [f64; 3]| {
            let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
            let im = -c[1] * w.sin() - c[2] * (2.0 * w).sin();
            (re * re + im * im).sqrt()
        };
        poly(self.b) / poly([1.0, self.a[0], self.a[1]])
    }

    /// One sample through the filter, transposed direct form II.
    fn run(&self, state: &mut [f64; 2], x: f64) -> f64 {
        let y = self.b[0] * x + state[0];
        state[0] = self.b[1] * x - self.a[0] * y + state[1];
        state[1] = self.b[2] * x - self.a[1] * y;
        for s in state.iter_mut() {
            if s.abs() < TINY {
                *s = 0.0;
            }
        }
        y
    }
}

/// The fraction of the way a smoothed value moves toward its target per
/// sample, for a time constant of `seconds`; 1 when it should jump.
fn coefficient(rate: u32, seconds: f64) -> f64 {
    match seconds * rate as f64 {
        samples if samples >= 1.0 => 1.0 - (-1.0 / samples).exp(),
        _ => 1.0,
    }
}

/// How long the gate's level detector takes to fall, in seconds.
const GATE_DETECTOR: f64 = 0.01;

/// A noise gate on the louder of the two channels: while the level stays
/// under the threshold for longer than the hold, the gain goes down to the
/// range, and it comes back up when the level rises above it. The gain
/// moves in a straight line in decibels, so it never clicks.
struct GateState {
    threshold: f64,
    /// Peak level, falling over [`GATE_DETECTOR`] seconds.
    level: f64,
    fall: f64,
    /// Samples since the level was last above the threshold.
    since: u64,
    hold: u64,
    range: f64,
    /// Current gain in dB, from `range` (closed) to 0 (open).
    db: f64,
    open: f64,
    close: f64,
    gain: f64,
}

impl GateState {
    fn new(rate: u32, gate: &Gate) -> Self {
        let rate_f = rate as f64;
        let step = |seconds: f64| match seconds * rate_f {
            samples if samples >= 1.0 => -gate.range_db / samples,
            _ => f64::INFINITY,
        };
        GateState {
            threshold: amplitude(gate.threshold_db),
            level: 0.0,
            fall: 1.0 - coefficient(rate, GATE_DETECTOR),
            since: u64::MAX,
            hold: (gate.hold * rate_f).round() as u64,
            range: gate.range_db,
            // Silence came before: it starts closed.
            db: gate.range_db,
            open: step(gate.attack),
            close: step(gate.release),
            gain: amplitude(gate.range_db),
        }
    }

    fn step(&mut self, peak: f64) -> f64 {
        self.level = peak.max(self.level * self.fall);
        self.since = match self.level >= self.threshold {
            true => 0,
            false => self.since.saturating_add(1),
        };
        let target = match self.since <= self.hold {
            true => 0.0,
            false => self.range,
        };
        let db = match target > self.db {
            true => (self.db + self.open).min(target),
            false => (self.db - self.close).max(target),
        };
        if db != self.db {
            self.db = db;
            self.gain = amplitude(db);
        }
        self.gain
    }
}

/// A feed-forward compressor on the louder of the two channels. The gain
/// reduction the static curve asks for at each sample is followed by a
/// smooth, decoupled peak detector (Giannoulis, Massberg and Reiss, 2012):
/// it falls at the release rate, then the result is smoothed at the attack
/// rate. A steady tone settles at the reduction its peak level asks for.
struct CompressorState {
    threshold: f64,
    slope: f64,
    knee: f64,
    makeup: f64,
    attack: f64,
    release: f64,
    /// Reduction in dB held by the release stage, then smoothed by the attack.
    held: f64,
    smoothed: f64,
}

impl CompressorState {
    fn new(rate: u32, compressor: &Compressor) -> Self {
        CompressorState {
            threshold: compressor.threshold_db,
            slope: 1.0 / compressor.ratio - 1.0,
            knee: compressor.knee_db,
            makeup: compressor.makeup_db,
            attack: coefficient(rate, compressor.attack),
            release: coefficient(rate, compressor.release),
            held: 0.0,
            smoothed: 0.0,
        }
    }

    /// The reduction in dB, 0 or more, that the static curve gives a peak
    /// of `peak` (linear).
    fn reduction(&self, peak: f64) -> f64 {
        let lowest = self.threshold - self.knee / 2.0;
        if peak <= amplitude(lowest) {
            return 0.0;
        }
        let over = 20.0 * peak.log10() - self.threshold;
        if 2.0 * over.abs() <= self.knee && self.knee > 0.0 {
            -self.slope * (over + self.knee / 2.0).powi(2) / (2.0 * self.knee)
        } else {
            -self.slope * over
        }
    }

    fn step(&mut self, peak: f64) -> f64 {
        let wanted = self.reduction(peak);
        self.held = wanted.max(self.held + (wanted - self.held) * self.release);
        self.smoothed += (self.held - self.smoothed) * self.attack;
        if self.smoothed == 0.0 && self.makeup == 0.0 {
            return 1.0;
        }
        amplitude(self.makeup - self.smoothed)
    }
}

/// The filters, gate, compressor, delay and reverb of one clip or track,
/// with their state. A clip's denoiser runs before, where its sound is read
/// (see [`crate::denoise`]).
pub(crate) struct Processor {
    filters: Vec<Biquad>,
    /// Per filter, per channel.
    state: Vec<[[f64; 2]; 2]>,
    gate: Option<GateState>,
    compressor: Option<CompressorState>,
    space: Option<Space>,
}

impl Processor {
    /// The processing `chain` asks for at `rate` Hz, its denoiser left
    /// out; `None` when it asks for nothing else.
    pub fn new(chain: Chain, rate: u32) -> Option<Self> {
        let rest = Chain {
            denoise: None,
            ..chain
        };
        if rest.is_empty() {
            return None;
        }
        let mut filters = Vec::new();
        filters.extend(
            chain
                .highpass
                .map(|freq| Biquad::highpass(rate, freq, FRAC_1_SQRT_2)),
        );
        filters.extend(
            chain
                .lowpass
                .map(|freq| Biquad::lowpass(rate, freq, FRAC_1_SQRT_2)),
        );
        filters.extend(
            chain
                .eq
                .iter()
                .map(|band| Biquad::band(rate, band.kind, band.freq, band.gain_db, band.q)),
        );
        Some(Processor {
            state: vec![[[0.0; 2]; 2]; filters.len()],
            filters,
            gate: chain.gate.map(|gate| GateState::new(rate, gate)),
            compressor: chain
                .compressor
                .map(|compressor| CompressorState::new(rate, compressor)),
            space: Space::new(rate, chain.delay, chain.reverb),
        })
    }

    /// Processes interleaved stereo `samples` in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        for pair in samples.as_chunks_mut::<2>().0 {
            let mut sample = [pair[0] as f64, pair[1] as f64];
            for (filter, state) in self.filters.iter().zip(&mut self.state) {
                for (channel, value) in sample.iter_mut().enumerate() {
                    *value = filter.run(&mut state[channel], *value);
                }
            }
            // Both channels get the same gain, so the image stays put.
            let mut gain = 1.0;
            if let Some(gate) = &mut self.gate {
                gain *= gate.step(sample[0].abs().max(sample[1].abs()));
            }
            if let Some(compressor) = &mut self.compressor {
                let peak = (sample[0] * gain).abs().max((sample[1] * gain).abs());
                gain *= compressor.step(peak);
            }
            pair[0] = (sample[0] * gain) as f32;
            pair[1] = (sample[1] * gain) as f32;
            if let Some(space) = &mut self.space {
                *pair = space.step(*pair);
            }
        }
    }
}

/// Plays the channels of interleaved stereo `samples` that `channels` asks for.
pub(crate) fn select(channels: Channels, samples: &mut [f32]) {
    let pairs = samples.as_chunks_mut::<2>().0.iter_mut();
    match channels {
        Channels::Stereo => {}
        Channels::Left => pairs.for_each(|pair| pair[1] = pair[0]),
        Channels::Right => pairs.for_each(|pair| pair[0] = pair[1]),
        Channels::Mono => pairs.for_each(|pair| {
            let mono = (pair[0] + pair[1]) * 0.5;
            *pair = [mono, mono];
        }),
        Channels::Swap => pairs.for_each(|pair| pair.swap(0, 1)),
        // Picked as the source is read (see [`tap`]).
        Channels::One(_) | Channels::Pair(..) => {}
    }
}

/// Which sound of its source a clip plays: the audio stream and channels
/// its `audio.stream` and `audio.channels` pick.
pub(crate) fn tap(media: &dukcut_core::Media) -> dukcut_media::Tap {
    dukcut_media::Tap {
        stream: media.stream,
        pick: media.pick,
    }
}

/// The gains of the left and right channels at `pan`, from -1 (left) to 1
/// (right): a balance control. The side panned toward stays as it is; the
/// other follows a quarter sine from 1 at the center to 0 at the edge, so
/// it is 3 dB down halfway.
pub(crate) fn pan_gains(pan: f64) -> [f32; 2] {
    let pan = pan.clamp(-1.0, 1.0);
    let far = ((1.0 - pan.abs()) * PI / 2.0).sin() as f32;
    match pan {
        p if p < 0.0 => [1.0, far],
        p if p > 0.0 => [far, 1.0],
        _ => [1.0, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dukcut_core::project::EqBand;

    const RATE: u32 = 48_000;

    fn db(value: f64) -> f64 {
        20.0 * value.log10()
    }

    /// A sine at `hz` and `level` (linear peak) in both channels.
    fn sine(hz: f64, level: f64, seconds: f64) -> Vec<f32> {
        (0..(seconds * RATE as f64) as usize)
            .flat_map(|n| {
                let value = (level * (2.0 * PI * hz * n as f64 / RATE as f64).sin()) as f32;
                [value, value]
            })
            .collect()
    }

    /// Amplitude of the `hz` component of the left channel from `from` seconds on.
    fn component(samples: &[f32], hz: f64, from: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        let first = (from * RATE as f64) as usize;
        let count = samples.len() / 2 - first;
        for n in first..first + count {
            let phase = 2.0 * PI * hz * n as f64 / RATE as f64;
            re += samples[2 * n] as f64 * phase.cos();
            im += samples[2 * n] as f64 * phase.sin();
        }
        2.0 * (re * re + im * im).sqrt() / count as f64
    }

    fn chain<'a>(
        highpass: Option<f64>,
        lowpass: Option<f64>,
        eq: &'a [EqBand],
        gate: Option<&'a Gate>,
        compressor: Option<&'a Compressor>,
    ) -> Chain<'a> {
        Chain {
            denoise: None,
            highpass,
            lowpass,
            eq,
            gate,
            compressor,
            delay: None,
            reverb: None,
        }
    }

    #[test]
    fn butterworth_filters_are_3_db_down_at_the_cutoff_and_12_db_per_octave() {
        let high = Biquad::highpass(RATE, 1000.0, FRAC_1_SQRT_2);
        let low = Biquad::lowpass(RATE, 1000.0, FRAC_1_SQRT_2);
        for filter in [high, low] {
            assert!((db(filter.response(RATE, 1000.0)) - -3.01).abs() < 0.01);
        }
        // An analog second-order Butterworth: 1 / (1 + (f/fc)^±4), close
        // to it well below Nyquist.
        let analog = |ratio: f64| -10.0 * (1.0 + ratio.powi(4)).log10();
        for (freq, ratio) in [(250.0, 4.0), (500.0, 2.0), (2000.0, 0.5)] {
            let found = db(high.response(RATE, freq));
            assert!((found - analog(ratio)).abs() < 0.2, "{freq} Hz: {found}");
        }
        assert!((db(low.response(RATE, 2000.0)) - analog(2.0)).abs() < 0.3);
        assert!((db(low.response(RATE, 100.0))).abs() < 0.01);
        assert!((db(high.response(RATE, 10_000.0))).abs() < 0.01);
    }

    #[test]
    fn eq_bands_boost_and_cut_where_they_should() {
        let peak = Biquad::band(RATE, EqKind::Peak, 3000.0, 6.0, 1.0);
        assert!((db(peak.response(RATE, 3000.0)) - 6.0).abs() < 1e-9);
        assert!(db(peak.response(RATE, 100.0)).abs() < 0.05);
        assert!(db(peak.response(RATE, 20_000.0)).abs() < 0.5);
        let cut = Biquad::band(RATE, EqKind::Peak, 3000.0, -9.0, 4.0);
        assert!((db(cut.response(RATE, 3000.0)) - -9.0).abs() < 1e-9);
        // Narrow: an octave away it barely acts.
        assert!(db(cut.response(RATE, 6000.0)).abs() < 0.5);

        let low = Biquad::band(RATE, EqKind::LowShelf, 200.0, 6.0, FRAC_1_SQRT_2);
        assert!((db(low.response(RATE, 20.0)) - 6.0).abs() < 0.1);
        assert!((db(low.response(RATE, 200.0)) - 3.0).abs() < 0.01);
        assert!(db(low.response(RATE, 5000.0)).abs() < 0.05);
        let high = Biquad::band(RATE, EqKind::HighShelf, 5000.0, -6.0, FRAC_1_SQRT_2);
        assert!((db(high.response(RATE, 20_000.0)) - -6.0).abs() < 0.2);
        assert!((db(high.response(RATE, 5000.0)) - -3.0).abs() < 0.01);
        assert!(db(high.response(RATE, 100.0)).abs() < 0.05);
    }

    #[test]
    fn running_a_filter_matches_its_response() {
        let bands = [EqBand {
            kind: EqKind::Peak,
            freq: 1000.0,
            gain_db: 9.0,
            q: 2.0,
        }];
        let mut processor =
            Processor::new(chain(Some(100.0), None, &bands, None, None), RATE).expect("a chain");
        for (hz, wanted) in [(1000.0, 9.0), (50.0, -12.3)] {
            let mut samples = sine(hz, 0.1, 1.0);
            processor.process(&mut samples);
            let found = db(component(&samples, hz, 0.5) / 0.1);
            let expected = db(
                Biquad::highpass(RATE, 100.0, FRAC_1_SQRT_2).response(RATE, hz)
                    * Biquad::band(RATE, EqKind::Peak, 1000.0, 9.0, 2.0).response(RATE, hz),
            );
            assert!(
                (found - expected).abs() < 0.05,
                "{hz} Hz: {found} vs {expected}"
            );
            assert!((found - wanted).abs() < 0.3, "{hz} Hz: {found}");
        }
    }

    #[test]
    fn the_compressor_reaches_the_reduction_its_curve_predicts() {
        let compressor = Compressor {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            ..Compressor::default()
        };
        // A peak 14 dB over the threshold comes out 3.5 dB over it.
        let mut processor =
            Processor::new(chain(None, None, &[], None, Some(&compressor)), RATE).unwrap();
        let mut loud = sine(600.0, amplitude(-6.0), 2.0);
        processor.process(&mut loud);
        let found = db(component(&loud, 600.0, 1.0));
        assert!((found - -16.5).abs() < 0.15, "{found}");
        // Below the threshold it does nothing at all.
        let mut processor =
            Processor::new(chain(None, None, &[], None, Some(&compressor)), RATE).unwrap();
        let quiet = sine(600.0, amplitude(-30.0), 1.0);
        let mut out = quiet.clone();
        processor.process(&mut out);
        assert_eq!(out, quiet);
        // The soft knee bends the curve only within it.
        let soft = CompressorState::new(
            RATE,
            &Compressor {
                knee_db: 10.0,
                ..compressor.clone()
            },
        );
        assert_eq!(soft.reduction(amplitude(-26.0)), 0.0);
        assert!((soft.reduction(amplitude(-20.0)) - 0.9375).abs() < 1e-9);
        assert!((soft.reduction(amplitude(-6.0)) - 10.5).abs() < 1e-9);
    }

    #[test]
    fn the_gate_closes_on_a_quiet_bed_and_opens_for_a_tone() {
        let gate = Gate {
            threshold_db: -40.0,
            range_db: -30.0,
            ..Gate::default()
        };
        let mut processor =
            Processor::new(chain(None, None, &[], Some(&gate), None), RATE).unwrap();
        // 1 s of a -60 dBFS bed, then 1 s of a -10 dBFS tone, then the bed.
        let mut samples = sine(300.0, amplitude(-60.0), 1.0);
        samples.extend(sine(300.0, amplitude(-10.0), 1.0));
        samples.extend(sine(300.0, amplitude(-60.0), 1.0));
        let input = samples.clone();
        processor.process(&mut samples);
        let level = |from: f64, to: f64| {
            let range = 2 * (from * RATE as f64) as usize..2 * (to * RATE as f64) as usize;
            let (a, b) = (&samples[range.clone()], &input[range]);
            db(peak(a) as f64 / peak(b) as f64)
        };
        assert!(
            (level(0.0, 1.0) - -30.0).abs() < 1e-4,
            "{}",
            level(0.0, 1.0)
        );
        assert!(level(1.05, 1.95).abs() < 1e-4, "{}", level(1.05, 1.95));
        // Held open, then closed again after its release.
        assert!(level(2.0, 2.05).abs() < 0.1);
        assert!((level(2.5, 3.0) - -30.0).abs() < 1e-4);
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
    }

    #[test]
    fn processing_does_not_depend_on_chunk_sizes() {
        let bands = [EqBand {
            kind: EqKind::HighShelf,
            freq: 4000.0,
            gain_db: 3.0,
            q: FRAC_1_SQRT_2,
        }];
        let (gate, compressor) = (Gate::default(), Compressor::default());
        let mut input = sine(220.0, 0.3, 1.0);
        input.extend(sine(1800.0, 0.001, 1.0));
        input.extend(sine(90.0, 0.9, 1.0));
        let run = |chunk: usize| {
            let mut processor = Processor::new(
                chain(
                    Some(80.0),
                    Some(9000.0),
                    &bands,
                    Some(&gate),
                    Some(&compressor),
                ),
                RATE,
            )
            .unwrap();
            let mut samples = input.clone();
            for part in samples.chunks_mut(chunk * 2) {
                processor.process(part);
            }
            samples
        };
        let whole = run(input.len());
        assert_eq!(run(1), whole);
        assert_eq!(run(1600), whole);
    }

    #[test]
    fn channels_and_pan() {
        let source = [0.5f32, -0.25];
        let picked = |channels| {
            let mut samples = source;
            select(channels, &mut samples);
            samples
        };
        assert_eq!(picked(Channels::Stereo), [0.5, -0.25]);
        assert_eq!(picked(Channels::Left), [0.5, 0.5]);
        assert_eq!(picked(Channels::Right), [-0.25, -0.25]);
        assert_eq!(picked(Channels::Mono), [0.125, 0.125]);
        assert_eq!(picked(Channels::Swap), [-0.25, 0.5]);
        assert_eq!(pan_gains(0.0), [1.0, 1.0]);
        assert_eq!(pan_gains(-1.0), [1.0, 0.0]);
        assert_eq!(pan_gains(1.0), [0.0, 1.0]);
        let [left, right] = pan_gains(0.5);
        assert!((db(left as f64) - -3.01).abs() < 0.01 && right == 1.0);
    }
}
