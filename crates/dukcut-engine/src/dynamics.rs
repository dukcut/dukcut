//! Sound processing on interleaved stereo: a peak limiter, a ducker and a
//! loudness meter.
//!
//! Each works one sample at a time and keeps its state between calls, so
//! its output does not depend on how the input is divided into chunks.

use std::collections::VecDeque;

use dukcut_core::timeline::Duck;

/// Seconds the limiter looks ahead: how early it starts lowering the gain
/// before a peak, and so how long the gain takes to go down.
const LOOKAHEAD: f64 = 0.005;

/// Linear amplitude of a level in decibels.
pub fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// A look-ahead peak limiter: no output sample exceeds the ceiling.
///
/// For every input sample it works out the gain that would bring it to the
/// ceiling. The gain applied to a sample is the average, over the look-ahead
/// window, of the lowest such gain in the window before each point. Every
/// one of those minimums covers the sample itself, so their average never
/// lets it past the ceiling, and the gain reaches its lowest point with a
/// smooth ramp instead of a jump. After a peak the gain recovers along an
/// exponential release. Both channels always get the same gain.
pub struct Limiter {
    ceiling: f32,
    /// Window length in samples; the output lags the input by one less.
    window: usize,
    /// Each step, the gain moves this fraction of the way back up.
    recovery: f32,
    /// Index of the next input sample.
    index: u64,
    /// Ascending gains of the window, as `(index, gain)`: the front is the lowest.
    lowest: VecDeque<(u64, f32)>,
    /// The released gain at the last step.
    released: f32,
    /// The last `window` released gains and their sum.
    recent: VecDeque<f32>,
    sum: f64,
    /// Input samples waiting for their gain.
    delayed: VecDeque<[f32; 2]>,
}

impl Limiter {
    /// `ceiling` is linear; `release` is in seconds.
    pub fn new(rate: u32, ceiling: f64, release: f64) -> Self {
        let window = ((LOOKAHEAD * rate as f64).round() as usize).max(1);
        Limiter {
            ceiling: ceiling as f32,
            window,
            recovery: (1.0 - (-1.0 / (release * rate as f64)).exp()) as f32,
            index: 0,
            lowest: VecDeque::new(),
            released: 1.0,
            recent: VecDeque::from(vec![1.0; window]),
            sum: window as f64,
            delayed: VecDeque::from(vec![[0.0; 2]; window - 1]),
        }
    }

    /// How many samples the output lags behind the input.
    pub fn latency(&self) -> usize {
        self.window - 1
    }

    /// Limits `input` and appends one output sample per input sample to
    /// `output`, each `latency()` samples late; the first ones out stand for
    /// silence before the input began.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        for &[left, right] in input.as_chunks::<2>().0 {
            let peak = left.abs().max(right.abs());
            let wanted = match peak > self.ceiling {
                true => self.ceiling / peak,
                false => 1.0,
            };
            while self.lowest.back().is_some_and(|&(_, gain)| gain >= wanted) {
                self.lowest.pop_back();
            }
            self.lowest.push_back((self.index, wanted));
            while self
                .lowest
                .front()
                .is_some_and(|&(at, _)| at + (self.window as u64) <= self.index)
            {
                self.lowest.pop_front();
            }
            let held = self.lowest.front().map_or(1.0, |&(_, gain)| gain);
            // Down at once, back up gradually; it settles exactly so that
            // the state forgets old peaks entirely.
            self.released = if held <= self.released {
                held
            } else {
                let next = self.released + (held - self.released) * self.recovery;
                if held - next < 1e-6 { held } else { next }
            };
            self.sum += self.released as f64 - self.recent.pop_front().unwrap_or(1.0) as f64;
            self.recent.push_back(self.released);
            let gain = (self.sum / self.window as f64) as f32;

            self.delayed.push_back([left, right]);
            let [left, right] = self.delayed.pop_front().unwrap_or_default();
            let limit = |sample: f32| (sample * gain).clamp(-self.ceiling, self.ceiling);
            output.extend([limit(left), limit(right)]);
            self.index += 1;
        }
    }
}

