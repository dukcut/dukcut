//! Effects that put a track's sound in a space: echoes (a feedback delay,
//! straight or ping-pong) and an algorithmic reverb.
//!
//! Both run on interleaved stereo one sample at a time with state kept
//! between calls, so their output does not depend on how the sound is
//! divided into chunks, and both start from the state silence leaves.
//! Nothing in them is random or modulated: the same sound in gives the
//! same samples out.

use dukcut_core::project::{Delay, Reverb};

/// State this small is flushed to zero, so a tail ringing out in silence
/// does not crawl through subnormal numbers.
const TINY: f32 = 1e-20;

fn flush(value: f32) -> f32 {
    match value.abs() < TINY {
        true => 0.0,
        false => value,
    }
}

/// A delay line of a fixed length: what goes in comes out that many
/// samples later.
struct Line {
    buffer: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(length: usize) -> Self {
        Line {
            buffer: vec![0.0; length.max(1)],
            at: 0,
        }
    }

    /// The sample that went in `length` samples ago.
    fn out(&self) -> f32 {
        self.buffer[self.at]
    }

    /// Takes the next sample, after [`Line::out`] has been read.
    fn push(&mut self, value: f32) {
        self.buffer[self.at] = flush(value);
        self.at += 1;
        if self.at == self.buffer.len() {
            self.at = 0;
        }
    }
}

/// Echoes every `time`, each `feedback` times the one before; in ping-pong,
/// the sum of both channels echoes left, then right, then left.
pub(crate) struct Echo {
    lines: [Line; 2],
    feedback: f32,
    dry: f32,
    wet: f32,
    ping_pong: bool,
}

impl Echo {
    pub fn new(rate: u32, delay: &Delay) -> Self {
        let length = (delay.time * rate as f64).round() as usize;
        Echo {
            lines: [Line::new(length), Line::new(length)],
            feedback: delay.feedback as f32,
            dry: (1.0 - delay.mix) as f32,
            wet: delay.mix as f32,
            ping_pong: delay.ping_pong,
        }
    }

    fn step(&mut self, [left, right]: [f32; 2]) -> [f32; 2] {
        let echoed = [self.lines[0].out(), self.lines[1].out()];
        let fed = match self.ping_pong {
            true => [
                0.5 * (left + right) + self.feedback * echoed[1],
                self.feedback * echoed[0],
            ],
            false => [
                left + self.feedback * echoed[0],
                right + self.feedback * echoed[1],
            ],
        };
        self.lines[0].push(fed[0]);
        self.lines[1].push(fed[1]);
        [
            self.dry * left + self.wet * echoed[0],
            self.dry * right + self.wet * echoed[1],
        ]
    }
}

/// Freeverb's comb filter lengths, in samples at 44.1 kHz; the right side
/// adds [`SPREAD`] to each.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
/// The most the damping lowpass in a comb's loop keeps of its last output.
const MOST_DAMPING: f32 = 0.4;

/// A feedback comb with a one-pole lowpass in its loop: what goes round
/// loses `gain` at low frequencies and more at high ones.
struct Comb {
    line: Line,
    gain: f32,
    /// What goes in is scaled so a comb passes white noise at unit power.
    scale: f32,
    damping: f32,
    low: f32,
}

impl Comb {
    fn step(&mut self, input: f32) -> f32 {
        let out = self.line.out();
        self.low = flush(out * (1.0 - self.damping) + self.low * self.damping);
        self.line.push(input * self.scale + self.low * self.gain);
        out
    }
}

/// Schroeder's all-pass section: it smears the sound in time and passes
/// every frequency at the same level. (Freeverb's own sections are not
/// quite all-passes and add about 10 dB.)
struct AllPass {
    line: Line,
}

impl AllPass {
    fn step(&mut self, input: f32) -> f32 {
        let held = self.line.out();
        let fed = input + 0.5 * held;
        self.line.push(fed);
        held - 0.5 * fed
    }
}

/// Eight combs in parallel, then four all-passes, on each side, fed the
/// sum of both channels after a pre-delay. Each comb's loop gain is set
/// from its length so that its sound dies away by 60 dB in `decay` seconds
/// (at low frequencies: damping shortens the highs).
pub(crate) struct Room {
    pre: Line,
    sides: [(Vec<Comb>, Vec<AllPass>); 2],
    dry: f32,
    wet: f32,
}

impl Room {
    pub fn new(rate: u32, reverb: &Reverb) -> Self {
        let scale = rate as f64 / 44_100.0;
        let length = |samples: usize| ((samples as f64 * scale).round() as usize).max(1);
        let side = |spread: usize| {
            let combs = COMBS
                .iter()
                .map(|&samples| {
                    let samples = length(samples + spread);
                    let gain = 10f64.powf(-3.0 * samples as f64 / (reverb.decay * rate as f64));
                    Comb {
                        line: Line::new(samples),
                        gain: gain as f32,
                        scale: ((1.0 - gain * gain).sqrt() / (COMBS.len() as f64).sqrt()) as f32,
                        damping: reverb.damping as f32 * MOST_DAMPING,
                        low: 0.0,
                    }
                })
                .collect();
            let allpasses = ALLPASSES
                .iter()
                .map(|&samples| AllPass {
                    line: Line::new(length(samples + spread)),
                })
                .collect();
            (combs, allpasses)
        };
        Room {
            pre: Line::new((reverb.pre_delay * rate as f64).round() as usize),
            sides: [side(0), side(SPREAD)],
            dry: (1.0 - reverb.mix) as f32,
            wet: reverb.mix as f32,
        }
    }

