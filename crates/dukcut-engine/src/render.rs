use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::{Clip, Fit, Timeline};
use dukcut_media::{AudioReader, EncodeOptions, VideoReader, Writer};
use dukcut_render::Yuv420;
use dukcut_render::cpu::{self, Rect, Yuv420Mut};

#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    pub encode: EncodeOptions,
    /// Output frames to render; the whole timeline when `None`.
    pub frames: Option<Range<i64>>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderStats {
    pub frames: i64,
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
    let has_audio = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .any(|clip| clip.audio);
    let mut writer = Writer::create(
        output,
        width,
        height,
        fps,
        has_audio.then_some(rate),
        &options.encode,
    )?;
    let background = cpu::rgb_to_yuv709(timeline.background);

    // One decoder per track at a time: clips on a track never overlap.
    let mut pictures: Vec<Option<(PathBuf, VideoReader)>> =
        timeline.tracks.iter().map(|_| None).collect();
    let mut sounds: Vec<Option<(usize, AudioReader)>> =
        timeline.tracks.iter().map(|_| None).collect();
    let (mut mix, mut scratch) = (Vec::new(), Vec::new());

    for frame in frames.clone() {
        let time = fps.frame_time(frame);
        let source_time = |clip: &Clip| clip.source_in + (time - fps.frame_time(clip.start_frame));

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
                let picture = reader
                    .frame_at(source_time(clip))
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
            // Clip edges sit on frame boundaries, so a clip active at this
            // frame covers all of the frame's samples.
            let samples =
                (fps.frame_time(frame + 1).sample_index(rate) - time.sample_index(rate)) as usize;
            mix.clear();
            mix.resize(samples * 2, 0.0f32);
            scratch.resize(samples * 2, 0.0f32);
            for (track, slot) in timeline.tracks.iter().zip(&mut sounds) {
                let Some((index, clip)) = track.clip_at(frame).filter(|(_, clip)| clip.audio)
                else {
                    continue;
                };
                if slot.as_ref().is_none_or(|(open, _)| *open != index) {
                    *slot = Some((
                        index,
                        AudioReader::open(&clip.path, rate, source_time(clip))?,
                    ));
                }
                let reader = &mut slot.as_mut().unwrap().1;
                let read = reader
                    .read(&mut scratch)
                    .with_context(|| format!("clip {}", clip.id))?;
                for (out, sample) in mix.iter_mut().zip(&scratch[..read * 2]) {
                    *out += sample * clip.gain;
                }
            }
            for sample in &mut mix {
                *sample = sample.clamp(-1.0, 1.0);
            }
            writer.write_audio(&mix)?;
        }
    }
    writer.finish()?;
    Ok(RenderStats {
        frames: frames.end - frames.start,
        elapsed: started.elapsed(),
    })
}

/// Where a clip's picture lands on the canvas.
fn placement(clip: &Clip, source: (u32, u32), canvas: (u32, u32)) -> Rect {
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
