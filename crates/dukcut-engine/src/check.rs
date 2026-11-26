//! A linter for timelines: problems an agent would otherwise have to watch
//! the video to notice.

use std::ops::Range;

use anyhow::Result;
use dukcut_core::describe::gaps;
use dukcut_core::project::{Animated, Pitch, Transition};
use dukcut_core::{Clip, Source, Timeline, TrackKind};
use serde::Serialize;

use crate::compose::{Compositor, Mixer, sprite_rect, text_picture};
use crate::dynamics::LoudnessMeter;
use crate::mix::Master;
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

/// Text closer to an edge than this fraction of the picture may be cut off by a screen.
const SAFE_MARGIN: f32 = 0.025;
/// Luma at or below this average counts as a black picture (16 is video black).
const BLACK_LUMA: u64 = 22;
/// Mixed audio quieter than this RMS (−60 dB) counts as silence.
const SILENCE_RMS: f32 = 0.001;
/// Silences shorter than this are normal pauses.
const MIN_SILENCE_SECONDS: f64 = 1.0;

/// What `check` finds, and how loud the result is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// The rendered sound, when the audio was checked and there is any.
    pub audio: Option<Loudness>,
}

/// Levels of the sound a render produces, ducking, normalization and
/// limiter included.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Loudness {
    /// Integrated loudness in LUFS (ITU-R BS.1770), or `None` when the
    /// sound is too short or too quiet to measure.
    pub integrated: Option<f64>,
    /// Loudest sample, in dB relative to full scale; at least -120.
    pub peak_db: f64,
    /// Integrated loudness before normalization, when there is a target.
    pub before_normalization: Option<f64>,
}

/// Inspects `timeline` and returns what it finds, earliest first.
pub fn check(timeline: &Timeline, options: &CheckOptions) -> Result<Vec<Finding>> {
    Ok(inspect(timeline, options)?.findings)
}