    fn step(&mut self, [left, right]: [f32; 2]) -> [f32; 2] {
        // A pre-delay of 0 samples is a line of one: one sample late,
        // which nobody hears.
        let input = self.pre.out();
        self.pre.push(0.5 * (left + right));
        let wet = self.sides.each_mut().map(|(combs, allpasses)| {
            let mut sum = combs.iter_mut().map(|comb| comb.step(input)).sum::<f32>();
            for allpass in allpasses {
                sum = allpass.step(sum);
            }
            sum
        });
        [
            self.dry * left + self.wet * wet[0],
            self.dry * right + self.wet * wet[1],
        ]
    }
}

/// A track's delay then reverb, each left out when it is not set or its
/// `mix` is 0.
pub(crate) struct Space {
    echo: Option<Echo>,
    room: Option<Room>,
}

impl Space {
    pub fn new(rate: u32, delay: Option<&Delay>, reverb: Option<&Reverb>) -> Option<Self> {
        let echo = delay
            .filter(|delay| delay.mix > 0.0)
            .map(|delay| Echo::new(rate, delay));
        let room = reverb
            .filter(|reverb| reverb.mix > 0.0)
            .map(|reverb| Room::new(rate, reverb));
        (echo.is_some() || room.is_some()).then_some(Space { echo, room })
    }

    pub fn step(&mut self, mut sample: [f32; 2]) -> [f32; 2] {
        if let Some(echo) = &mut self.echo {
            sample = echo.step(sample);
        }
        if let Some(room) = &mut self.room {
            sample = room.step(sample);
        }
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn run(space: &mut Space, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
        input.iter().map(|sample| space.step(*sample)).collect()
    }

    fn click(seconds: f64) -> Vec<[f32; 2]> {
        let mut input = vec![[0.0; 2]; (seconds * RATE as f64) as usize];
        input[0] = [1.0, 1.0];
        input
    }

    #[test]
    fn echoes_land_every_time_at_levels_that_follow_the_feedback() {
        let delay = Delay {
            time: 0.1,
            feedback: 0.5,
            mix: 0.4,
            ping_pong: false,
        };
        let out = run(
            &mut Space::new(RATE, Some(&delay), None).unwrap(),
            &click(1.0),
        );
        assert_eq!(out[0], [0.6, 0.6]);
        for k in 1..6 {
            let at = k * 4800;
            let wanted = 0.4 * 0.5f32.powi(k as i32 - 1);
            assert!(
                (out[at][0] - wanted).abs() < 1e-6,
                "echo {k}: {:?}",
                out[at]
            );
            // Nothing between them.
            assert!(out[at - 2400..at].iter().all(|s| s[0] == 0.0));
        }
        let delay = Delay {
            ping_pong: true,
            ..delay
        };
        let out = run(
            &mut Space::new(RATE, Some(&delay), None).unwrap(),
            &click(1.0),
        );
        // Left, right, left: the whole of the click each time.
        assert_eq!(out[4800], [0.4, 0.0]);
        assert_eq!(out[9600], [0.0, 0.2]);
        assert_eq!(out[14400], [0.1, 0.0]);
    }

    #[test]
    fn a_reverb_dies_away_by_60_db_in_its_decay() {
        let reverb = Reverb {
            mix: 1.0,
            decay: 0.5,
            damping: 0.0,
            pre_delay: 0.02,
        };
        let mut space = Space::new(RATE, None, Some(&reverb)).unwrap();
        // Noise for 0.5 s, then silence.
        let mut seed = 1u32;
        let mut input: Vec<[f32; 2]> = (0..RATE / 2)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let value = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                [value, value]
            })
            .collect();
        input.extend(vec![[0.0; 2]; RATE as usize * 2]);
        let out = run(&mut space, &input);
        let level = |from: f64| {
            let range = (from * RATE as f64) as usize..((from + 0.05) * RATE as f64) as usize;
            let energy: f64 = out[range.clone()]
                .iter()
                .map(|s| (s[0] as f64).powi(2))
                .sum();
            10.0 * (energy / range.len() as f64).log10()
        };
        // Steady while fed, at about the level of what goes in.
        let fed = level(0.4);
        let input_level = 10.0 * (1.0f64 / 12.0).log10();
        assert!((fed - input_level).abs() < 2.0, "{fed} vs {input_level}");
        // Down 60 dB about `decay` after it stops, counted from 20 dB down
        // so the start of the fall does not count.
        let at = |db: f64| {
            (0..400)
                .map(|n| 0.5 + n as f64 * 0.005)
                .find(|&from| level(from) < fed - db)
                .unwrap()
        };
        let rt = (at(50.0) - at(20.0)) * 2.0;
        assert!((rt - 0.5).abs() < 0.08, "RT60 {rt}");
        // And the two sides differ: it is stereo.
        assert!(out[RATE as usize / 4][0] != out[RATE as usize / 4][1]);
    }
}
