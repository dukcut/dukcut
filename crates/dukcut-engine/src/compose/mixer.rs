//! Mixes one frame's worth of a timeline's audio, each track on its own.

use anyhow::{Context, Result};
use dukcut_core::project::{Animated, Transition};
use dukcut_core::timeline::AudioCut;
use dukcut_core::{Clip, FrameRate, Playing, Source, Time, Timeline, Track};
use dukcut_media::{AudioReader, ReverseAudioReader};

use super::crossing;
use crate::denoise::{self, Cleaned, Denoiser};
use crate::sound::{self, Processor, tap};
use crate::speed::{Pace, Sped};

/// How the two sounds of a transition trade places.
#[derive(Clone, Copy)]
enum Crossfade {
    /// Gains add up to 1: for two parts of the same recording, whose sound
    /// adds up in phase, so the level neither dips nor bumps.
    Linear,
    /// Powers add up to 1: for unrelated sounds, which add up in power.
    EqualPower,
    /// Out over the first half, in over the second, through silence.
    Dip,
}

impl Crossfade {
    fn of(style: &Transition, outgoing: &Clip, incoming: &Clip) -> Self {
        let path = |clip: &Clip| clip.media().map(|media| media.path.clone());
        match style {
            Transition::Dip { .. } => Crossfade::Dip,
            _ if path(outgoing).is_some() && path(outgoing) == path(incoming) => Crossfade::Linear,
            _ => Crossfade::EqualPower,
        }
    }

    /// Gain of the incoming sound when the transition is `at` of the way through.
    fn incoming(self, at: f64) -> f32 {
        let at = at.clamp(0.0, 1.0);
        (match self {
            Crossfade::Linear => at,
            Crossfade::EqualPower => (at * std::f64::consts::FRAC_PI_2).sin(),
            Crossfade::Dip => (2.0 * at - 1.0).max(0.0),
        }) as f32
    }

    fn outgoing(self, at: f64) -> f32 {
        let at = at.clamp(0.0, 1.0);
        (match self {
            Crossfade::Linear => 1.0 - at,
            Crossfade::EqualPower => (at * std::f64::consts::FRAC_PI_2).cos(),
            Crossfade::Dip => (1.0 - 2.0 * at).max(0.0),
        }) as f32
    }
}

/// Where a clip's sound comes from.
enum Sound<'a> {
    /// The source as it is, read from wherever the clip was joined.
    Plain(AudioReader),
    /// The source backwards at normal speed.
    Reverse(ReverseAudioReader),
    /// The source at another speed, or backwards at another speed.
    Sped(Box<Sped>),
    /// The mix of the composition the clip plays.
    Nested(Box<Mixer<'a>>),
}

impl<'a> Sound<'a> {
    /// Opens the sound of `clip` from the start of `frame`, where it is
    /// first heard.
    fn open(clip: &'a Clip, frame: i64, fps: FrameRate, rate: u32) -> Result<Self> {
        Ok(Sound::open_early(clip, frame, fps, rate, 0)?.0)
    }

    /// [`Sound::open`], and when it plays the source as it is, reading
    /// from up to `early` samples before, which it hands back: fewer when
    /// the source starts sooner.
    fn open_early(
        clip: &'a Clip,
        frame: i64,
        fps: FrameRate,
        rate: u32,
        early: usize,
    ) -> Result<(Self, Vec<f32>)> {
        let time = fps.frame_time(frame);
        if let (Source::Media(media), false) = (&clip.source, clip.is_sped()) {
            let start = clip.source_time(frame, fps);
            let early = early.min(start.sample_index(rate).max(0) as usize);
            let flicks = early as i64 * dukcut_core::time::FLICKS_PER_SECOND / rate as i64;
            let mut reader =
                AudioReader::tapped(&media.path, tap(media), rate, Time(start.0 - flicks))?;
            let mut before = vec![0.0; early * 2];
            let read = reader.read(&mut before)?;
            before.truncate(read * 2);
            return Ok((Sound::Plain(reader), before));
        }
        Ok((Sound::open_late(clip, frame, fps, rate, time)?, Vec::new()))
    }

