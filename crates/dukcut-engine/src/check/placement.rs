//! Where things are drawn: text near or past the edges of the picture or
//! under what players cover, and media enlarged past its resolution.

use std::ops::Range;

use anyhow::Result;
use dukcut_core::project::{Animated, CheckRule};
use dukcut_core::timeline::Pose;
use dukcut_core::{Clip, Source, Timeline};
use dukcut_render::text::Sprite;

use super::limits::{SAFE_MARGIN, TITLE_SAFE, UPSCALED, VERTICAL_BOTTOM, VERTICAL_TOP};
use super::scope::Shown;
use super::{CheckOptions, Finding, number};
use crate::compose::{
    BUDGET, Fonts, enlargement, placement, sprite_rect, steps, steps_within, text_picture,
};

/// Text too close to an edge, past it, or outside the safe area. Returns
/// each text with its letters drawn, for the rules that look at the
/// picture behind them.
pub(super) fn text_edges<'s, 't>(
    timeline: &Timeline,
    texts: &'s [Shown<'t>],
    options: &CheckOptions,
    findings: &mut Vec<Finding>,
) -> Result<Vec<(&'s Shown<'t>, Sprite)>> {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let canvas = (timeline.width, timeline.height);
    let mut readable = Vec::new();
    let text_rules = [
        CheckRule::TextClipped,
        CheckRule::TextNearEdge,
        CheckRule::UnsafeArea,
        CheckRule::LowContrastText,
    ];
    if !options.wants_any(&text_rules) {
        return Ok(readable);
    }
    for shown in texts {
        let (clip, track) = (shown.clip, shown.track);
        let Source::Text {
            text,
            font,
            word_fonts,
        } = &clip.source
        else {
            continue;
        };
        let path = shown.path();
        let (from, to) = (seconds(shown.frames.start), seconds(shown.frames.end));
        // The color does not change where the letters fall, and a caption
        // leaves room for its words as large as they get. A soft shadow
        // may reach past the edge: only the letters count.
        let mut letters = text.clone();
        letters.shadow = None;
        let sprite = text_picture(
            &letters,
            [255; 3],
            &Fonts::of(font, word_fonts),
            canvas,
            timeline.fps,
        )?;
        let insets = insets(clip, &sprite, canvas);
        let inset = insets.iter().copied().fold(f32::INFINITY, f32::min);
        let edge = if inset < 0.0 {
            Some((
                CheckRule::TextClipped,
                "extends past the edge of the picture",
                "move its position toward the center, or lower its size or max_width",
            ))
        } else if inset < SAFE_MARGIN {
            Some((
                CheckRule::TextNearEdge,
                "sits closer to the edge than screens reliably show",
                "keep text at least 2.5% of the picture away from every edge",
            ))
        } else {
            None
        };
        if let Some((rule, message, hint)) = edge {
            findings.push(
                Finding::new(rule, from, to, format!("text {} {message}", clip.id), hint)
                    .about(&path, &track.id),
            );
        } else if let Some(finding) = unsafe_area(timeline, clip, insets) {
            findings.push(Finding {
                start: from,
                end: to,
                ..finding.about(&path, &track.id)
            });
        }
        readable.push((shown, sprite));
    }
    Ok(readable)
}

/// How far inside the canvas each edge of a text drawn as `sprite` stays,
/// at its worst moment, as a fraction of the canvas: left, right, top,
/// bottom.
fn insets(clip: &Clip, sprite: &Sprite, canvas: (u32, u32)) -> [f32; 4] {
    let shaken = shaken(clip, canvas);
    let largest = (clip
        .scale
        .swept()
        .into_iter()
        .map(dukcut_core::Scale::max_abs)
        .fold(0.0, f64::max)
        * shaken.scale[0]) as f32;
    let angles: Vec<f32> = turns(&clip.rotation)
        .into_iter()
        .flat_map(|angle| {
            let turn = shaken.rotation.to_radians() as f32;
            [angle - turn, angle, angle + turn]
        })
        .collect();
    let mut insets = [f32::INFINITY; 4];
    let positions = clip.position.swept().into_iter().flat_map(|[x, y]| {
        let [dx, dy] = shaken.position;
        [
            [x - dx, y - dy],
            [x + dx, y - dy],
            [x - dx, y + dy],
            [x + dx, y + dy],
        ]
    });
    for position in positions {
        for angle in &angles {
            let rect = sprite_rect(
                sprite,
                [largest, largest],
                position.map(|v| v as f32),
                canvas,
            );
            // A turned box is judged by the upright box around it.
            let (cos, sin) = (angle.cos().abs(), angle.sin().abs());
            let (width, height) = (
                rect.width * cos + rect.height * sin,
                rect.width * sin + rect.height * cos,
            );
            let x = rect.x + (rect.width - width) / 2.0;
            let y = rect.y + (rect.height - height) / 2.0;
            let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
            for (inset, value) in insets.iter_mut().zip([
                x / cw,
                (cw - x - width) / cw,
                y / ch,
                (ch - y - height) / ch,
            ]) {
                *inset = inset.min(value);
            }
        }
    }
    insets
}