/// Lowers one track while others play: works out, sample by sample, the gain
/// to apply to it from the level of the tracks it ducks under.
///
/// It decides a little late: the gain it returns is for the sample `lead()`
/// steps before the trigger sample it was given, so that the sound can go
/// down ahead of the trigger and be fully down when the trigger begins.
pub struct Ducker {
    /// Mean square level of the trigger, smoothed over about 10 ms.
    level: f32,
    smoothing: f32,
    threshold: f32,
    /// Whether the trigger was above the threshold, for the last `lead - attack` samples.
    above: VecDeque<bool>,
    look: usize,
    /// Samples since the trigger was last above the threshold, counted at
    /// `attack` samples ahead of the sample being decided.
    since: u64,
    /// How many samples after being above the gain starts to come back up.
    stays: u64,
    /// Current gain reduction, in dB, and how far it moves per sample.
    db: f64,
    amount: f64,
    down: f64,
    up: f64,
    gain: f32,
}

/// How long the trigger level is averaged over, in seconds.
const DETECTOR: f64 = 0.01;

impl Ducker {
    /// `lead` is the delay, in samples, that the rest of the mix runs
    /// behind the trigger: at least `duck.attack` in samples.
    pub fn new(rate: u32, duck: &Duck, lead: usize) -> Self {
        let rate = rate as f64;
        let attack = (duck.attack * rate).round() as usize;
        assert!(
            attack <= lead,
            "the mix must lead the ducking by its attack"
        );
        let step = |seconds: f64| match seconds * rate {
            samples if samples >= 1.0 => -duck.amount_db / samples,
            _ => f64::INFINITY,
        };
        Ducker {
            level: 0.0,
            smoothing: (1.0 - (-1.0 / (DETECTOR * rate)).exp()) as f32,
            threshold: amplitude(duck.threshold_db).powi(2) as f32,
            above: VecDeque::new(),
            look: lead - attack,
            since: u64::MAX,
            stays: attack as u64 + (duck.hold * rate).round() as u64,
            db: 0.0,
            amount: duck.amount_db,
            down: step(duck.attack),
            up: step(duck.release),
            gain: 1.0,
        }
    }

    /// Takes the next trigger sample and returns the linear gain for the
    /// ducked sample `lead` samples before it.
    pub fn step(&mut self, [left, right]: [f32; 2]) -> f32 {
        let power = (left * left + right * right) / 2.0;
        self.level += (power - self.level) * self.smoothing;
        self.above.push_back(self.level >= self.threshold);
        self.since = self.since.saturating_add(1);
        if self.above.len() > self.look && self.above.pop_front() == Some(true) {
            self.since = 0;
        }
        let target = match self.since <= self.stays {
            true => self.amount,
            false => 0.0,
        };
        let db = match target < self.db {
            true => (self.db - self.down).max(target),
            false => (self.db + self.up).min(target),
        };
        if db != self.db {
            self.db = db;
            self.gain = amplitude(db) as f32;
        }
        self.gain
    }
}

/// A second-order IIR filter.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