    fn open_late(
        clip: &'a Clip,
        frame: i64,
        fps: FrameRate,
        rate: u32,
        time: Time,
    ) -> Result<Self> {
        Ok(match (&clip.source, clip.is_sped()) {
            (Source::Composition(nested), _) => {
                Sound::Nested(Box::new(Mixer::new(&nested.timeline)))
            }
            (
                Source::Text { .. }
                | Source::Scene(_)
                | Source::Shape(_)
                | Source::Visualizer(_)
                | Source::Adjustment,
                _,
            ) => {
                unreachable!("text, shapes and adjustments play no audio")
            }
            (Source::Media(media), false) => Sound::Plain(AudioReader::tapped(
                &media.path,
                tap(media),
                rate,
                clip.source_time(frame, fps),
            )?),
            // Backwards at normal speed: sample n after the clip's start is
            // the one n + 1 below the top of its stretch of source, as at
            // speed 1 it is n above `in`.
            (Source::Media(media), true) if clip.speed.fixed() == Some(-1.0) => {
                let length = fps.frame_time(clip.end_frame) - fps.frame_time(clip.start_frame);
                let top = (media.source_in + length).sample_index(rate);
                let into =
                    time.sample_index(rate) - fps.frame_time(clip.start_frame).sample_index(rate);
                Sound::Reverse(ReverseAudioReader::open(
                    &media.path,
                    tap(media),
                    rate,
                    top - into,
                )?)
            }
            // Always from the clip's first sample, so that it sounds the
            // same wherever the mix starts.
            (Source::Media(media), true) => {
                let first = clip.shown().start;
                let elapsed = fps.frame_time(first) - fps.frame_time(clip.start_frame);
                let mut sped = Sped::open(
                    &media.path,
                    tap(media),
                    rate,
                    clip.source_position(elapsed, fps),
                    Pace::new(
                        &clip.speed.magnitude(),
                        clip.local_seconds(first, fps),
                        rate,
                    ),
                    clip.pitch,
                    clip.reversed(),
                )?;
                let into = time.sample_index(rate) - fps.frame_time(first).sample_index(rate);
                sped.skip(into as usize)?;
                Sound::Sped(Box::new(sped))
            }
        })
    }

    /// Reads the `samples` stereo samples `clip` plays during `frame` into
    /// `out`, which is silent and holds that many, and gives how many were
    /// read: fewer when the source ends.
    fn read(&mut self, clip: &Clip, frame: i64, samples: usize, out: &mut [f32]) -> Result<usize> {
        match self {
            Sound::Plain(reader) => reader.read(out),
            Sound::Reverse(reader) => reader.read(out).map(|()| samples),
            Sound::Sped(sped) => sped.read(out).map(|()| samples),
            Sound::Nested(mixer) => {
                let inside = clip.nested(frame).map_or(frame, |(_, inside)| inside);
                mixer.fill(inside, samples).map(|()| {
                    for bus in &mixer.buses {
                        for (out, heard) in out.iter_mut().zip(bus) {
                            *out += heard;
                        }
                    }
                    samples
                })
            }
        }
    }
}

/// Produces the timeline's audio one video frame at a time, in order, each
/// track on its own. [`crate::mix::Master`] combines them into the mix.
pub struct Mixer<'a> {
    timeline: &'a Timeline,
    /// The clips being read on each track, by index: two during a
    /// transition. Each with its own denoiser, filters, gate and compressor.
    sounds: Vec<Vec<Voice<'a>>>,
    /// Each track's own filters, gate, compressor, delay and reverb, on its
    /// summed sound.
    processors: Vec<Option<Processor>>,
    /// Each track's sound during the last frame mixed.
    buses: Vec<Vec<f32>>,
    scratch: Vec<f32>,
    /// For each track whose gains are worked out sample by sample (see
    /// [`exact`]), how the sound crosses into each of its clips.
    cuts: Vec<Option<Vec<Option<AudioCut>>>>,
}

