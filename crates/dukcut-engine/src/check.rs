//! A linter for timelines: problems an agent would otherwise have to watch
//! the video to notice.

use std::ops::Range;

use anyhow::Result;
use dukcut_core::describe::gaps;
use dukcut_core::{Timeline, TrackKind};
use serde::Serialize;

use crate::compose::{Compositor, Mixer};
use crate::stills::Canvas;

/// Something in the rendered result that is probably not intended.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    /// Stable machine-readable identifier.
    pub code: &'static str,
    /// Timeline seconds.
    pub start: f64,
    pub end: f64,
    pub message: String,
    pub hint: String,
}

#[derive(Clone, Debug)]
pub struct CheckOptions {
    /// Output frames to inspect; the whole timeline when `None`.
    pub frames: Option<Range<i64>>,
    /// Decode pictures to look for black stretches. The slowest check.
    pub pictures: bool,
    /// Decode and mix audio to look for clipping and silence.
    pub audio: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions {
            frames: None,
            pictures: true,
            audio: true,
        }
    }
}

/// Luma at or below this average counts as a black picture (16 is video black).
const BLACK_LUMA: u64 = 22;
/// Mixed audio quieter than this RMS (−60 dB) counts as silence.
const SILENCE_RMS: f32 = 0.001;
/// Silences shorter than this are normal pauses.
const MIN_SILENCE_SECONDS: f64 = 1.0;

/// Inspects `timeline` and returns what it finds, earliest first.
pub fn check(timeline: &Timeline, options: &CheckOptions) -> Result<Vec<Finding>> {
    let frames = options.frames.clone().unwrap_or(0..timeline.frames);
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let mut findings = Vec::new();

    let no_picture = match timeline
        .tracks
        .iter()
        .any(|track| track.kind == TrackKind::Video)
    {
        true => gaps(timeline, frames.clone()),
        false => Vec::new(),
    };
    for gap in &no_picture {
        findings.push(Finding {
            code: "gap",
            start: seconds(gap.start),
            end: seconds(gap.end),
            message: "no clip shows a picture; only the background is visible".into(),
            hint: format!(
                "extend a neighbouring clip, or close it with a cut op from {:.3} to {:.3}",
                seconds(gap.start),
                seconds(gap.end)
            ),
        });
    }

    if options.pictures {
        // One small picture per second is enough to notice a black stretch.
        let step = (fps.as_f64().round() as i64).max(1);
        let mut compositor = Compositor::new(timeline);
        let mut canvas = Canvas::for_timeline(timeline, Some(160));
        let mut black: Vec<Range<i64>> = Vec::new();
        for frame in frames.clone().step_by(step as usize) {
            if no_picture.iter().any(|gap| gap.contains(&frame)) {
                continue;
            }
            canvas.draw(&mut compositor, frame)?;
            let luma = &canvas.planes[0];
            if luma.iter().map(|&value| value as u64).sum::<u64>() / luma.len() as u64 <= BLACK_LUMA
            {
                let end = (frame + step).min(frames.end);
                match black.last_mut() {
                    Some(last) if last.end == frame => last.end = end,
                    _ => black.push(frame..end),
                }
            }
        }
        for range in black {
            findings.push(Finding {
                code: "black",
                start: seconds(range.start),
                end: seconds(range.end),
                message: "the picture is black".into(),
                hint: "check the clip's in point, or trim this part away".into(),
            });
        }
    }

    if options.audio && Mixer::has_audio(timeline) {
        let mut mixer = Mixer::new(timeline);
        let mut clipped: Vec<(Range<i64>, f32)> = Vec::new();
        let mut silent: Vec<Range<i64>> = Vec::new();
        for frame in frames.clone() {
            let samples = mixer.mix(frame)?;
            let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>()
                / samples.len().max(1) as f32)
                .sqrt();
            let peak = mixer.peak;
            if peak > 1.0 {
                match clipped.last_mut() {
                    Some((range, loudest)) if range.end == frame => {
                        (range.end, *loudest) = (frame + 1, loudest.max(peak))
                    }
                    _ => clipped.push((frame..frame + 1, peak)),
                }
            }
            if rms < SILENCE_RMS {
                match silent.last_mut() {
                    Some(range) if range.end == frame => range.end = frame + 1,
                    _ => silent.push(frame..frame + 1),
                }
            }
        }
        for (range, peak) in clipped {
            let over = 20.0 * peak.log10();
            findings.push(Finding {
                code: "clipping",
                start: seconds(range.start),
                end: seconds(range.end),
                message: format!(
                    "the mixed audio exceeds full scale by {over:.1} dB and will distort"
                ),
                hint: format!(
                    "lower gain_db on the clips playing here by at least {:.1}",
                    (over * 10.0).ceil() / 10.0
                ),
            });
        }
        for range in silent
            .into_iter()
            .filter(|range| seconds(range.end) - seconds(range.start) >= MIN_SILENCE_SECONDS)
        {
            findings.push(Finding {
                code: "silence",
                start: seconds(range.start),
                end: seconds(range.end),
                message: format!(
                    "no sound for {:.1}s",
                    seconds(range.end) - seconds(range.start)
                ),
                hint: "intended? otherwise add audio here or cut the range".into(),
            });
        }
    }

    findings.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(findings)
}
