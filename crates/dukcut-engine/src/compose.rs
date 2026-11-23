//! Draws one frame of a timeline, and mixes one frame's worth of its audio.

use std::path::PathBuf;

use anyhow::{Context, Result};
use dukcut_core::{Clip, Fit, Timeline};
use dukcut_media::{AudioReader, VideoReader};
use dukcut_render::Yuv420;
use dukcut_render::cpu::{self, Rect, Yuv420Mut};

/// Draws frames of a timeline onto a canvas of any size.
///
/// Decoders stay open between calls, so drawing frames in increasing order
/// decodes each source sequentially.
pub struct Compositor<'a> {
    timeline: &'a Timeline,
    background: [u8; 3],
    /// One decoder per track at a time: clips on a track never overlap.
    pictures: Vec<Option<(PathBuf, VideoReader)>>,
}

impl<'a> Compositor<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Compositor {
            timeline,
            background: cpu::rgb_to_yuv709(timeline.background),
            pictures: timeline.tracks.iter().map(|_| None).collect(),
        }
    }

    /// Paints output frame `frame` over the whole of `canvas`.
    pub fn draw(&mut self, frame: i64, canvas: &mut Yuv420Mut<'_>) -> Result<()> {
        let fps = self.timeline.fps;
        let time = fps.frame_time(frame);
        let size = (canvas.width, canvas.height);
        cpu::clear(canvas, self.background);
        for (track, slot) in self.timeline.tracks.iter().zip(&mut self.pictures) {
            let Some((_, clip)) = track.clip_at(frame) else {
                continue;
            };
            let Some(source) = clip.picture else { continue };
            if slot.as_ref().is_none_or(|(path, _)| *path != clip.path) {
                *slot = Some((clip.path.clone(), VideoReader::open(&clip.path)?));
            }
            let reader = &mut slot.as_mut().unwrap().1;
            let source_time = clip.source_in + (time - fps.frame_time(clip.start_frame));
            let picture = reader
                .frame_at(source_time)
                .with_context(|| format!("clip {}", clip.id))?;
            let layer = Yuv420 {
                width: picture.width(),
                height: picture.height(),
                planes: [picture.data(0), picture.data(1), picture.data(2)],
                strides: [
                    picture.stride(0) as u32,
                    picture.stride(1) as u32,
                    picture.stride(2) as u32,
                ],
            };
            cpu::draw(canvas, &layer, placement(clip, source, size), clip.opacity);
        }
        Ok(())
    }
}

/// Where a clip's picture lands on the canvas.
pub(crate) fn placement(clip: &Clip, source: (u32, u32), canvas: (u32, u32)) -> Rect {
    let (sw, sh) = (source.0 as f32, source.1 as f32);
    let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
    let (width, height) = match clip.fit {
        Fit::Contain => {
            let k = (cw / sw).min(ch / sh);
            (sw * k, sh * k)
        }
        Fit::Cover => {
            let k = (cw / sw).max(ch / sh);
            (sw * k, sh * k)
        }
        Fit::Stretch => (cw, ch),
    };
    let (width, height) = (width * clip.scale, height * clip.scale);
    Rect {
        x: (1.0 + clip.position[0]) * cw / 2.0 - width / 2.0,
        y: (1.0 + clip.position[1]) * ch / 2.0 - height / 2.0,
        width,
        height,
    }
}

/// Produces the timeline's audio one video frame at a time, in order.
pub struct Mixer<'a> {
    timeline: &'a Timeline,
    /// The clip being read on each track.
    sounds: Vec<Option<(usize, AudioReader)>>,
    mix: Vec<f32>,
    scratch: Vec<f32>,
    /// Loudest sample of the last mix before it was limited to full scale.
    pub peak: f32,
}

impl<'a> Mixer<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Mixer {
            timeline,
            sounds: timeline.tracks.iter().map(|_| None).collect(),
            mix: Vec::new(),
            scratch: Vec::new(),
            peak: 0.0,
        }
    }

    /// Whether any clip of the timeline contributes sound.
    pub fn has_audio(timeline: &Timeline) -> bool {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(|clip| clip.audio)
    }

    /// The interleaved stereo samples that play during `frame`.
    pub fn mix(&mut self, frame: i64) -> Result<&[f32]> {
        let (fps, rate) = (self.timeline.fps, self.timeline.sample_rate);
        let time = fps.frame_time(frame);
        // Clip edges sit on frame boundaries, so a clip active at this frame
        // covers all of the frame's samples.
        let samples =
            (fps.frame_time(frame + 1).sample_index(rate) - time.sample_index(rate)) as usize;
        self.mix.clear();
        self.mix.resize(samples * 2, 0.0);
        self.scratch.resize(samples * 2, 0.0);
        for (track, slot) in self.timeline.tracks.iter().zip(&mut self.sounds) {
            let Some((index, clip)) = track.clip_at(frame).filter(|(_, clip)| clip.audio) else {
                continue;
            };
            if slot.as_ref().is_none_or(|(open, _)| *open != index) {
                let source_time = clip.source_in + (time - fps.frame_time(clip.start_frame));
                *slot = Some((index, AudioReader::open(&clip.path, rate, source_time)?));
            }
            let reader = &mut slot.as_mut().unwrap().1;
            let read = reader
                .read(&mut self.scratch)
                .with_context(|| format!("clip {}", clip.id))?;
            for (out, sample) in self.mix.iter_mut().zip(&self.scratch[..read * 2]) {
                *out += sample * clip.gain;
            }
        }
        self.peak = self
            .mix
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()));
        for sample in &mut self.mix {
            *sample = sample.clamp(-1.0, 1.0);
        }
        Ok(&self.mix)
    }
}