/// The farthest a clip's shake takes its picture from where it would be:
/// how far its center moves each way, in position units, the degrees it
/// turns and what its size is multiplied by. Nothing for a clip without one.
fn shaken(clip: &Clip, canvas: (u32, u32)) -> Pose {
    let Some(peaks) = clip.shake.as_ref().map(|shake| shake.peaks()) else {
        return Pose {
            scale: [1.0, 1.0],
            position: [0.0, 0.0],
            anchor: [0.0, 0.0],
            rotation: 0.0,
        };
    };
    // Position units are half the canvas each way; the shake's are its height.
    let (width, height) = (canvas.0 as f64, canvas.1 as f64);
    Pose {
        scale: [peaks.scale, peaks.scale],
        position: [
            2.0 * peaks.offset[0] * height / width,
            2.0 * peaks.offset[1],
        ],
        anchor: [0.0, 0.0],
        rotation: peaks.rotation,
    }
}

/// Text within the title-safe margin, or, on a vertical video, under the
/// controls short-video apps draw over the top and bottom.
fn unsafe_area(timeline: &Timeline, clip: &Clip, insets: [f32; 4]) -> Option<Finding> {
    let vertical = timeline.height as f32 / timeline.width as f32 >= 1.7;
    let margins = match vertical {
        true => [TITLE_SAFE, TITLE_SAFE, VERTICAL_TOP, VERTICAL_BOTTOM],
        false => [TITLE_SAFE; 4],
    };
    let names = ["left", "right", "top", "bottom"];
    let over: Vec<usize> = (0..4).filter(|&e| insets[e] < margins[e] - 1e-4).collect();
    if over.is_empty() {
        return None;
    }
    let what: Vec<String> = over
        .iter()
        .map(|&e| {
            format!(
                "{:.1}% from the {} edge (keep {:.0}%{})",
                insets[e] * 100.0,
                names[e],
                margins[e] * 100.0,
                match (vertical, e) {
                    (true, 2 | 3) => ": app controls cover it on TikTok, Reels and Shorts",
                    _ => "",
                }
            )
        })
        .collect();
    // Position units are half the canvas: moving by d shifts by d/2 of it.
    let mut shift = [0f64; 2];
    let mut squeezed = false;
    for &e in &over {
        // A little more, so the rounded position is inside.
        let needed = 2.0 * (margins[e] - insets[e]) as f64 + 0.002;
        let (axis, sign) = match e {
            0 => (0, 1.0),
            1 => (0, -1.0),
            2 => (1, 1.0),
            _ => (1, -1.0),
        };
        if shift[axis] != 0.0 && shift[axis].signum() != sign {
            squeezed = true;
        }
        shift[axis] += sign * needed;
    }
    let hint = match (squeezed, clip.position.fixed()) {
        (true, _) => {
            "it is too large to fit inside the margins: lower its size or max_width".into()
        }
        (false, Some([x, y])) => {
            let (x, y) = (x + shift[0], y + shift[1]);
            // Moving away from one edge must not push it into the other.
            let fits = over.len() == 1
                || over.iter().all(|&e| match e {
                    0 | 1 => insets[1 - e] as f64 - shift[0].abs() / 2.0 >= margins[1 - e] as f64,
                    _ => insets[5 - e] as f64 - shift[1].abs() / 2.0 >= margins[5 - e] as f64,
                });
            match fits {
                true => format!(
                    "move it inside: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"position\":[{}, {}]}}}}",
                    clip.id,
                    number(x),
                    number(y)
                ),
                false => "lower its size or max_width so it fits inside the margins".into(),
            }
        }
        (false, None) => format!(
            "move its position keys by [{}, {}], or lower its size",
            number(shift[0]),
            number(shift[1])
        ),
    };
    Some(Finding::new(
        CheckRule::UnsafeArea,
        0.0,
        0.0,
        format!("text {} comes within {}", clip.id, what.join(", ")),
        hint,
    ))
}

