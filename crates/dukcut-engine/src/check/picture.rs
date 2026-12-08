//! What the picture looks like: black stretches, and text the picture
//! behind it makes hard to read.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use anyhow::Result;
use dukcut_core::project::{CheckRule, Transition};
use dukcut_core::{Source, Timeline};
use dukcut_render::text::Sprite;

use super::limits::{BLACK_LUMA, MIN_CONTRAST};
use super::memo::{Measure, Memo};
use super::scope::Shown;
use super::{CheckOptions, Finding};
use crate::compose::{Compositor, sprite_rect};
use crate::pieces;
use crate::stills::Canvas;

/// Which letter color of a text is judged (`color`, `karaoke.active_color`
/// ...), and the color unless it is the text's own.
type Role = (&'static str, [u8; 3]);

/// WCAG relative luminance of an sRGB color.
fn luminance([r, g, b]: [f64; 3]) -> f64 {
    let linear = |c: f64| match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn rgb_luminance(color: [u8; 3]) -> f64 {
    luminance(color.map(|c| c as f64 / 255.0))
}

/// Luminance of a BT.709 limited-range Y'CbCr pixel.
fn yuv_luminance(y: u8, u: u8, v: u8) -> f64 {
    let y = (y as f64 - 16.0) / 219.0;
    let (cb, cr) = ((u as f64 - 128.0) / 224.0, (v as f64 - 128.0) / 224.0);
    luminance([
        (y + 1.5748 * cr).clamp(0.0, 1.0),
        (y - 0.1873 * cb - 0.4681 * cr).clamp(0.0, 1.0),
        (y + 1.8556 * cb).clamp(0.0, 1.0),
    ])
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// For each text and letter color judged: frames measured, frames hard
/// to read, and the lowest typical contrast.
type Measured = BTreeMap<(usize, usize), (usize, usize, f64)>;

/// Black stretches, and text the picture behind it makes hard to read.
pub(super) fn look(
    timeline: &Timeline,
    options: &CheckOptions,
    frames: &Range<i64>,
    no_picture: &[Range<i64>],
    readable: &[(&Shown, Sprite)],
    memo: &mut Memo,
    findings: &mut Vec<Finding>,
) -> Result<()> {
    // One small picture per second is enough to notice a black stretch.
    let step = (timeline.fps.as_f64().round() as i64).max(1);
    // The frames to draw: until when a black picture there counts as a
    // black stretch, when black is looked for there, and the texts
    // (indexes into `judged`) to measure.
    let mut wanted: BTreeMap<i64, (Option<i64>, Vec<usize>)> = BTreeMap::new();
    if options.wants(CheckRule::Black) {
        let dips = dips(timeline);
        for (frame, until) in samples(timeline, frames, step) {
            if !no_picture
                .iter()
                .chain(&dips)
                .any(|range| range.contains(&frame))
            {
                wanted.entry(frame).or_default().0 = Some(until);
            }
        }
    }
    // The letter colors of each text to judge.
    let mut judged: Vec<(usize, Vec<Role>)> = Vec::new();
    if options.wants(CheckRule::LowContrastText) {
        for (index, (shown, _)) in readable.iter().enumerate() {
            let Some(roles) = roles(shown) else {
                continue;
            };
            // A few moments spread over the time it is seen.
            let seen = shown.frames.clone();
            let length = seen.end - seen.start;
            let count = (length / step).clamp(1, 5);
            for n in 0..count {
                let frame = seen.start + (2 * n + 1) * length / (2 * count);
                wanted.entry(frame).or_default().1.push(judged.len());
            }
            judged.push((index, roles));
        }
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let (black, measured) = draw(timeline, &wanted, &judged, readable, memo)?;
    black_stretches(timeline, black, findings);
    low_contrast(timeline, &measured, &judged, readable, findings);
    Ok(())
}

/// The frames looked at for black within `frames`, each with the frame
/// the next one is at: one every `step` frames, counted from each start
/// and end of a clip that is not text, so they move along with the clips
/// when an edit shifts them and show what they showed before (which
/// [`Memo`] then knows).
fn samples(timeline: &Timeline, frames: &Range<i64>, step: i64) -> Vec<(i64, i64)> {
    let mut edges: Vec<i64> = vec![0, timeline.frames];
    for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
        if let Some(entering) = &clip.transition {
            edges.extend([
                clip.start_frame - entering.before,
                clip.start_frame + entering.after,
            ]);
        }
        if !matches!(clip.source, Source::Text { .. }) {
            edges.extend([clip.start_frame, clip.end_frame]);
        }
    }
    edges.retain(|edge| (0..=timeline.frames).contains(edge));
    edges.sort_unstable();
    edges.dedup();
    let mut at: Vec<i64> = edges
        .windows(2)
        .flat_map(|pair| (pair[0]..pair[1]).step_by(step as usize))
        .filter(|frame| frames.contains(frame))
        .collect();
    // The first frame checked is looked at even between two samples.
    if at.first() != Some(&frames.start) {
        at.insert(0, frames.start);
    }
    let next = at.iter().skip(1).copied().chain([frames.end]);
    at.iter().copied().zip(next).collect()
}

/// A dip through black is black on purpose, and so is a picture fading
/// in from black or out to it.
fn dips(timeline: &Timeline) -> Vec<Range<i64>> {
    let mut dips: Vec<Range<i64>> = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter_map(|clip| {
            let entering = clip.transition.as_ref()?;
            matches!(entering.style, Transition::Dip { .. })
                .then(|| clip.start_frame - entering.before..clip.start_frame + entering.after)
        })
        .collect();
    for clip in timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.shows_picture())
    {
        dips.push(clip.start_frame..clip.start_frame + clip.fade_in);
        dips.push(clip.end_frame - clip.fade_out..clip.end_frame);
    }
    dips
}

/// The letter colors of a text to judge, and why: none when it is turned
/// or has an outline that stands out from the letters, which makes them
/// readable on anything.
fn roles(shown: &Shown) -> Option<Vec<Role>> {
    let clip = shown.clip;
    let Source::Text { text, .. } = &clip.source else {
        return None;
    };
    let shaken = clip
        .shake
        .as_ref()
        .is_some_and(|shake| shake.peaks().rotation > 0.0);
    if shaken || clip.rotation.values().iter().any(|&angle| angle != 0.0) {
        return None;
    }
    let colors: Vec<[u8; 3]> = text.color.values().into_iter().map(|c| c.0).collect();
    let outlined = text.outline >= 0.05
        && colors.iter().all(|&color| {
            contrast(rgb_luminance(color), rgb_luminance(text.outline_color.0)) >= MIN_CONTRAST
        });
    if outlined {
        return None;
    }
    let mut roles: Vec<(&'static str, [u8; 3])> = vec![("color", [0; 3])];
    for word in &text.words {
        if let (Some(color), None) = (word.color, word.background) {
            roles.push(("word color", color.0));
        }
    }
    if let Some(karaoke) = text.karaoke.as_ref().filter(|_| text.is_timed()) {
        if karaoke.active_background.is_none() {
            roles.push(("karaoke.active_color", karaoke.active_color.0));
        }
        for (role, color) in [
            ("karaoke.spoken_color", karaoke.spoken_color),
            ("karaoke.unspoken_color", karaoke.unspoken_color),
        ] {
            if let Some(color) = color {
                roles.push((role, color.0));
            }
        }
    }
    Some(roles)
}

/// The canvases the picture rules draw on: black stretches are looked for
/// on the small one, text on the large one.
const SMALL: u32 = 160;
const LARGE: u32 = 480;

/// A frame to draw: whether its small picture is wanted, and the texts
/// (indexes into `judged`) to measure on its large one.
type Job = (i64, bool, Vec<usize>);

/// The typical contrast of each letter color of a text, or `None` when
/// there was too little to judge it by.
type Contrasts = Option<Vec<f64>>;

/// What drawing a frame found: the mean luma of the small picture, and
/// the typical contrasts of each text measured.
type Drawn = (Option<u64>, Vec<(usize, Contrasts)>);

/// Frames each worker draws at least, so that a worker does not spend
/// more time finding its first frame than drawing.
const LEAST_PER_WORKER: usize = 8;

/// Measures the `wanted` frames: the black stretches among them, and how
/// the judged texts read. What was measured on a frame before, as `memo`
/// keeps it, is not drawn again; the rest is drawn on every core, each
/// worker taking a run of neighbouring frames in time order.
fn draw(
    timeline: &Timeline,
    wanted: &BTreeMap<i64, (Option<i64>, Vec<usize>)>,
    judged: &[(usize, Vec<Role>)],
    readable: &[(&Shown, Sprite)],
    memo: &mut Memo,
) -> Result<(Vec<Range<i64>>, Measured)> {
    // What each frame shows, and what is known of it already.
    let mut lumas: BTreeMap<i64, (String, Option<u64>)> = BTreeMap::new();
    let mut texts: BTreeMap<(i64, usize), (String, Option<Contrasts>)> = BTreeMap::new();
    let mut jobs: Vec<Job> = Vec::new();
    for (&frame, (dark, which)) in wanted {
        let mut job: Job = (frame, false, Vec::new());
        if dark.is_some() {
            let key = format!(
                "luma {}",
                pieces::frame_key(timeline, frame, &format!("check {SMALL}"))?
            );
            let known = match memo.get(&key) {
                Some(Measure::Luma(mean)) => Some(mean),
                _ => None,
            };
            job.1 = known.is_none();
            lumas.insert(frame, (key, known));
        }
        if !which.is_empty() {
            let picture = pieces::frame_key(timeline, frame, &format!("check {LARGE}"))?;
            for &which in which {
                let (index, roles) = &judged[which];
                let (shown, _) = &readable[*index];
                // The text itself, and which of its colors are judged: what
                // is measured on the picture.
                let text = pieces::clip_key(timeline, shown.clip, frame - shown.offset)?;
                let key = format!("contrast {picture} {text} {roles:?}");
                let known = match memo.get(&key) {
                    Some(Measure::Contrasts(Some(bits))) if bits.len() == roles.len() => {
                        Some(Some(bits.into_iter().map(f64::from_bits).collect()))
                    }
                    Some(Measure::Contrasts(None)) => Some(None),
                    _ => None,
                };
                if known.is_none() {
                    job.2.push(which);
                }
                texts.insert((frame, which), (key, known));
            }
        }
        if job.1 || !job.2.is_empty() {
            jobs.push(job);
        }
    }

    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = (jobs.len() / LEAST_PER_WORKER).clamp(1, cores);
    let per = jobs.len().div_ceil(workers).max(1);
    let work = |run: &[Job]| -> Result<Vec<Drawn>> {
        let mut compositor = Compositor::new(timeline);
        if workers > 1 {
            compositor = compositor.with_decoder_threads(1);
        }
        let mut small = Canvas::for_timeline(timeline, Some(SMALL));
        let mut large = Canvas::for_timeline(timeline, Some(LARGE));
        let mut out = Vec::with_capacity(run.len());
        for (frame, dark, which) in run {
            let mut mean = None;
            if *dark {
                small.draw(&mut compositor, *frame)?;
                let luma = &small.planes[0];
                mean =
                    Some(luma.iter().map(|&value| value as u64).sum::<u64>() / luma.len() as u64);
            }
            let mut found = Vec::new();
            if !which.is_empty() {
                large.draw(&mut compositor, *frame)?;
                for &which in which {
                    let (index, roles) = &judged[which];
                    let (shown, sprite) = &readable[*index];
                    found.push((
                        which,
                        contrasts(timeline, shown, sprite, roles, &large, *frame),
                    ));
                }
            }
            out.push((mean, found));
        }
        Ok(out)
    };
    let drawn: Vec<Result<Vec<Drawn>>> = match workers {
        1 => vec![work(&jobs)],
        _ => std::thread::scope(|scope| {
            // Each frame's own drawing stays on its worker's thread: with a
            // worker per core, spreading it further only adds contention.
            let alone = |run| match rayon::ThreadPoolBuilder::new().num_threads(1).build() {
                Ok(pool) => pool.install(|| work(run)),
                Err(_) => work(run),
            };
            let handles: Vec<_> = jobs
                .chunks(per)
                .map(|run| scope.spawn(move || alone(run)))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("a check worker panicked"))
                .collect()
        }),
    };
    let mut results = Vec::with_capacity(jobs.len());
    for run in drawn {
        results.extend(run?);
    }
    for ((frame, _, _), (mean, found)) in jobs.iter().zip(results) {
        if let Some(mean) = mean {
            let entry = lumas.get_mut(frame).expect("a luma was asked for");
            memo.put(entry.0.clone(), Measure::Luma(mean));
            entry.1 = Some(mean);
        }
        for (which, typicals) in found {
            let entry = texts
                .get_mut(&(*frame, which))
                .expect("a text was asked for");
            let bits = typicals
                .as_ref()
                .map(|typicals| typicals.iter().map(|t| t.to_bits()).collect());
            memo.put(entry.0.clone(), Measure::Contrasts(bits));
            entry.1 = Some(typicals);
        }
    }

    // Now in time order, as if drawn one after the other.
    let mut black: Vec<Range<i64>> = Vec::new();
    let mut measured = Measured::new();
    for (&frame, (dark, which)) in wanted {
        if let Some(until) = *dark
            && lumas[&frame].1.expect("every luma was measured") <= BLACK_LUMA
        {
            match black.last_mut() {
                Some(last) if last.end == frame => last.end = until,
                _ => black.push(frame..until),
            }
        }
        for &which in which {
            let typicals = texts[&(frame, which)]
                .1
                .clone()
                .expect("every text was measured");
            let Some(typicals) = typicals else {
                continue;
            };
            for (role, typical) in typicals.into_iter().enumerate() {
                let entry = measured
                    .entry((which, role))
                    .or_insert((0, 0, f64::INFINITY));
                entry.0 += 1;
                entry.2 = entry.2.min(typical);
                if typical < MIN_CONTRAST {
                    entry.1 += 1;
                }
            }
        }
    }
    Ok((black, measured))
}

/// The typical contrast of each of a text's letter colors with the picture
/// behind it at `frame` (`canvas` has it drawn), or `None` when there is
/// too little to judge.
fn contrasts(
    timeline: &Timeline,
    shown: &Shown,
    sprite: &Sprite,
    roles: &[Role],
    canvas: &Canvas,
    frame: i64,
) -> Option<Vec<f64>> {
    let behind = backdrop(timeline, shown, sprite, canvas, frame)?;
    let clip = shown.clip;
    let local = clip.local_seconds(frame - shown.offset, timeline.fps);
    let Source::Text { text, .. } = &clip.source else {
        return None;
    };
    let typicals = roles
        .iter()
        .map(|&(name, color)| {
            let color = match name {
                "color" => text.color.at(local).unwrap_or_default().0,
                _ => color,
            };
            let letters = rgb_luminance(color);
            let mut ratios: Vec<f64> = behind.iter().map(|&l| contrast(letters, l)).collect();
            ratios.sort_by(f64::total_cmp);
            ratios[ratios.len() / 2]
        })
        .collect();
    Some(typicals)
}

fn black_stretches(timeline: &Timeline, black: Vec<Range<i64>>, findings: &mut Vec<Finding>) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for range in black {
        findings.push(Finding::new(
            CheckRule::Black,
            seconds(range.start),
            seconds(range.end),
            "the picture is black",
            "check the clip's in point, or trim this part away",
        ));
    }
}

/// One finding per text: its first color that is hard to read on at least
/// half the frames measured.
fn low_contrast(
    timeline: &Timeline,
    measured: &Measured,
    judged: &[(usize, Vec<Role>)],
    readable: &[(&Shown, Sprite)],
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let mut reported = BTreeSet::new();
    for (&(which, role), &(seen, low, lowest)) in measured {
        if seen == 0 || low * 2 < seen || !reported.insert(which) {
            continue;
        }
        let (index, roles) = &judged[which];
        let (shown, _) = &readable[*index];
        let clip = shown.clip;
        let Source::Text { text, .. } = &clip.source else {
            continue;
        };
        let (name, color) = roles[role];
        let color = match name {
            "color" => text.color.values().first().map_or([255; 3], |c| c.0),
            _ => color,
        };
        let outline = match rgb_luminance(color) > 0.18 {
            true => "#000000",
            false => "#ffffff",
        };
        findings.push(
            Finding::new(
                CheckRule::LowContrastText,
                seconds(shown.frames.start),
                seconds(shown.frames.end),
                format!(
                    "text {} ({name} {}) has a contrast of {:.1}:1 with the picture behind it, under {MIN_CONTRAST}:1, on {low} of {seen} frames looked at",
                    clip.id,
                    hex(color),
                    lowest
                ),
                format!(
                    "give it an outline (text.outline 0.08, outline_color {outline}) or a background box (text.background), or another color"
                ),
            )
            .about(shown.path(), &shown.track.id),
        );
    }
}

/// Luminance of the picture right around the letters of a text at `frame`
/// (`canvas` has the frame drawn), where no letter covers it: inside its
/// box when it has one. `None` when it is barely visible or too little of
/// the picture shows between its letters.
fn backdrop(
    timeline: &Timeline,
    shown: &Shown,
    sprite: &Sprite,
    canvas: &Canvas,
    frame: i64,
) -> Option<Vec<f64>> {
    let clip = shown.clip;
    let Source::Text { text, .. } = &clip.source else {
        return None;
    };
    let fps = timeline.fps;
    let own = frame - shown.offset;
    if clip.opacity_at(own, fps) < 0.5 {
        return None;
    }
    let local = clip.local_seconds(own, fps);
    let full = (timeline.width, timeline.height);
    // Where it is at this frame, shaken or not.
    let pose = clip.pose_at(local, full);
    let scale = pose.scale.map(|v| v as f32);
    if scale[0].abs().min(scale[1].abs()) <= 0.05 {
        return None;
    }
    let position = pose.position.map(|v| v as f32);
    let rect = sprite_rect(sprite, scale, position, full);
    let k = canvas.width as f32 / full.0 as f32;
    // Around the letters by half their size, or the box they sit in.
    let margin = match text.background {
        Some(_) => 0.0,
        None => 0.5 * text.size as f32 * full.1 as f32 * scale[0].abs().max(scale[1].abs()),
    };
    let (x0, y0) = (
        ((rect.x - margin) * k).floor().max(0.0) as u32,
        ((rect.y - margin) * k).floor().max(0.0) as u32,
    );
    let (x1, y1) = (
        (((rect.x + rect.width + margin) * k).ceil() as u32).min(canvas.width),
        (((rect.y + rect.height + margin) * k).ceil() as u32).min(canvas.height),
    );
    // A box is part of the sprite; its letters are what is more opaque.
    // On a box that is nearly opaque nothing is, so the letters are counted
    // with it: they are the smaller part, and the typical value is the box.
    let glyph = match text.background {
        Some(_) => ((text.background_opacity * 255.0) as u8).saturating_add(24),
        None => 24,
    };
    let (sx_scale, sy_scale) = (scale[0].abs(), scale[1].abs());
    let per_pixel_x = 1.0 / (k * sx_scale);
    let per_pixel_y = 1.0 / (k * sy_scale);
    let mut out = Vec::new();
    for cy in y0..y1 {
        for cx in x0..x1 {
            // The sprite pixels this canvas pixel covers.
            let sx0 = ((cx as f32 / k - rect.x) / sx_scale).floor() as i64;
            let sy0 = ((cy as f32 / k - rect.y) / sy_scale).floor() as i64;
            let reach_x = per_pixel_x.ceil() as i64;
            let reach_y = per_pixel_y.ceil() as i64;
            let mut covered = false;
            let mut inside = false;
            'scan: for sy in sy0..=sy0 + reach_y {
                for sx in sx0..=sx0 + reach_x {
                    if sx < 0 || sy < 0 || sx >= sprite.width as i64 || sy >= sprite.height as i64 {
                        continue;
                    }
                    inside = true;
                    if sprite.alpha_at(sx as u32, sy as u32) > glyph {
                        covered = true;
                        break 'scan;
                    }
                }
            }
            if covered || (text.background.is_some() && !inside) {
                continue;
            }
            let at = (cy * canvas.width + cx) as usize;
            let chroma = ((cy / 2) * (canvas.width / 2) + cx / 2) as usize;
            out.push(yuv_luminance(
                canvas.planes[0][at],
                canvas.planes[1][chroma],
                canvas.planes[2][chroma],
            ));
        }
    }
    (out.len() >= 12).then_some(out)
}