impl<'a> Mixer<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Mixer {
            timeline,
            sounds: timeline.tracks.iter().map(|_| Vec::new()).collect(),
            processors: timeline
                .tracks
                .iter()
                .map(|track| Processor::new(track.audio.chain(), timeline.sample_rate))
                .collect(),
            buses: timeline.tracks.iter().map(|_| Vec::new()).collect(),
            scratch: Vec::new(),
            cuts: timeline
                .tracks
                .iter()
                .map(|track| exact(track, timeline.fps))
                .collect(),
        }
    }

    /// Whether the timeline's sound has denoisers, filters, gates,
    /// compressors, delays or reverbs, whose state carries from one frame
    /// to the next: then what a stretch sounds like depends on what came
    /// before it, as with ducking.
    pub fn remembers(timeline: &Timeline) -> bool {
        timeline.tracks.iter().any(|track| {
            !track.audio.chain().is_empty()
                || track.clips.iter().filter(|clip| clip.plays_audio()).any(|clip| {
                    !clip.audio.chain().is_empty()
                        || matches!(&clip.source, Source::Composition(nested) if Mixer::remembers(&nested.timeline))
                })
        })
    }

    /// Whether any clip of the timeline contributes sound.
    pub fn has_audio(timeline: &Timeline) -> bool {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(Clip::plays_audio)
    }

    /// The interleaved stereo samples each track plays during `frame`, in
    /// track order and all of the same length. Past the end of the timeline
    /// they are silent.
    pub fn tracks(&mut self, frame: i64) -> Result<&[Vec<f32>]> {
        let (fps, rate) = (self.timeline.fps, self.timeline.sample_rate);
        let time = fps.frame_time(frame);
        // Clip edges sit on frame boundaries, so a clip active at this frame
        // covers all of the frame's samples.
        let samples =
            (fps.frame_time(frame + 1).sample_index(rate) - time.sample_index(rate)) as usize;
        self.fill(frame, samples)?;
        Ok(&self.buses)
    }

    /// Fills each track's bus with the `samples` stereo samples it plays
    /// from the start of `frame`. Whoever plays this timeline as a
    /// composition decides how many samples its own frame holds.
    fn fill(&mut self, frame: i64, samples: usize) -> Result<()> {
        let (fps, rate) = (self.timeline.fps, self.timeline.sample_rate);
        self.scratch.clear();
        self.scratch.resize(samples * 2, 0.0);
        let first = fps.frame_time(frame).sample_index(rate);
        for ((((track, voices), bus), processor), cuts) in self
            .timeline
            .tracks
            .iter()
            .zip(&mut self.sounds)
            .zip(&mut self.buses)
            .zip(&mut self.processors)
            .zip(&self.cuts)
        {
            bus.clear();
            bus.resize(samples * 2, 0.0);
            let heard = match cuts {
                None => heard(track, frame),
                Some(cuts) => crossing::heard(track, cuts, frame, samples, fps, rate),
            };
            voices.retain(|(open, ..)| heard.iter().any(|((index, _), ..)| index == open));
            for ((index, clip), weight, ramps) in heard {
                let voice = match voices.iter().position(|(open, ..)| *open == index) {
                    Some(at) => at,
                    None => {
                        let (sound, cleaned) = open_voice(clip, frame, fps, rate)
                            .with_context(|| format!("clip {}", clip.id))?;
                        // Each clip's chain starts from silence where it is first heard.
                        let processor = Processor::new(clip.audio.chain(), rate);
                        voices.push((index, sound, processor, cleaned));
                        voices.len() - 1
                    }
                };
                self.scratch.fill(0.0);
                let (_, sound, own, cleaned) = &mut voices[voice];
                let read = match cleaned {
                    None => sound.read(clip, frame, samples, &mut self.scratch),
                    Some(cleaned) => cleaned.read(&mut self.scratch, |buffer| {
                        sound.read(clip, frame, buffer.len() / 2, buffer)
                    }),
                }
                .with_context(|| format!("clip {}", clip.id))?;
                let heard = &mut self.scratch[..read * 2];
                sound::select(clip.audio.channels, heard);
                if let Some(own) = own {
                    own.process(heard);
                }
                // Fades, crossfades and split edits worked out sample by
                // sample, after the clip's own chain like its gain.
                let faded = match &ramps {
                    Some(ramps) => {
                        ramps.apply(heard, first);
                        clip.audio.curve.is_none()
                    }
                    None => true,
                };
                add(bus, heard, clip, frame, fps, weight, samples, faded);
            }
            if let Some(processor) = processor {
                processor.process(bus);
            }
        }
        Ok(())
    }
}

/// A clip being read: its index on its track, its sound, its own
/// processing, and its sound through its denoiser when it has one.
type Voice<'a> = (usize, Sound<'a>, Option<Processor>, Option<Cleaned>);