/// How much the compositions around a clip enlarge it.
#[derive(Clone, Copy)]
pub(super) struct Grown {
    /// How many times larger than their pixels they show what they hold:
    /// what media in them must be sharper for.
    by: f64,
    /// How many times larger they show what they draw, each drawn for a
    /// canvas as much larger as it is shown within the budget it has:
    /// what text and shapes in them are enlarged by.
    after: f64,
    /// The most any outer composition's canvas is enlarged by once painted:
    /// an inner composition drawn smaller into it cannot recover pixels
    /// that canvas already lost.
    worst: f64,
    /// The budget they leave what they hold, in canvases.
    budget: f32,
    /// Whether one is a variant drawn at the project's size and enlarged
    /// by its fit, as it is without `DUKCUT_SHARP_VARIANTS=1`.
    variant: bool,
}

impl Grown {
    /// A clip in no composition.
    pub(super) const NONE: Grown = Grown {
        by: 1.0,
        after: 1.0,
        worst: 1.0,
        budget: BUDGET,
        variant: false,
    };
}

/// Media drawn much larger than its source, and text and shapes in
/// compositions that enlarge them past what they can be drawn larger for:
/// `grown` is how much the compositions around it enlarge it.
pub(super) fn enlarged(
    timeline: &Timeline,
    offset: i64,
    within: Range<i64>,
    prefix: &str,
    grown: Grown,
    findings: &mut Vec<Finding>,
) {
    let canvas = (timeline.width, timeline.height);
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in &track.clips {
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if shown.start >= shown.end || !clip.shows_picture() {
                continue;
            }
            // A blurred picture hides its own softness.
            if clip.effects.softens() {
                continue;
            }
            let source = match &clip.source {
                Source::Media(media) => match media.picture {
                    // SVG files are drawn for the canvas, under .dukcut/svg.
                    Some(_)
                        if media
                            .path
                            .parent()
                            .is_some_and(|dir| dir.ends_with(".dukcut/svg")) =>
                    {
                        continue;
                    }
                    Some(size) => size,
                    None => continue,
                },
                Source::Composition(nested) if nested.fitted => {
                    (nested.timeline.width, nested.timeline.height)
                }
                Source::Composition(_) => canvas,
                // Drawn for a canvas as much larger as they are shown,
                // so enlarged by at most `SHARP` themselves, and so is the
                // canvas of a composition, but within its budget, past
                // which what it holds is enlarged with it. (Capped by
                // theirs, sprites are left enlarged past `UPSCALED` only
                // when shown over 4.5 times the canvas's area, mostly off
                // it.)
                Source::Text { .. } | Source::Shape(_) => {
                    let largest = (clip
                        .scale
                        .swept()
                        .into_iter()
                        .map(dukcut_core::Scale::max_abs)
                        .fold(0.0, f64::max)
                        * shaken(clip, canvas).scale[0]) as f32;
                    let drawn = (largest / enlargement(steps(largest))).max(1.0);
                    let at = (seconds(shown.start), seconds(shown.end));
                    let enlarged = (drawn as f64 * grown.after).max(grown.worst);
                    let variant = grown.variant;
                    resampled(clip, &track.id, enlarged, variant, prefix, at, findings);
                    continue;
                }
                _ => continue,
            };
            let largest = clip
                .scale
                .swept()
                .into_iter()
                .map(dukcut_core::Scale::max_abs)
                .fold(0.0, f64::max)
                * shaken(clip, canvas).scale[0];
            let crops = match &clip.crop {
                Some(crop) => crop.swept(),
                None => vec![[0.0, 0.0, 1.0, 1.0]],
            };
            // Source pixels per canvas pixel, and per output pixel, at the
            // worst moment.
            let own = crops
                .iter()
                .map(|crop| {
                    let (_, _, w, h) = crate::compose::crop_rect(Some(*crop), source.0, source.1);
                    let rect = placement(
                        clip.fit,
                        [largest as f32, largest as f32],
                        [0.0, 0.0],
                        (w, h),
                        canvas,
                    );
                    (w as f64 / rect.width as f64).min(h as f64 / rect.height as f64)
                })
                .fold(f64::INFINITY, f64::min);
            let density = own / grown.by;
            match &clip.source {
                Source::Composition(nested) => {
                    // Drawn for a canvas as much larger as it is shown,
                    // within the budget left (see `compose::clip`).
                    let shown_by = 1.0 / own.max(1e-9);
                    let soft_variant = nested.fitted
                        && !nested.sharp
                        && steps_within(shown_by as f32, grown.budget) > 0;
                    let steps = match soft_variant {
                        true => 0,
                        false => steps_within(shown_by as f32, grown.budget),
                    };
                    let after = grown.after * shown_by / enlargement(steps) as f64;
                    let inside = Grown {
                        by: 1.0 / density.max(1e-9),
                        after,
                        worst: grown.worst.max(after),
                        budget: grown.budget / 2f32.powi(steps),
                        variant: grown.variant || soft_variant,
                    };
                    let start = offset + clip.start_frame - nested.first;
                    enlarged(
                        &nested.timeline,
                        start,
                        shown,
                        &format!("{prefix}{}/", clip.id),
                        inside,
                        findings,
                    );
                }
                _ if density < UPSCALED => {
                    let fixed = clip.crop.is_none() && grown.by == 1.0;
                    findings.push(
                        Finding::new(
                            CheckRule::Upscaled,
                            seconds(shown.start),
                            seconds(shown.end),
                            format!(
                                "clip {} is drawn {:.2}× larger than its source ({}x{}), so it looks soft",
                                clip.id,
                                1.0 / density,
                                source.0,
                                source.1
                            ),
                            match fixed {
                                true => format!(
                                    "use a source of at least {}x{} pixels, or lower scale to {:.2} or less",
                                    (source.0 as f64 / density * UPSCALED).ceil(),
                                    (source.1 as f64 / density * UPSCALED).ceil(),
                                    (largest * density / UPSCALED * 100.0).floor() / 100.0
                                ),
                                false => "use a larger source, or crop and scale it less".into(),
                            },
                        )
                        .about(format!("{prefix}{}", clip.id), &track.id),
                    );
                }
                _ => {}
            }
        }
    }
}

