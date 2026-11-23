use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::Timeline;
use dukcut_media::{CopySource, EncodeOptions, Writer};
use dukcut_render::cpu::Yuv420Mut;

use crate::compose::{Compositor, Mixer};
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

    let has_audio = Mixer::has_audio(timeline);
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
    let mut compositor = Compositor::new(timeline);
    let mut mixer = Mixer::new(timeline);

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

        writer.write_video(|planes, strides| {
            let mut canvas = Yuv420Mut {
                width,
                height,
                planes,
                strides: strides.map(|s| s as u32),
            };
            compositor.draw(frame, &mut canvas)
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
