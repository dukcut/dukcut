//! What a visualizer clip draws: the sound it shows, measured.
//!
//! The sound (the mix, one track or one clip, as heard but before the
//! project's loudness gain and limiter) is measured on a grid of
//! [`ANALYSIS_RATE`] points per second counted from the start of the
//! timeline: at each point its level (RMS over 50 ms), its loudest sample
//! up to the next point, or the energy of its spectrum in bands (a Hann
//! window of about 43 ms). Every value depends only on the samples in its
//! own window, and a frame's picture only on the values of a fixed number
//! of points before it (enough for `attack` and `release` to settle), so
//! a frame looks the same whether it is drawn in a piece of a render, in a
//! `--range` render, alone or in a whole render.
//!
//! A render measures what its pieces need once, before they are drawn,
//! and keeps it here for the workers; a frame drawn on its own (`dukcut
//! frame`, a contact sheet) measures only the stretch it needs.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use dukcut_core::project::{ANALYSIS_RATE, Layout, VisualizerKind};
use dukcut_core::{Clip, FrameRate, Hears, Source, Time, Timeline, Visualizer};
use dukcut_render::visualizer::{self as draw, Played};

use crate::beats::Fft;
use crate::mix::Master;

/// The sound a visualizer shows: a copy of its timeline with only that
/// sound left in it, and a key that changes whenever that sound does.
pub(crate) struct Hearing {
    timeline: Timeline,
    solo: Option<usize>,
    pub key: String,
}

/// What a visualizer's timeline sounds like to it, `hears` being whose
/// sound it shows: the clips that play nothing taken out (they cannot
/// change it), and with one track or clip, every other track that plays
/// no part in how that one is heard (by ducking it).
pub(crate) fn listened(timeline: &Timeline, hears: Hears) -> (Timeline, Option<usize>) {
    let mut heard = timeline.clone();
    heard.loudness = None;
    heard.limiter = None;
    heard.compositions.clear();
    let solo = match hears {
        Hears::Mix => None,
        Hears::Track(track) => Some(track),
        Hears::Clip(track, clip) => {
            let mut alone = heard.tracks[track].clips[clip].clone();
            alone.transition = None;
            alone.audio.crossfade = 0.0;
            alone.audio.split = 0.0;
            alone.lead_in = 0;
            alone.lead_out = 0;
            heard.tracks[track].clips = vec![alone];
            Some(track)
        }
    };
    if let Some(solo) = solo {
        let triggers = heard.tracks[solo]
            .duck
            .as_ref()
            .map(|duck| duck.under.clone())
            .unwrap_or_default();
        for (index, track) in heard.tracks.iter_mut().enumerate() {
            if index != solo && !triggers.contains(&index) {
                track.clips.clear();
                track.duck = None;
                track.audio = Default::default();
            }
        }
    }
    for track in &mut heard.tracks {
        // A clip that plays nothing still shapes how its neighbour's sound
        // comes in or goes out: in a transition, or a crossing of sound.
        let crosses = |clip: &dukcut_core::Clip| {
            clip.transition.is_some() || clip.audio.crossfade != 0.0 || clip.audio.split != 0.0
        };
        let declicks = track.audio.crossfade != 0.0;
        let clips = std::mem::take(&mut track.clips);
        let crossed: Vec<bool> = (0..clips.len())
            .map(|at| declicks || crosses(&clips[at]) || clips.get(at + 1).is_some_and(crosses))
            .collect();
        track.clips = clips
            .into_iter()
            .zip(crossed)
            .filter(|(clip, crossed)| clip.plays_audio() || *crossed)
            .map(|(clip, _)| clip)
            .collect();
    }
    (heard, solo)
}

impl Hearing {
    pub(crate) fn of(timeline: &Timeline, hears: Hears) -> Result<Self> {
        let (timeline, solo) = listened(timeline, hears);
        let key = format!(
            "{} solo {solo:?}",
            crate::mix::sound_key(&timeline, &(0..0))?
        );
        Ok(Hearing {
            timeline,
            solo,
            key,
        })
    }

    /// Whether anything in it plays sound during `frames`.
    pub(crate) fn plays_during(&self, frames: &Range<i64>) -> bool {
        self.timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(|clip| {
                clip.plays_audio()
                    && clip.shown().start < frames.end
                    && frames.start < clip.shown().end
            })
    }
}

/// What is measured at each point of the grid.
#[derive(Clone, Debug, PartialEq)]
enum Measure {
    /// Level in dB, a full-scale sine at 0.
    Level,
    /// The loudest sample up to the next point, from 0 to 1.
    Peak,
    /// Energy in `count` bands from `low` to `high` Hz, in dB, a
    /// full-scale sine in one band at 0.
    Bands { count: usize, low: f64, high: f64 },
}