/// Opens the sound of `clip` from the start of `frame`, and its denoiser,
/// which starts on the source just before (on silence when the clip plays
/// it at another speed or backwards).
fn open_voice<'a>(
    clip: &'a Clip,
    frame: i64,
    fps: FrameRate,
    rate: u32,
) -> Result<(Sound<'a>, Option<Cleaned>)> {
    let denoise = clip.audio.denoise.as_ref().filter(|d| d.amount > 0.0);
    let (Some(denoise), Source::Media(media)) = (denoise, &clip.source) else {
        return Ok((Sound::open(clip, frame, fps, rate)?, None));
    };
    let noise = denoise::profile(&media.path, tap(media), rate, denoise.profile)?;
    let denoiser = Denoiser::new(rate, denoise.amount, &noise);
    let early = Cleaned::preroll(rate);
    let (sound, before) = Sound::open_early(clip, frame, fps, rate, early)?;
    let mut preroll = vec![0.0; early * 2 - before.len()];
    preroll.extend(before);
    Ok((sound, Some(Cleaned::new(denoiser, &preroll))))
}

/// The audio cuts of `track` when its gains are worked out sample by
/// sample: some sound of it crosses over or splits apart from the
/// picture, or a clip of it gives its fades a `curve`. `None` for every
/// other track, mixed frame by frame as it always was.
fn exact(track: &Track, fps: FrameRate) -> Option<Vec<Option<AudioCut>>> {
    let cuts = track.audio_cuts(fps);
    let curved = track.clips.iter().any(|clip| clip.audio.curve.is_some());
    (curved || cuts.iter().any(Option::is_some)).then_some(cuts)
}

/// A clip heard during a frame, by index, with its weight at the start of
/// the frame and at the start of the next, and the gains worked out
/// sample by sample on a track that has them.
pub(super) type Heard<'a> = ((usize, &'a Clip), [f32; 2], Option<crossing::Ramps>);

/// The clips of `track` heard during `frame`, by index, each with its
/// weight at the start of the frame and at the start of the next: two of
/// them crossfading during a transition.
fn heard(track: &Track, frame: i64) -> Vec<Heard<'_>> {
    let heard = match track.playing(frame) {
        None => Vec::new(),
        Some(Playing::Clip(index, clip)) => vec![((index, clip), [1.0, 1.0])],
        Some(Playing::Transition {
            from,
            to,
            entering,
            step,
        }) => {
            let curve = Crossfade::of(&entering.style, from.1, to.1);
            // From the start of this frame to the start of the next.
            let at = |step: i64| step as f64 / entering.frames() as f64;
            let (start, end) = (at(step), at(step + 1));
            vec![
                (from, [curve.outgoing(start), curve.outgoing(end)]),
                (to, [curve.incoming(start), curve.incoming(end)]),
            ]
        }
    };
    heard
        .into_iter()
        .filter(|((_, clip), _)| clip.plays_audio())
        .map(|(clip, weight)| (clip, weight, None))
        .collect()
}

/// Adds `heard`, what `clip` plays during `frame`, to `bus`, at its gain
/// times `weight` and at its pan, both ramped across the frame's `samples`
/// so fades and animated volume change smoothly rather than in steps. The
/// gain has the clip's fades in it when `faded`.
#[allow(clippy::too_many_arguments)]
fn add(
    bus: &mut [f32],
    heard: &[f32],
    clip: &Clip,
    frame: i64,
    fps: FrameRate,
    weight: [f32; 2],
    samples: usize,
    faded: bool,
) {
    let position = (frame - clip.start_frame) as f64;
    let gain = |position: f64| match faded {
        true => clip.gain_at(position, fps),
        false => clip.level_at(position, fps),
    };
    let (from, to) = (
        gain(position) as f32 * weight[0],
        gain(position + 1.0) as f32 * weight[1],
    );
    let step = (to - from) / samples.max(1) as f32;
    let pairs = bus
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(heard.as_chunks::<2>().0)
        .enumerate();
    if clip.audio.pan == Animated::Fixed(0.0) {
        for (n, (out, heard)) in pairs {
            let gain = from + step * n as f32;
            out[0] += heard[0] * gain;
            out[1] += heard[1] * gain;
        }
        return;
    }
    // Pan last, ramped across the frame like the gain.
    let (start, end) = (
        sound::pan_gains(clip.pan_at(position, fps)),
        sound::pan_gains(clip.pan_at(position + 1.0, fps)),
    );
    let steps = [0, 1].map(|c| (end[c] - start[c]) / samples.max(1) as f32);
    for (n, (out, heard)) in pairs {
        let gain = from + step * n as f32;
        out[0] += heard[0] * gain * (start[0] + steps[0] * n as f32);
        out[1] += heard[1] * gain * (start[1] + steps[1] * n as f32);
    }
}
