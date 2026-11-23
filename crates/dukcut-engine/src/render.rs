use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::{Clip, Fit, Timeline};
use dukcut_media::{AudioReader, CopySource, EncodeOptions, VideoReader, Writer};
use dukcut_render::Yuv420;
use dukcut_render::cpu::{self, Rect, Yuv420Mut};

use crate::plan::{self, CopyPlan};

#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    pub encode: EncodeOptions,
    /// Output frames to render; the whole timeline when `None`.
    pub frames: Option<Range<i64>>,
    /// Encode every frame, even those that could be copied from their source.
    pub reencode_all: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderStats {
    pub frames: i64,
    /// How many of `frames` were copied from a source without re-encoding.
    pub copied: i64,
    pub elapsed: Duration,
}

/// Renders `timeline` to the media file at `output`.
pub fn render(timeline: &Timeline, output: &Path, options: &RenderOptions) -> Result<RenderStats> {
    let started = Instant::now();
    let frames = options.frames.clone().unwrap_or(0..timeline.frames);
    anyhow::ensure!(
        0 <= frames.start && frames.start < frames.end && frames.end <= timeline.frames,
        "range must lie within the timeline's {} frames",
        timeline.frames
    );
    let (width, height, fps, rate) = (
        timeline.width,
        timeline.height,
        timeline.fps,
        timeline.sample_rate,
    );

    // Mixing copied and encoded video relies on how MP4 stores H.264.
    let mp4 = output
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["mp4", "mov", "m4v"].contains(&e.to_lowercase().as_str()));
    let plan = if mp4 && !options.reencode_all {
        plan::plan(timeline, &frames)
    } else {
        CopyPlan::default()
    };

    let has_audio = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .any(|clip| clip.audio);
    let audio_rate = has_audio.then_some(rate);
    let mut writer = Writer::create_for_copy(
        output,
        width,
        height,
        fps,
        audio_rate,
        &options.encode,
        &plan.sets,
        plan.reorder_delay,
    )?;
    let background = cpu::rgb_to_yuv709(timeline.background);
    let mut mixer = Mixer::new(timeline);

    // One decoder per track at a time: clips on a track never overlap.
    let mut pictures: Vec<Option<(PathBuf, VideoReader)>> =
        timeline.tracks.iter().map(|_| None).collect();
    let mut segments = plan.segments.iter().peekable();
    let mut copied = 0;
    let mut frame = frames.start;
    while frame < frames.end {
        if let Some(segment) = segments.next_if(|segment| segment.frames.start == frame) {
            let mut source =
                CopySource::open(&segment.path)?.context("copy source is no longer readable")?;
            let mut packet = Some(source.seek_to_key(segment.key.pts, segment.key.time)?);
            for _ in segment.frames.clone() {
                let packet = packet
                    .take()
                    .map_or_else(|| source.next_packet(), |first| Ok(Some(first)))?;
                let packet =
                    packet.with_context(|| format!("{} ended early", segment.path.display()))?;
                let shown = segment.frames.start
                    + (source.info(&packet)?.time - segment.key.time).round_to_frame(fps);
                anyhow::ensure!(
                    segment.frames.contains(&shown),
                    "{} changed during the render",
                    segment.path.display()
                );
                writer.copy_video(packet, shown - frames.start)?;
                // Keep audio flowing so the two streams stay interleaved.
                if has_audio {
                    writer.write_audio(mixer.mix(frame)?)?;
                }
                frame += 1;
            }
            copied += segment.frames.end - segment.frames.start;
            continue;
        }

        let time = fps.frame_time(frame);
        writer.write_video(|planes, strides| {
            let mut canvas = Yuv420Mut {
                width,
                height,
                planes,
                strides: strides.map(|s| s as u32),
            };
            cpu::clear(&mut canvas, background);
            for (track, slot) in timeline.tracks.iter().zip(&mut pictures) {
                let Some((_, clip)) = track.clip_at(frame) else {
                    continue;
                };
                let Some(size) = clip.picture else { continue };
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
                cpu::draw(
                    &mut canvas,
                    &layer,
                    placement(clip, size, (width, height)),
                    clip.opacity,
                );
            }
            Ok(())
        })?;
        if has_audio {
            writer.write_audio(mixer.mix(frame)?)?;
        }
        frame += 1;
    }
    writer.finish()?;
    Ok(RenderStats {
        frames: frames.end - frames.start,
        copied,
        elapsed: started.elapsed(),
    })
}

/// Produces the timeline's audio one video frame at a time, in order.
struct Mixer<'a> {
    timeline: &'a Timeline,
    /// The clip being read on each track.
    sounds: Vec<Option<(usize, AudioReader)>>,
    mix: Vec<f32>,
    scratch: Vec<f32>,
}

impl<'a> Mixer<'a> {
    fn new(timeline: &'a Timeline) -> Self {
        Mixer {
            timeline,
            sounds: timeline.tracks.iter().map(|_| None).collect(),
            mix: Vec::new(),
            scratch: Vec::new(),
        }
    }

    /// The interleaved stereo samples that play during `frame`.
    fn mix(&mut self, frame: i64) -> Result<&[f32]> {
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
        for sample in &mut self.mix {
            *sample = sample.clamp(-1.0, 1.0);
        }
        Ok(&self.mix)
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