/// A text or shape clip shown `enlarged` times larger than it is drawn,
/// mostly by the compositions around it, whose canvas could not be drawn
/// as large as they are shown within its budget: past [`UPSCALED`] it
/// looks soft.
fn resampled(
    clip: &Clip,
    track: &str,
    enlarged: f64,
    variant: bool,
    prefix: &str,
    (start, end): (f64, f64),
    findings: &mut Vec<Finding>,
) {
    if enlarged * UPSCALED <= 1.0 {
        return;
    }
    let kind = match clip.source {
        Source::Text { .. } => "text",
        _ => "shape",
    };
    let (by, hint) = match variant {
        true => (
            "the variant's fit",
            "render the variant with DUKCUT_SHARP_VARIANTS=1 to draw it at the size it is shown at, or overlay its track",
        ),
        false => (
            "the composition it is in",
            "make it larger inside the composition, and scale the composition less",
        ),
    };
    findings.push(
        Finding::new(
            CheckRule::Upscaled,
            start,
            end,
            format!(
                "{kind} {} is enlarged {enlarged:.2}× with {by}, so it looks soft",
                clip.id
            ),
            hint,
        )
        .about(format!("{prefix}{}", clip.id), track),
    );
}

/// Reports clips of a source whose file asks to be turned in a way
/// dukcut does not do (anything but quarter turns and mirrors), so it is
/// drawn as stored; compositions included.
pub(super) fn ignored_rotation(
    timeline: &Timeline,
    within: Range<i64>,
    findings: &mut Vec<Finding>,
) {
    media_clips(
        timeline,
        0,
        within,
        "",
        &mut |clip, media, seconds| {
            media.rotation_ignored.then(|| {
            Finding::new(
                CheckRule::IgnoredRotation,
                seconds.0,
                seconds.1,
                format!(
                    "clip {} plays asset {}, whose file asks to be shown turned by other than a quarter turn; dukcut draws it as stored, which may be sideways or tilted",
                    clip.id, media.asset
                ),
                "turn the clip with rotation if it looks wrong, or use a copy of the file made upright, such as ffmpeg -i in.mp4 out.mp4 makes",
            )
        })
        },
        findings,
    );
}