/// Like [`check`], and also measures the loudness of the sound.
pub fn inspect(timeline: &Timeline, options: &CheckOptions) -> Result<Report> {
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

    // A blend mode or an adjustment clip works on what is beneath it; over
    // nothing but the background it is probably on the wrong track.
    for (t, track) in timeline.tracks.iter().enumerate() {
        for clip in track.clips.iter().filter(|clip| clip.uses_backdrop()) {
            let mut bare = vec![clip.start_frame.max(frames.start)..clip.end_frame.min(frames.end)];
            for below in timeline.tracks[..t]
                .iter()
                .flat_map(|track| &track.clips)
                .filter(|below| below.shows_picture())
            {
                bare = bare
                    .into_iter()
                    .flat_map(|range| {
                        [
                            range.start..range.end.min(below.start_frame),
                            range.start.max(below.end_frame)..range.end,
                        ]
                    })
                    .filter(|range| range.start < range.end)
                    .collect();
            }
            bare.retain(|range| range.start < range.end);
            let (what, hint) = match clip.is_adjustment() {
                true => (
                    format!(
                        "adjustment clip {} has nothing beneath it to change",
                        clip.id
                    ),
                    "move it to a track above the clips it should change, or trim it to them",
                ),
                false => (
                    format!(
                        "clip {} blends ({}) with nothing but the background",
                        clip.id,
                        clip.blend.name()
                    ),
                    "move it to a track above the clips it should blend with, or set blend to normal",
                ),
            };
            for range in bare {
                findings.push(Finding {
                    code: "nothing_beneath",
                    start: seconds(range.start),
                    end: seconds(range.end),
                    message: what.clone(),
                    hint: hint.into(),
                });
            }
        }
    }

    // Keeping the pitch far from the source's own pace cuts the sound into
    // audibly repeated or skipped pieces.
    for clip in timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| frames.start < clip.end_frame && clip.start_frame < frames.end)
        .filter(|clip| clip.plays_audio() && clip.pitch == Pitch::Keep)
        // Backwards or forwards, what matters is how fast.
        .filter(|clip| {
            let speeds = clip.speed.values();
            speeds
                .iter()
                .any(|speed| !(0.5..=2.0).contains(&speed.abs()))
        })
    {
        findings.push(Finding {
            code: "stretched_audio",
            start: seconds(clip.start_frame),
            end: seconds(clip.end_frame),
            message: format!(
                "clip {} plays its sound at speed {} with its pitch kept, which can sound choppy or echoing",
                clip.id,
                match clip.speed.fixed() {
                    Some(speed) => speed.to_string(),
                    None => {
                        let speeds = clip.speed.values();
                        format!(
                            "{} to {}",
                            speeds.iter().copied().fold(f64::INFINITY, f64::min),
                            speeds.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        )
                    }
                }
            ),
            hint: "keep the speed between 0.5 and 2 (-0.5 and -2 backwards), set pitch to shift, or mute the clip".into(),
        });
    }

    // Text is laid out for the real canvas to see where its edges fall.
    let canvas = (timeline.width, timeline.height);
    let mut texts = Vec::new();
    placed(timeline, 0, frames.clone(), &mut texts);
    for (clip, shown) in texts {
        let Source::Text { text, font } = &clip.source else {
            continue;
        };
        // The color does not change where the letters fall, and a caption
        // leaves room for its words as large as they get.
        let sprite = text_picture(text, [255; 3], font.as_deref(), canvas, timeline.fps)?;
        let largest = clip.scale.values().into_iter().fold(0.0, f64::max) as f32;
        let angles = turns(&clip.rotation);
        // How far inside the canvas the text stays, at its worst moment.
        let inset = clip
            .position
            .values()
            .into_iter()
            .flat_map(|position| angles.iter().map(move |angle| (position, *angle)))
            .map(|(position, angle)| {
                let rect = sprite_rect(&sprite, largest, position.map(|v| v as f32), canvas);
                // A turned box is judged by the upright box around it.
                let (cos, sin) = (angle.cos().abs(), angle.sin().abs());
                let (width, height) = (
                    rect.width * cos + rect.height * sin,
                    rect.width * sin + rect.height * cos,
                );
                let x = rect.x + (rect.width - width) / 2.0;
                let y = rect.y + (rect.height - height) / 2.0;
                let horizontal = x.min(canvas.0 as f32 - x - width) / canvas.0 as f32;
                let vertical = y.min(canvas.1 as f32 - y - height) / canvas.1 as f32;
                horizontal.min(vertical)
            })
            .fold(f32::INFINITY, f32::min);
        let (code, message, hint) = if inset < 0.0 {
            (
                "text_clipped",
                "extends past the edge of the picture",
                "move its position toward the center, or lower its size or max_width",
            )
        } else if inset < SAFE_MARGIN {
            (
                "text_near_edge",
                "sits closer to the edge than screens reliably show",
                "keep text at least 2.5% of the picture away from every edge",
            )
        } else {
            continue;
        };
        findings.push(Finding {
            code,
            start: seconds(shown.start),
            end: seconds(shown.end),
            message: format!("text {} {message}", clip.id),
            hint: hint.into(),
        });
    }

    if options.pictures {
        // One small picture per second is enough to notice a black stretch.
        let step = (fps.as_f64().round() as i64).max(1);
        let mut compositor = Compositor::new(timeline);
        let mut canvas = Canvas::for_timeline(timeline, Some(160));
        let mut black: Vec<Range<i64>> = Vec::new();
        // A dip through black is black on purpose.
        let dips: Vec<Range<i64>> = timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .filter_map(|clip| {
                let entering = clip.transition.as_ref()?;
                matches!(entering.style, Transition::Dip { .. })
                    .then(|| clip.start_frame - entering.before..clip.start_frame + entering.after)
            })
            .collect();
        for frame in frames.clone().step_by(step as usize) {
            if no_picture
                .iter()
                .chain(&dips)
                .any(|range| range.contains(&frame))
            {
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

    let mut audio = None;
    if options.audio && Mixer::has_audio(timeline) {
        // The same mix a render makes, so clipping the limiter removes is
        // not reported.
        let mut mixer = Master::new(timeline)?;
        let mut meter = LoudnessMeter::new(timeline.sample_rate);
        let mut loudest = 0f32;
        let mut clipped: Vec<(Range<i64>, f32)> = Vec::new();
        let mut silent: Vec<Range<i64>> = Vec::new();
        for frame in frames.clone() {
            let samples = mixer.mix(frame)?;
            meter.push(samples);
            loudest = samples.iter().fold(loudest, |peak, s| peak.max(s.abs()));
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
        audio = Some(Loudness {
            integrated: meter.integrated(),
            // Digital silence reads -120 rather than minus infinity.
            peak_db: (20.0 * (loudest as f64).log10()).max(-120.0),
            before_normalization: mixer.measured,
        });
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
                    "lower gain_db on the clips playing here by at least {:.1}, or set output.limiter",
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
    Ok(Report { findings, audio })
}

/// The clips that touch `within`, each with the output frames it covers
/// there: the timeline's own, `offset` frames from its start, and those of
/// the compositions that clips show where and as they are. A composition
/// that is moved, scaled, turned or cropped puts its clips somewhere only
/// a look at the picture can tell.
fn placed<'t>(
    timeline: &'t Timeline,
    offset: i64,
    within: Range<i64>,
    found: &mut Vec<(&'t Clip, Range<i64>)>,
) {
    for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
        let shown = (clip.start_frame + offset).max(within.start)
            ..(clip.end_frame + offset).min(within.end);
        if shown.start >= shown.end {
            continue;
        }
        found.push((clip, shown.clone()));
        if let Source::Composition(nested) = &clip.source {
            let as_it_is = clip.scale == Animated::Fixed(1.0)
                && clip.position == Animated::Fixed([0.0, 0.0])
                && clip.rotation == Animated::Fixed(0.0)
                && clip.crop.is_none();
            if as_it_is {
                let start = offset + clip.start_frame - nested.first;
                placed(&nested.timeline, start, shown, found);
            }
        }
    }
}

/// Angles in radians that cover every turn `rotation` passes through:
/// its keys, and steps of at most 5° between them. Eases never overshoot,
/// so the turn between two keys stays between their values.
fn turns(rotation: &Animated<f64>) -> Vec<f32> {
    let values = rotation.values();
    let mut angles: Vec<f64> = values.first().copied().into_iter().collect();
    for pair in values.windows(2) {
        let steps = ((pair[1] - pair[0]).abs() / 5.0).ceil().clamp(1.0, 720.0) as usize;
        angles.extend((1..=steps).map(|n| pair[0] + (pair[1] - pair[0]) * n as f64 / steps as f64));
    }
    angles.into_iter().map(|a| a.to_radians() as f32).collect()
}