impl Measure {
    fn of(look: &dukcut_core::project::Visualizer) -> Self {
        match look.kind {
            VisualizerKind::Level => Measure::Level,
            VisualizerKind::Waveform => Measure::Peak,
            VisualizerKind::Bars => Measure::Bands {
                count: look.count() as usize,
                low: look.low,
                high: look.high,
            },
        }
    }

    fn width(&self) -> usize {
        match self {
            Measure::Bands { count, .. } => *count,
            _ => 1,
        }
    }
}

/// Values measured at the grid points from `first` on, `width` per point.
struct Measured {
    key: String,
    first: i64,
    width: usize,
    values: Vec<f32>,
}

impl Measured {
    fn covers(&self, points: &Range<i64>) -> bool {
        let end = self.first + (self.values.len() / self.width.max(1)) as i64;
        self.first <= points.start && points.end <= end
    }

    fn at(&self, point: i64) -> &[f32] {
        let row = (point - self.first) as usize;
        &self.values[row * self.width..(row + 1) * self.width]
    }
}

/// What was measured in this process, newest last.
static MEASURED: Mutex<Vec<Arc<Measured>>> = Mutex::new(Vec::new());
/// How many measures are kept.
const KEPT: usize = 32;

/// The measure `key` of `hearing` over `points`, from what was kept when
/// it covers them; measured and kept otherwise.
fn measured(hearing: &Hearing, measure: &Measure, points: Range<i64>) -> Result<Arc<Measured>> {
    let key = format!("{} {measure:?}", hearing.key);
    let kept = MEASURED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(found) = kept
        .iter()
        .rev()
        .find(|kept| kept.key == key && kept.covers(&points))
    {
        return Ok(found.clone());
    }
    drop(kept);
    let values = measure_points(hearing, measure, &points)?;
    let found = Arc::new(Measured {
        key,
        first: points.start,
        width: measure.width(),
        values,
    });
    let mut kept = MEASURED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    kept.push(found.clone());
    if kept.len() > KEPT {
        kept.remove(0);
    }
    Ok(found)
}

/// The sample of grid point `point` at `rate`.
fn point_sample(point: i64, rate: u32) -> i64 {
    (point as i128 * rate as i128).div_euclid(ANALYSIS_RATE as i128) as i64
}

/// The grid point nearest `time`.
fn point_at(time: Time) -> i64 {
    let per = dukcut_core::time::FLICKS_PER_SECOND as i128;
    ((time.0 as i128 * ANALYSIS_RATE as i128 * 2 + per).div_euclid(2 * per)) as i64
}

/// The first grid point at or after `time`.
fn point_from(time: Time) -> i64 {
    let per = dukcut_core::time::FLICKS_PER_SECOND as i128;
    let scaled = time.0 as i128 * ANALYSIS_RATE as i128;
    (scaled.div_euclid(per) + i128::from(scaled.rem_euclid(per) != 0)) as i64
}

/// The FFT size for bands at `rate`: about 43 ms.
fn fft_size(rate: u32) -> usize {
    (rate as usize / 24).next_power_of_two()
}