/// Reports clips that play moving pictures of a source with a variable
/// frame rate (frames at irregular times), whose frames are repeated or
/// dropped to fit the output's rate; not a freeze frame, which shows one.
/// Compositions included.
pub(super) fn variable_frame_rate(
    timeline: &Timeline,
    within: Range<i64>,
    findings: &mut Vec<Finding>,
) {
    let fps = timeline.fps;
    media_clips(
        timeline,
        0,
        within,
        "",
        &mut |clip, media, seconds| {
            (media.variable_frame_rate && clip.speed != Animated::Fixed(0.0)).then(|| {
            Finding::new(
                CheckRule::VariableFrameRate,
                seconds.0,
                seconds.1,
                format!(
                    "clip {} plays asset {}, recorded at a variable frame rate (as screen recorders and phones do): each frame is shown from its own time, so sound stays in sync, but frames are repeated or dropped to fit {} fps, which can look uneven",
                    clip.id, media.asset, number(fps.as_f64())
                ),
                format!(
                    "fine for most footage; if exact frame cadence matters, use a constant-rate copy, such as ffmpeg -i in.mp4 -fps_mode cfr -r {} out.mp4 makes",
                    number(fps.as_f64())
                ),
            )
            .info()
        })
        },
        findings,
    );
}

/// Reports clips that play a source whose transparency this build cannot
/// decode (VP8 or VP9 alpha without libvpx), so it is drawn as an opaque
/// picture, black where it should be clear; compositions included.
pub(super) fn undecodable_alpha(
    timeline: &Timeline,
    within: Range<i64>,
    findings: &mut Vec<Finding>,
) {
    media_clips(
        timeline,
        0,
        within,
        "",
        &mut |clip, media, seconds| {
            media.alpha_undecodable.then(|| {
                Finding::new(
                    CheckRule::UndecodableAlpha,
                    seconds.0,
                    seconds.1,
                    format!(
                        "clip {} plays asset {}, whose file has transparency (VP8 or VP9 alpha) this dukcut cannot decode, so it is drawn opaque: black where it should be clear",
                        clip.id, media.asset
                    ),
                    "convert it to ProRes 4444, which keeps the transparency: ffmpeg -c:v libvpx-vp9 -i in.webm -c:v prores_ks -profile:v 4444 -pix_fmt yuva444p10le out.mov (use -c:v libvpx before -i for VP8)",
                )
            })
        },
        findings,
    );
}

/// What [`media_clips`] asks of each clip: the clip, its source and the
/// seconds of the output it is shown, and the finding about it, if any.
type MediaRule<'a> =
    dyn FnMut(&Clip, &dukcut_core::timeline::Media, (f64, f64)) -> Option<Finding> + 'a;

/// Calls `found` for each clip of a media source shown within `within`
/// (output frames), compositions followed down, with the seconds of the
/// output it is shown; what it returns is reported about the clip.
fn media_clips(
    timeline: &Timeline,
    offset: i64,
    within: Range<i64>,
    prefix: &str,
    found: &mut MediaRule,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in &track.clips {
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if shown.start >= shown.end || !clip.shows_picture() {
                continue;
            }
            match &clip.source {
                Source::Composition(nested) => media_clips(
                    &nested.timeline,
                    offset + clip.start_frame - nested.first,
                    shown,
                    &format!("{prefix}{}/", clip.id),
                    found,
                    findings,
                ),
                Source::Media(media) => {
                    if let Some(finding) =
                        found(clip, media, (seconds(shown.start), seconds(shown.end)))
                    {
                        findings.push(finding.about(format!("{prefix}{}", clip.id), &track.id));
                    }
                }
                _ => {}
            }
        }
    }
}

/// Angles in radians that cover every turn `rotation` passes through:
/// its keys (and, where an ease overshoots, the values it passes on the
/// way), and steps of at most 5° between them.
fn turns(rotation: &Animated<f64>) -> Vec<f32> {
    let values = rotation.swept();
    let mut angles: Vec<f64> = values.first().copied().into_iter().collect();
    for pair in values.windows(2) {
        let steps = ((pair[1] - pair[0]).abs() / 5.0).ceil().clamp(1.0, 720.0) as usize;
        angles.extend((1..=steps).map(|n| pair[0] + (pair[1] - pair[0]) * n as f64 / steps as f64));
    }
    angles.into_iter().map(|a| a.to_radians() as f32).collect()
}