/// The two stages of the K-weighting filter of ITU-R BS.1770 for a sample
/// rate: a high shelf that models the head, then a high-pass. The standard
/// lists coefficients for 48 kHz only; these come from the analog
/// prototypes behind them (as in libebur128), so any rate gets its own.
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let rate = rate as f64;
    let (f0, gain, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let vh = 10f64.powf(gain / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let high_pass = Biquad {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    };
    [shelf, high_pass]
}

/// Integrated loudness of stereo sound, per ITU-R BS.1770-4 and EBU R128:
/// K-weighted mean square over 400 ms blocks that overlap by 75%, gated
/// at −70 LUFS and then 10 LU below the loudness of the blocks that pass.
///
/// It keeps one number per 100 ms of sound, so a long timeline costs a few
/// hundred kilobytes an hour.
pub struct LoudnessMeter {
    filters: [Biquad; 2],
    /// Filter state per channel and stage: the last two inputs and outputs.
    state: [[[f64; 4]; 2]; 2],
    /// Samples per 100 ms step.
    step: usize,
    /// Weighted energy summed over both channels, and samples, in the current step.
    energy: f64,
    count: usize,
    /// Energy of each finished step.
    steps: Vec<f64>,
    /// Channels measured: 2, or 1 for the left only.
    channels: usize,
}

impl LoudnessMeter {
    pub fn new(rate: u32) -> Self {
        LoudnessMeter {
            filters: k_weighting(rate),
            state: [[[0.0; 4]; 2]; 2],
            step: ((rate as f64 / 10.0).round() as usize).max(1),
            energy: 0.0,
            count: 0,
            steps: Vec::new(),
            channels: 2,
        }
    }

    /// A meter for the mix of `timeline` as it is delivered: a mono mix,
    /// the same on both sides, is measured as the one channel it is.
    pub fn of(timeline: &dukcut_core::Timeline) -> Self {
        let mut meter = LoudnessMeter::new(timeline.sample_rate);
        if timeline.channels == dukcut_core::project::AudioLayout::Mono {
            meter.channels = 1;
        }
        meter
    }

    /// Takes more interleaved stereo samples.
    pub fn push(&mut self, samples: &[f32]) {
        for pair in samples.as_chunks::<2>().0 {
            for (channel, &sample) in pair.iter().enumerate().take(self.channels) {
                let mut x = sample as f64;
                for (filter, s) in self.filters.iter().zip(&mut self.state[channel]) {
                    let y = filter.b[0] * x + filter.b[1] * s[0] + filter.b[2] * s[1]
                        - filter.a[0] * s[2]
                        - filter.a[1] * s[3];
                    *s = [x, s[0], y, s[2]];
                    x = y;
                }
                self.energy += x * x;
            }
            self.count += 1;
            if self.count == self.step {
                self.steps.push(self.energy);
                (self.energy, self.count) = (0.0, 0);
            }
        }
    }

    /// The integrated loudness in LUFS of everything pushed so far, or
    /// `None` when it is too short or too quiet to measure.
    pub fn integrated(&self) -> Option<f64> {
        let blocks: Vec<f64> = self
            .steps
            .windows(4)
            .map(|four| four.iter().sum::<f64>() / (4 * self.step) as f64)
            .collect();
        let lufs = |mean_square: f64| -0.691 + 10.0 * mean_square.log10();
        let gated_mean = |threshold: f64| {
            let passing: Vec<f64> = blocks
                .iter()
                .copied()
                .filter(|&block| block > 0.0 && lufs(block) > threshold)
                .collect();
            (!passing.is_empty()).then(|| passing.iter().sum::<f64>() / passing.len() as f64)
        };
        let relative = lufs(gated_mean(-70.0)?) - 10.0;
        gated_mean(relative.max(-70.0)).map(lufs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A stereo sine of `amplitude` at `hz`, `seconds` long, in either or both channels.
    fn sine(rate: u32, hz: f64, amplitude: f64, seconds: f64, channels: [bool; 2]) -> Vec<f32> {
        let count = (seconds * rate as f64) as usize;
        (0..count)
            .flat_map(|n| {
                let value = (amplitude
                    * (2.0 * std::f64::consts::PI * hz * n as f64 / rate as f64).sin())
                    as f32;
                channels.map(|on| if on { value } else { 0.0 })
            })
            .collect()
    }

    fn measure(rate: u32, samples: &[f32]) -> f64 {
        let mut meter = LoudnessMeter::new(rate);
        meter.push(samples);
        meter.integrated().unwrap()
    }

    #[test]
    fn k_weighting_matches_the_coefficients_the_standard_lists_for_48_khz() {
        let [shelf, high_pass] = k_weighting(48_000);
        let expected_shelf = (
            [1.53512485958697, -2.69169618940638, 1.19839281085285],
            [-1.69065929318241, 0.73248077421585],
        );
        let expected_high_pass = ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621]);
        for ((b, a), (eb, ea)) in [(shelf.b, shelf.a), (high_pass.b, high_pass.a)]
            .into_iter()
            .zip([expected_shelf, expected_high_pass])
        {
            for (found, wanted) in b.iter().chain(&a).zip(eb.iter().chain(&ea)) {
                assert!((found - wanted).abs() < 1e-8, "{found} vs {wanted}");
            }
        }
    }

    #[test]
    fn the_meter_reads_the_reference_signals() {
        // BS.1770: a 0 dBFS 1 kHz sine in one channel reads -3.01 LKFS.
        let one = measure(RATE, &sine(RATE, 1000.0, 1.0, 5.0, [true, false]));
        assert!((one - -3.01).abs() < 0.05, "{one}");
        // The same in both channels carries twice the energy.
        let both = measure(RATE, &sine(RATE, 1000.0, 1.0, 5.0, [true, true]));
        assert!((both - 0.0).abs() < 0.05, "{both}");
        // EBU Tech 3341 case 1 and 2: stereo sine at -23 and -33 dBFS reads -23 and -33 LUFS.
        for (level, hz) in [(-23.0, 1000.0), (-23.0, 997.0), (-33.0, 1000.0)] {
            let found = measure(RATE, &sine(RATE, hz, amplitude(level), 20.0, [true, true]));
            assert!((found - level).abs() < 0.1, "{hz} Hz at {level}: {found}");
        }
        // Other rates have their own filters and read the same.
        for rate in [44_100, 32_000, 96_000, 22_050] {
            let found = measure(
                rate,
                &sine(rate, 1000.0, amplitude(-23.0), 10.0, [true, true]),
            );
            assert!((found - -23.0).abs() < 0.1, "{rate} Hz: {found}");
        }
    }

    #[test]
    fn the_meter_gates_silence_and_quiet_parts() {
        // EBU Tech 3341 case 3: -36, -23, -36 dBFS for 10, 60, 10 s reads -23.
        let mut samples = sine(RATE, 1000.0, amplitude(-36.0), 10.0, [true, true]);
        samples.extend(sine(RATE, 1000.0, amplitude(-23.0), 60.0, [true, true]));
        samples.extend(sine(RATE, 1000.0, amplitude(-36.0), 10.0, [true, true]));
        let found = measure(RATE, &samples);
        assert!((found - -23.0).abs() < 0.1, "{found}");
        // Silence counts for nothing, and only silence has no loudness.
        let mut samples = vec![0.0; RATE as usize * 20];
        samples.extend(sine(RATE, 1000.0, amplitude(-23.0), 10.0, [true, true]));
        assert!((measure(RATE, &samples) - -23.0).abs() < 0.1);
        let mut meter = LoudnessMeter::new(RATE);
        meter.push(&vec![0.0; RATE as usize * 4]);
        assert_eq!(meter.integrated(), None);
    }

    fn limit(limiter: &mut Limiter, input: &[f32], chunk: usize) -> Vec<f32> {
        let mut output = Vec::new();
        for part in input.chunks(chunk * 2) {
            limiter.process(part, &mut output);
        }
        output
    }

    #[test]
    fn the_limiter_keeps_a_loud_sine_under_the_ceiling_without_distorting_it() {
        let ceiling = amplitude(-1.0);
        let mut limiter = Limiter::new(RATE, ceiling, 0.1);
        // 6 dB over full scale.
        let input = sine(RATE, 1000.0, 2.0, 2.0, [true, true]);
        let output = limit(&mut limiter, &input, 4096);
        assert_eq!(output.len(), input.len());
        let peak = output.iter().fold(0f32, |peak, s| peak.max(s.abs()));
        assert!(peak <= ceiling as f32, "{peak}");
        assert!(peak > ceiling as f32 * 0.99, "{peak}");
        // Once settled, the output is the input scaled: what is left after
        // taking the scaled input away is distortion.
        let latency = limiter.latency();
        let settled = 2 * (RATE as usize / 2);
        let (mut signal, mut error) = (0.0, 0.0);
        let scale = ceiling / 2.0;
        for (n, out) in output[settled..].iter().enumerate() {
            let wanted = input[settled + n - 2 * latency] as f64 * scale;
            signal += wanted * wanted;
            error += (*out as f64 - wanted).powi(2);
        }
        let distortion_db = 10.0 * (error / signal).log10();
        assert!(distortion_db < -60.0, "{distortion_db} dB");
    }

    #[test]
    fn the_limiter_links_channels_and_leaves_quiet_sound_alone() {
        let mut limiter = Limiter::new(RATE, amplitude(-1.0), 0.1);
        // Loud on the left only: the right is lowered by the same gain.
        let input: Vec<f32> = sine(RATE, 440.0, 1.5, 1.0, [true, false])
            .chunks(2)
            .flat_map(|pair| [pair[0], pair[0] * 0.1])
            .collect();
        let output = limit(&mut limiter, &input, 1024);
        for (n, pair) in output.chunks(2).enumerate().skip(RATE as usize / 2) {
            if pair[0].abs() > 0.01 {
                assert!(
                    (pair[1] / pair[0] - 0.1).abs() < 1e-3,
                    "sample {n}: {pair:?}"
                );
            }
        }
        // Below the ceiling nothing changes but the delay.
        let mut limiter = Limiter::new(RATE, amplitude(-1.0), 0.1);
        let input = sine(RATE, 440.0, 0.5, 1.0, [true, true]);
        let output = limit(&mut limiter, &input, 1024);
        let latency = 2 * limiter.latency();
        assert_eq!(&output[latency..], &input[..input.len() - latency]);
    }

    #[test]
    fn processing_does_not_depend_on_chunk_sizes() {
        // Bursts of loud tone over a quiet one.
        let input: Vec<f32> = sine(RATE, 220.0, 0.3, 6.0, [true, true])
            .iter()
            .enumerate()
            .map(|(n, s)| match (n / 2 / 7000) % 3 {
                0 => s * 5.0,
                _ => *s,
            })
            .collect();
        let limited = |chunk: usize| limit(&mut Limiter::new(RATE, 0.8, 0.05), &input, chunk);
        let whole = limited(input.len());
        assert_eq!(limited(1024), whole);
        assert_eq!(limited(4096), whole);
        assert_eq!(limited(1), whole);

        let duck = Duck {
            under: vec![1],
            amount_db: -12.0,
            threshold_db: -30.0,
            attack: 0.1,
            hold: 0.2,
            release: 0.4,
        };
        let gains = |chunk: usize| {
            let mut ducker = Ducker::new(RATE, &duck, RATE as usize / 5);
            let mut gains = Vec::new();
            for part in input.chunks(chunk * 2) {
                gains.extend(part.as_chunks::<2>().0.iter().map(|s| ducker.step(*s)));
            }
            gains
        };
        let whole = gains(input.len());
        assert_eq!(gains(1024), whole);
        assert_eq!(gains(4096), whole);

        let meter = |chunk: usize| {
            let mut meter = LoudnessMeter::new(RATE);
            input.chunks(chunk * 2).for_each(|part| meter.push(part));
            meter.integrated()
        };
        assert_eq!(meter(1024), meter(4096));
    }

    #[test]
    fn ducking_goes_down_ahead_of_the_trigger_and_back_up_after_it() {
        let duck = Duck {
            under: vec![1],
            amount_db: -12.0,
            threshold_db: -40.0,
            attack: 0.1,
            hold: 0.25,
            release: 0.5,
        };
        // The mix runs 0.2 s behind the trigger.
        let lead = RATE as usize / 5;
        let mut ducker = Ducker::new(RATE, &duck, lead);
        // Silence for 1 s, a tone for 1 s, silence for 2 s.
        let mut trigger = vec![0.0; RATE as usize * 2];
        trigger.extend(sine(RATE, 300.0, 0.3, 1.0, [true, true]));
        trigger.extend(vec![0.0; RATE as usize * 4]);
        let gains: Vec<f64> = trigger
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| 20.0 * (ducker.step(*s) as f64).log10())
            .skip(lead)
            .collect();
        let at = |seconds: f64| gains[(seconds * RATE as f64) as usize];
        assert_eq!(at(0.85), 0.0, "before the attack begins");
        assert!((at(0.95) - -6.0).abs() < 0.2, "halfway down: {}", at(0.95));
        assert!((at(1.003) - -12.0).abs() < 1e-5, "fully down as it starts");
        assert!((at(1.5) - -12.0).abs() < 1e-5);
        // The level takes about 60 ms to fall below the threshold, then holds.
        assert!((at(2.3) - -12.0).abs() < 1e-5, "held");
        assert!((at(2.06 + 0.25 + 0.25) - -6.0).abs() < 0.3, "{}", at(2.56));
        assert_eq!(at(2.9), 0.0, "back up");
        // Each step is small: no clicks.
        let largest = gains
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f64::max);
        assert!(largest < 0.01, "{largest} dB in one sample");
    }
}