/// Measures `points` of the sound of `hearing`, `measure.width()` values
/// for each, each from the samples of its own window.
fn measure_points(hearing: &Hearing, measure: &Measure, points: &Range<i64>) -> Result<Vec<f32>> {
    let rate = hearing.timeline.sample_rate;
    let window = match measure {
        Measure::Level => rate as usize / 20,
        Measure::Peak => 0,
        Measure::Bands { .. } => fft_size(rate),
    };
    let half = window as i64 / 2;
    // The samples each point needs: its window around it, or up to the
    // next point.
    let span = |point: i64| match measure {
        Measure::Peak => point_sample(point, rate)..point_sample(point + 1, rate),
        _ => {
            let at = point_sample(point, rate);
            at - half..at - half + window as i64
        }
    };
    let mut master = Master::solo(&hearing.timeline, hearing.solo);
    let fft = matches!(measure, Measure::Bands { .. }).then(|| Fft::new(window));
    let hann: Vec<f64> = (0..window)
        .map(|n| 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / window as f64).cos())
        .collect();
    let power: f64 = hann.iter().map(|w| w * w).sum();
    let bands: Vec<(usize, usize)> = match measure {
        Measure::Bands { count, low, high } => {
            let bin = rate as f64 / window as f64;
            (0..*count)
                .map(|band| {
                    let edge = |b: usize| low * (high / low).powf(b as f64 / *count as f64);
                    let (from, to) = (edge(band), edge(band + 1));
                    let (first, end) = ((from / bin).ceil() as usize, (to / bin).ceil() as usize);
                    match first < end {
                        true => (first, end.min(window / 2)),
                        false => {
                            let middle = ((from * to).sqrt() / bin).round() as usize;
                            (middle, middle + 1)
                        }
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let (mut re, mut im) = (vec![0f64; window], vec![0f64; window]);
    // Mono samples from `base` on.
    let mut base = span(points.start).start;
    let mut mono: Vec<f32> = Vec::new();
    // The next sample of the timeline to mix.
    let mut next = base;
    let mut values =
        Vec::with_capacity((points.end - points.start).max(0) as usize * measure.width());
    for point in points.clone() {
        let need = span(point);
        // Drop what no later point needs.
        if need.start > base {
            let drop = ((need.start - base) as usize).min(mono.len());
            mono.drain(..drop);
            base += drop as i64;
        }
        while next < need.end {
            // About a tenth of a second at a time.
            let end = (next + rate as i64 / 10).max(need.end);
            if end <= 0 {
                mono.extend(std::iter::repeat_n(0.0, (end - next) as usize));
            } else {
                if next < 0 {
                    mono.extend(std::iter::repeat_n(0.0, (-next) as usize));
                    next = 0;
                }
                let stereo = master.samples(next..end)?;
                mono.extend(stereo.as_chunks::<2>().0.iter().map(|[l, r]| (l + r) / 2.0));
            }
            next = end;
        }
        let samples = &mono[(need.start - base) as usize..(need.end - base) as usize];
        match measure {
            Measure::Peak => {
                values.push(samples.iter().fold(0f32, |peak, s| peak.max(s.abs())));
            }
            Measure::Level => {
                let mean = samples.iter().map(|&s| (s as f64).powi(2)).sum::<f64>()
                    / samples.len().max(1) as f64;
                // A full-scale sine has a mean square of a half.
                values.push((10.0 * (2.0 * mean + 1e-12).log10()) as f32);
            }
            Measure::Bands { .. } => {
                for (n, &sample) in samples.iter().enumerate() {
                    re[n] = sample as f64 * hann[n];
                    im[n] = 0.0;
                }
                fft.as_ref().expect("made for bands").run(&mut re, &mut im);
                // A sine of amplitude A sums to A² N Σw² / 4 over the
                // positive frequencies.
                let scale = 4.0 / (window as f64 * power);
                for &(first, end) in &bands {
                    let energy: f64 = (first..end).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
                    values.push((10.0 * (energy * scale + 1e-12).log10()) as f32);
                }
            }
        }
    }
    Ok(values)
}

/// What the visualizer clip `clip` of `timeline` draws at `frame`: the
/// grid points it needs, and how to make its bars from them.
struct Needs {
    points: Range<i64>,
    shape: Shape,
}

enum Shape {
    /// Values at `point`, smoothed over the `look_back` points before.
    Now { point: i64, look_back: i64 },
    /// One bar for each stretch of points, the bars before `played`
    /// already played.
    Stretches {
        stretches: Vec<Range<i64>>,
        played: Option<usize>,
    },
}

fn needs(
    look: &dukcut_core::project::Visualizer,
    clip: &Clip,
    frame: i64,
    fps: FrameRate,
) -> Needs {
    // Mid-frame, like fades.
    let middle = Time((fps.frame_time(frame).0 + fps.frame_time(frame + 1).0) / 2);
    let count = look.count() as i64;
    let stretch = |from: Time, to: Time| {
        let first = point_from(from);
        first..point_from(to).max(first + 1)
    };
    match (look.kind, look.seconds) {
        (VisualizerKind::Waveform, None) => {
            let (start, end) = (
                fps.frame_time(clip.start_frame),
                fps.frame_time(clip.end_frame),
            );
            let length = end.0 - start.0;
            let at =
                |bar: i64| Time(start.0 + (length as i128 * bar as i128 / count as i128) as i64);
            let stretches: Vec<Range<i64>> = (0..count)
                .map(|bar| stretch(at(bar), at(bar + 1)))
                .collect();
            let played = (0..count).filter(|&bar| at(bar) <= middle).count();
            Needs {
                points: stretches[0].start..stretches[stretches.len() - 1].end,
                shape: Shape::Stretches {
                    stretches,
                    played: Some(played),
                },
            }
        }
        (VisualizerKind::Waveform, Some(seconds)) => {
            // Bars on a grid of their own from the start of the timeline,
            // so the waveform moves a whole bar at a time.
            let width = Time::from_secs_f64(seconds / count as f64).0.max(1);
            let now = middle.0.div_euclid(width);
            let stretches: Vec<Range<i64>> = (now - count + 1..=now)
                .map(|bar| stretch(Time(bar * width), Time((bar + 1) * width)))
                .collect();
            Needs {
                points: stretches[0].start..stretches[stretches.len() - 1].end,
                shape: Shape::Stretches {
                    stretches,
                    played: None,
                },
            }
        }
        _ => {
            let point = point_at(middle);
            let look_back = look.look_back();
            Needs {
                points: point - look_back..point + 1,
                shape: Shape::Now { point, look_back },
            }
        }
    }
}

/// The lengths of the bars `look` draws, from 0 to 1, from what was
/// measured, and how many of them are played.
fn bars(
    look: &dukcut_core::project::Visualizer,
    needs: &Needs,
    measured: &Measured,
) -> (Vec<f32>, Option<usize>) {
    match &needs.shape {
        Shape::Stretches { stretches, played } => {
            let gain = 10f32.powf(look.gain_db as f32 / 20.0);
            let values = stretches
                .iter()
                .map(|stretch| {
                    let peak = stretch
                        .clone()
                        .map(|point| measured.at(point)[0])
                        .fold(0f32, f32::max);
                    (peak * gain).clamp(0.0, 1.0)
                })
                .collect();
            (values, *played)
        }
        Shape::Now { point, look_back } => {
            let floor = look.floor_db as f32;
            let scaled = |db: f32| ((db + look.gain_db as f32 - floor) / -floor).clamp(0.0, 1.0);
            let rise = smoothing(look.attack);
            let fall = smoothing(look.release);
            let width = measured.width;
            let mut held = vec![0f32; width];
            for at in point - look_back..=*point {
                for (held, &db) in held.iter_mut().zip(measured.at(at)) {
                    let value = scaled(db);
                    let by = if value > *held { rise } else { fall };
                    *held += (value - *held) * by;
                }
            }
            (held, None)
        }
    }
}

/// How far a value moves towards a new one at each grid point, for a time
/// constant of `seconds`.
fn smoothing(seconds: f64) -> f32 {
    match seconds > 0.0 {
        true => (1.0 - (-1.0 / (seconds * ANALYSIS_RATE as f64)).exp()) as f32,
        false => 1.0,
    }
}

/// The lengths of the bars the visualizer clip `clip` (whose sound is
/// `hearing`) draws at `frame` of a timeline at `fps`, from 0 to 1, and
/// how many of them it has played.
pub(crate) fn values(
    hearing: &Hearing,
    visualizer: &Visualizer,
    clip: &Clip,
    frame: i64,
    fps: FrameRate,
) -> Result<(Vec<f32>, Option<usize>)> {
    let look = &visualizer.look;
    let needs = needs(look, clip, frame, fps);
    let measure = Measure::of(look);
    let measured = measured(hearing, &measure, needs.points.clone())?;
    Ok(bars(look, &needs, &measured))
}

/// Measures, once, all the sound the visualizers of `timeline` (those of
/// the compositions it plays included) need to draw `frames`, so that
/// workers drawing them side by side find it measured.
pub(crate) fn prepare(timeline: &Timeline, frames: &Range<i64>) -> Result<()> {
    for track in &timeline.tracks {
        for clip in &track.clips {
            let shown = clip.shown();
            let (from, to) = (shown.start.max(frames.start), shown.end.min(frames.end));
            if from >= to {
                continue;
            }
            match &clip.source {
                Source::Visualizer(visualizer) => {
                    let (first, last) = (
                        needs(&visualizer.look, clip, from, timeline.fps),
                        needs(&visualizer.look, clip, to - 1, timeline.fps),
                    );
                    let hearing = Hearing::of(timeline, visualizer.hears)?;
                    measured(
                        &hearing,
                        &Measure::of(&visualizer.look),
                        first.points.start..last.points.end,
                    )?;
                }
                Source::Composition(nested) => {
                    let offset = nested.first - clip.start_frame;
                    prepare(&nested.timeline, &(from + offset..to + offset))?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The sprite of a visualizer for a canvas of `canvas`, its bars `values`
/// long, `played` of them played, in `color` or `fill`.
pub(crate) fn sprite(
    look: &dukcut_core::project::Visualizer,
    values: &[f32],
    played: Option<usize>,
    color: [u8; 3],
    fill: Option<&dukcut_render::gradient::Gradient>,
    canvas: (u32, u32),
) -> dukcut_render::text::Sprite {
    draw::draw(&draw::Bars {
        width: (look.size[0] * canvas.0 as f64) as f32,
        height: (look.size[1] * canvas.1 as f64) as f32,
        values,
        layout: match look.layout() {
            Layout::Bottom => draw::Layout::Bottom,
            Layout::Center => draw::Layout::Center,
            Layout::Radial => draw::Layout::Radial,
        },
        gap: look.gap() as f32,
        round: look.round,
        inner: look.inner() as f32,
        color,
        fill,
        played: played.map(|bars| Played {
            bars,
            color: look.played_color.map(|color| color.0),
            opacity: look.unplayed_opacity as f32,
        }),
    })
}
