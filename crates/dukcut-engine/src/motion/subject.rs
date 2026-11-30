//! Where the subject of a stretch of footage is, without a model.
//!
//! About eight times a second ([`RATE`]) a frame is made small (at most
//! [`SUBJECT_WIDTH`] wide) and three maps of what stands out are made of
//! it, each a vote:
//!
//! - **motion**: what changed since the frame before, once the camera's
//!   own motion between the two (found as `stabilize` finds it) is taken
//!   out. A person talking moves; the wall behind them does not. The
//!   strongest vote, and the only one that knows what is alive.
//! - **skin**: how near each pixel's colour is to skin, in the working
//!   YUV space. Cheap and often right, but biased: it misses skin under
//!   coloured light, and finds wood, sand and beige walls. One vote among
//!   three, never on its own.
//! - **contrast**: how much each place differs from its surroundings in
//!   brightness and colour; a weak vote that finds a lone object on a
//!   plain background.
//!
//! The maps are averaged over about a second of the shot (a subject
//! stays; noise does not), as far before as after so that the average
//! does not lag, never across a cut of the picture, and summed.
//! The subject is the place around the strongest point, its box what is
//! at least half as strong around it; a second place as strong and far
//! from it is a second subject. How much of the whole sum is in that box,
//! and how strong it is, give the confidence. Cuts are found from the
//! brightness of every frame, as `dukcut analyze` finds them.
//!
//! What it does not know: faces, who is speaking, what a screen recording
//! is about (it follows what changes on the screen, a cursor or a page
//! scrolling). It is kept in `.dukcut/analysis` beside the file.

use std::path::Path;

use anyhow::{Context, Result};
use dukcut_media::{VideoFrame, VideoReader};
use dukcut_render::flow::{Motion, Plane};
use serde::{Deserialize, Serialize};

use super::C;
use super::camera::between;
use crate::analyze::{BINS, analysis_folder, changes, file_key, histogram, keep};
use dukcut_core::Time;

/// The widest a frame is looked at for its subject, in pixels.
pub const SUBJECT_WIDTH: u32 = 128;
/// Frames looked at a second.
pub const RATE: f64 = 8.0;
/// How different the brightness of consecutive frames must be to be a cut,
/// as `dukcut analyze` takes it by default.
const SCENE_THRESHOLD: f64 = 0.3;
/// The maps are averaged over this many seconds each side.
const PERSIST: f64 = 0.6;
/// What each map counts for.
const WEIGHTS: [f32; 3] = [0.55, 0.25, 0.2];
/// Changes whenever the same footage would give other subjects.
const SUBJECT_VERSION: u32 = 1;
/// Absorbs timestamp rounding when comparing frame times.
const TOLERANCE: Time = Time(1000);

/// The subject of one frame looked at, in source pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Seen {
    /// When the frame starts in the file, in flicks.
    pub time: i64,
    /// The middle of the subject (weighted by how much it stands out).
    pub centre: [f64; 2],
    /// Its box, `[left, top, right, bottom]`.
    pub area: [f64; 4],
    /// From 0 (nothing stands out) to 1.
    pub confidence: f64,
    /// The middle of a second subject as strong and far from the first.
    pub other: Option<[f64; 2]>,
}

/// What is kept of a stretch of a file: its subjects and its cuts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub seen: Vec<Seen>,
    /// Where each new shot starts, in flicks of the file.
    pub cuts: Vec<i64>,
}

/// A frame made small: its three planes at the same size.
struct Small {
    width: usize,
    height: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

/// The frame's planes, each pixel the mean of a grid of the luma pixels
/// of its `factor`×`factor` block (every `factor / 2`th each way, which is
/// plenty to say what stands out), the chroma at the same places.
fn small(frame: &VideoFrame, factor: usize) -> Small {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let (w, h) = (width / factor, height / factor);
    let step = (factor / 2).max(1);
    let mean = |plane: usize, scale: usize| -> Vec<u8> {
        let stride = frame.stride(plane);
        let data = frame.data(plane);
        let at: Vec<usize> = (0..factor).step_by(step).map(|o| o / scale).collect();
        let count = (at.len() * at.len()) as u32;
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            let rows: Vec<&[u8]> = at
                .iter()
                .map(|&o| &data[(y * factor / scale + o) * stride..])
                .collect();
            for x in 0..w {
                let left = x * factor / scale;
                let mut sum = 0u32;
                for row in &rows {
                    for &o in &at {
                        sum += row[left + o] as u32;
                    }
                }
                out.push(((sum + count / 2) / count) as u8);
            }
        }
        out
    };
    Small {
        width: w,
        height: h,
        y: mean(0, 1),
        u: mean(1, 2),
        v: mean(2, 2),
    }
}

/// A map of how much each place stands out, at the small size.
type Map = Vec<f32>;

/// `map` averaged over a square `radius` pixels each way (fewer at the
/// edges).
fn blurred(map: &[f32], width: usize, height: usize, radius: usize) -> Map {
    // Along each row, from running sums.
    let mut rows = vec![0.0f32; map.len()];
    let mut prefix = vec![0.0f32; width + 1];
    for (row, out) in map.chunks_exact(width).zip(rows.chunks_exact_mut(width)) {
        for (x, &v) in row.iter().enumerate() {
            prefix[x + 1] = prefix[x] + v;
        }
        for (x, slot) in out.iter_mut().enumerate() {
            let (a, b) = (x.saturating_sub(radius), (x + radius + 1).min(width));
            *slot = (prefix[b] - prefix[a]) / (b - a) as f32;
        }
    }
    // Down the columns, a whole row at a time.
    let mut out = vec![0.0f32; map.len()];
    let mut sum = vec![0.0f32; width];
    let (mut a, mut b) = (0usize, 0usize);
    for y in 0..height {
        let (first, last) = (y.saturating_sub(radius), (y + radius + 1).min(height));
        while b < last {
            for (s, v) in sum.iter_mut().zip(&rows[b * width..(b + 1) * width]) {
                *s += v;
            }
            b += 1;
        }
        while a < first {
            for (s, v) in sum.iter_mut().zip(&rows[a * width..(a + 1) * width]) {
                *s -= v;
            }
            a += 1;
        }
        let count = (b - a) as f32;
        for (o, s) in out[y * width..(y + 1) * width].iter_mut().zip(&sum) {
            *o = s / count;
        }
    }
    out
}

/// The value below which `share` of `map` lies.
fn quantile(map: &[f32], share: f64) -> f32 {
    let mut values = map.to_vec();
    let at = ((values.len() - 1) as f64 * share) as usize;
    *values.select_nth_unstable_by(at, f32::total_cmp).1
}

/// What moved between `before` and `now` once the camera's motion
/// `camera` (in source pixels about the picture's centre, `factor` of
/// them a small pixel) is taken out; noise taken off.
fn motion(before: &Small, now: &Small, camera: super::camera::Similar, factor: f64) -> Map {
    let (w, h) = (now.width, now.height);
    let back = camera.inverse();
    let half = C(w as f64 * factor / 2.0, h as f64 * factor / 2.0);
    let sample = |plane: &[u8], x: f64, y: f64| -> Option<f32> {
        if x < 0.0 || y < 0.0 || x > (w - 1) as f64 || y > (h - 1) as f64 {
            return None;
        }
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let at = |x: usize, y: usize| plane[y * w + x] as f32;
        let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
        let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
        Some(top * (1.0 - fy) + bottom * fy)
    };
    let mut map = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let p = C((x as f64 + 0.5) * factor, (y as f64 + 0.5) * factor).sub(half);
            let q = back.apply(p).add(half);
            let (sx, sy) = (q.0 / factor - 0.5, q.1 / factor - 0.5);
            let i = y * w + x;
            let luma = sample(&before.y, sx, sy).map(|v| (v - now.y[i] as f32).abs());
            let chroma = sample(&before.u, sx, sy)
                .zip(sample(&before.v, sx, sy))
                .map(|(u, v)| (u - now.u[i] as f32).abs() + (v - now.v[i] as f32).abs());
            map[i] = luma.unwrap_or(0.0) + chroma.unwrap_or(0.0);
        }
    }
    let map = blurred(&map, w, h, 1);
    let floor = quantile(&map, 0.5) + 3.0;
    map.into_iter().map(|v| (v - floor).max(0.0)).collect()
}

/// How near each pixel's colour is to skin, 0 to 1: a broad patch of the
/// chroma plane around where skin of every tone falls in BT.709, widened
/// towards red for warm or pink light. Dark and blown-out pixels are not.
fn skin(frame: &Small) -> Map {
    (0..frame.y.len())
        .map(|i| {
            let (y, u, v) = (frame.y[i] as f32, frame.u[i] as f32, frame.v[i] as f32);
            if !(45.0..=230.0).contains(&y) {
                return 0.0;
            }
            let (du, dv) = ((u - 118.0) / 14.0, (v - 156.0) / 13.0);
            (-0.5 * (du * du + dv * dv)).exp()
        })
        .collect()
}

/// How much each place differs from its surroundings, in brightness and
/// colour.
fn contrast(frame: &Small) -> Map {
    let (w, h) = (frame.width, frame.height);
    let float = |plane: &[u8]| plane.iter().map(|&v| v as f32).collect::<Vec<f32>>();
    let wide = (h / 6).max(2);
    let mut map = vec![0.0f32; w * h];
    for (plane, weight) in [(&frame.y, 1.0f32), (&frame.u, 1.5), (&frame.v, 1.5)] {
        let values = float(plane);
        let near = blurred(&values, w, h, 1);
        let far = blurred(&values, w, h, wide);
        for i in 0..map.len() {
            map[i] += weight * (near[i] - far[i]).abs();
        }
    }
    blurred(&map, w, h, 1)
}

/// One frame's maps, each brought to about 0 to 1, and how much each says.
struct Votes {
    maps: [Map; 3],
}

impl Votes {
    fn of(before: Option<(&Small, super::camera::Similar)>, now: &Small, factor: f64) -> Votes {
        let (w, h) = (now.width, now.height);
        let moved = match before {
            Some((before, camera)) => motion(before, now, camera, factor),
            None => vec![0.0; w * h],
        };
        // Scaled by a strength they must reach to count in full: faint
        // motion and faint contrast say little.
        let scaled = |map: Map, least: f32| {
            let top = quantile(&map, 0.995).max(least);
            map.into_iter().map(|v| (v / top).min(1.0)).collect::<Map>()
        };
        Votes {
            maps: [
                scaled(moved, 24.0),
                blurred(&skin(now), w, h, 1),
                scaled(contrast(now), 40.0),
            ],
        }
    }
}

/// The subject on a map of how much each place stands out.
fn found(map: &[f32], width: usize, height: usize, factor: f64) -> Seen {
    let middle = [width as f64 * factor / 2.0, height as f64 * factor / 2.0];
    let nothing = Seen {
        time: 0,
        centre: middle,
        area: [middle[0], middle[1], middle[0], middle[1]],
        confidence: 0.0,
        other: None,
    };
    let total: f64 = map.iter().map(|&v| v as f64).sum();
    let (peak_at, peak) =
        map.iter().copied().enumerate().fold(
            (0, 0.0f32),
            |best, (i, v)| if v > best.1 { (i, v) } else { best },
        );
    if peak < 0.05 || total <= 0.0 {
        return nothing;
    }
    let region = |start: usize, taken: &[bool]| -> Vec<usize> {
        let level = map[start] * 0.5;
        let mut inside = vec![false; map.len()];
        let mut stack = vec![start];
        let mut cells = Vec::new();
        inside[start] = true;
        while let Some(i) = stack.pop() {
            cells.push(i);
            let (x, y) = (i % width, i / width);
            let mut next = Vec::with_capacity(4);
            if x > 0 {
                next.push(i - 1);
            }
            if x + 1 < width {
                next.push(i + 1);
            }
            if y > 0 {
                next.push(i - width);
            }
            if y + 1 < height {
                next.push(i + width);
            }
            for j in next {
                if !inside[j] && !taken[j] && map[j] >= level {
                    inside[j] = true;
                    stack.push(j);
                }
            }
        }
        cells
    };
    let summary = |cells: &[usize]| {
        let (mut sx, mut sy, mut mass) = (0.0, 0.0, 0.0);
        let mut area = [f64::MAX, f64::MAX, 0.0f64, 0.0f64];
        for &i in cells {
            let (x, y) = ((i % width) as f64, (i / width) as f64);
            let m = map[i] as f64;
            sx += x * m;
            sy += y * m;
            mass += m;
            area = [
                area[0].min(x),
                area[1].min(y),
                area[2].max(x + 1.0),
                area[3].max(y + 1.0),
            ];
        }
        ([sx / mass, sy / mass], area, mass)
    };
    let first = region(peak_at, &vec![false; map.len()]);
    let (centre, area, _) = summary(&first);
    // How much of all that stands out is in and around the box, against
    // how much of the picture that is.
    let grow = |area: [f64; 4]| {
        let (gx, gy) = (
            (area[2] - area[0]) * 0.25 + 1.0,
            (area[3] - area[1]) * 0.25 + 1.0,
        );
        [
            (area[0] - gx).max(0.0),
            (area[1] - gy).max(0.0),
            (area[2] + gx).min(width as f64),
            (area[3] + gy).min(height as f64),
        ]
    };
    let around = grow(area);
    let (mut held, mut taken) = (0.0, vec![false; map.len()]);
    for y in around[1] as usize..around[3] as usize {
        for x in around[0] as usize..around[2] as usize {
            held += map[y * width + x] as f64;
            taken[y * width + x] = true;
        }
    }
    let share = (around[2] - around[0]) * (around[3] - around[1]) / (width * height) as f64;
    let held = held / total;
    let concentration = ((held - share) / (1.0 - share).max(1e-6)).clamp(0.0, 1.0);
    let strength = (peak as f64 / 0.3).min(1.0);
    let confidence = ((2.0 * concentration).min(1.0) * strength).clamp(0.0, 1.0);
    // A second place as strong, away from the first.
    let rest =
        map.iter()
            .enumerate()
            .filter(|(i, _)| !taken[*i])
            .fold(
                (0, 0.0f32),
                |best, (i, &v)| if v > best.1 { (i, v) } else { best },
            );
    let other = (rest.1 >= peak * 0.7)
        .then(|| summary(&region(rest.0, &taken)).0)
        .filter(|second| (second[0] - centre[0]).abs() > width as f64 * 0.3);
    let to_source = |v: f64| (v + 0.5) * factor;
    Seen {
        time: 0,
        centre: centre.map(to_source),
        area: area.map(|v| v * factor),
        confidence: (confidence * 1000.0).round() / 1000.0,
        other: other.map(|o| o.map(to_source)),
    }
}

/// The subjects of the file at `path` from `from` to `to` (times in it),
/// kept in `.dukcut/analysis`, and whether they were kept from before.
pub(crate) fn subjects(path: &Path, from: Time, to: Time) -> Result<(Kept, bool)> {
    let key = file_key(
        path,
        &format!(
            "subject {SUBJECT_VERSION} {} {} {SUBJECT_WIDTH} {RATE}",
            from.0, to.0
        ),
    )?;
    let folder = analysis_folder(path);
    let entry = folder.join(format!("{key}.json"));
    if let Ok(text) = std::fs::read_to_string(&entry)
        && let Ok(kept) = serde_json::from_str::<Kept>(&text)
    {
        return Ok((kept, true));
    }
    let kept = look(path, from, to)?;
    keep(&folder, &entry, &serde_json::to_string(&kept)?);
    Ok((kept, false))
}

/// [`subjects`], found.
fn look(path: &Path, from: Time, to: Time) -> Result<Kept> {
    let mut reader =
        VideoReader::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut times: Vec<Time> = Vec::new();
    let mut histograms: Vec<[f64; BINS]> = Vec::new();
    // The frames looked at: when, small, and their maps.
    let mut looked: Vec<(Time, usize)> = Vec::new();
    let mut votes: Vec<Votes> = Vec::new();
    let mut last: Option<Small> = None;
    let mut flow = Motion::default();
    let step = Time::from_secs_f64(1.0 / RATE);
    let mut next = Time(i64::MIN);
    let mut factor = 1usize;
    let mut size = (0u32, 0u32);
    let mut take = |time: Time, frame: &VideoFrame, times: &mut Vec<Time>| {
        if times.is_empty() {
            size = (frame.width(), frame.height());
            factor = (frame.width().div_ceil(SUBJECT_WIDTH)).max(1) as usize;
        }
        times.push(time);
        histograms.push(histogram(frame));
        if time + TOLERANCE < next {
            return;
        }
        next = time + step;
        let now = small(frame, factor);
        let f = factor as f64;
        let before = last.as_ref().and_then(|before| {
            let plane = |s: &Small| Plane {
                width: s.width,
                height: s.height,
                data: s.y.clone(),
            };
            between(&mut flow, &plane(before), &plane(&now), f, size).map(|camera| (before, camera))
        });
        votes.push(Votes::of(before, &now, f));
        looked.push((time, times.len() - 1));
        last = Some(now);
    };
    {
        let around = reader.frames_around(from)?;
        let (at, frame) = (around.at, around.frame);
        take(at, frame, &mut times);
    }
    while let Some((time, frame)) = reader.next_frame()? {
        if time > to + TOLERANCE {
            break;
        }
        take(time, frame, &mut times);
    }
    let cuts: Vec<Time> = changes(&times, &histograms, SCENE_THRESHOLD)
        .into_iter()
        .map(|scene| Time::from_secs_f64(scene.time))
        .collect();
    let cut_index: Vec<usize> = cuts
        .iter()
        .map(|cut| times.partition_point(|&t| t + TOLERANCE < *cut))
        .collect();
    // The shot each frame looked at is in, and whether a cut came since the
    // one before (its motion then says nothing).
    let shot_of = |frame: usize| cut_index.partition_point(|&c| c <= frame);
    let shots: Vec<usize> = looked.iter().map(|&(_, frame)| shot_of(frame)).collect();
    for i in 1..votes.len() {
        if shots[i] != shots[i - 1] {
            votes[i].maps[0].iter_mut().for_each(|v| *v = 0.0);
        }
    }
    let (w, h) = match &last {
        Some(small) => (small.width, small.height),
        None => return Ok(Kept::default()),
    };
    let reach = (PERSIST * RATE).round() as usize;
    let mut seen = Vec::with_capacity(votes.len());
    // The sum of each map over the frames around, kept as the window slides.
    let mut sums = [
        vec![0.0f32; w * h],
        vec![0.0f32; w * h],
        vec![0.0f32; w * h],
    ];
    let (mut a, mut b) = (0usize, 0usize);
    let add = |sums: &mut [Vec<f32>; 3], vote: &Votes, sign: f32| {
        for (sum, map) in sums.iter_mut().zip(&vote.maps) {
            for (s, v) in sum.iter_mut().zip(map) {
                *s += sign * v;
            }
        }
    };
    let pull: Vec<f32> = (0..w * h)
        .map(|i| {
            let dx = ((i % w) as f32 + 0.5) / w as f32 - 0.5;
            let dy = ((i / w) as f32 + 0.5) / h as f32 - 0.5;
            (0.8 + 0.2 * (-(dx * dx + dy * dy) / (2.0 * 0.3 * 0.3)).exp()) * (0.95 - 0.3 * dy)
        })
        .collect();
    for i in 0..votes.len() {
        // The window: within `reach` of `i`, in its shot, as far each
        // way, so that it never lags behind a subject that moves.
        let mut first = i.saturating_sub(reach);
        while shots[first] != shots[i] {
            first += 1;
        }
        let mut last = (i + reach + 1).min(votes.len());
        while shots[last - 1] != shots[i] {
            last -= 1;
        }
        let side = (i - first).min(last - 1 - i);
        let (first, last) = (i - side, i + side + 1);
        if first >= b || last <= a {
            sums.iter_mut().for_each(|sum| sum.fill(0.0));
            (a, b) = (first, first);
        }
        while a < first {
            add(&mut sums, &votes[a], -1.0);
            a += 1;
        }
        while b < last {
            add(&mut sums, &votes[b], 1.0);
            b += 1;
        }
        let count = (b - a) as f32;
        let mut sum = vec![0.0f32; w * h];
        for (kind, weight) in WEIGHTS.iter().enumerate() {
            // A map that is about the same everywhere (a skin-coloured
            // wall, texture all over) says nothing of where the subject is.
            let floor = quantile(&sums[kind], 0.5);
            for (s, m) in sum.iter_mut().zip(&sums[kind]) {
                *s += weight * ((m - floor) / count).max(0.0);
            }
        }
        // A light pull to the middle, where subjects mostly are, and up,
        // where the face of someone framed from the chest up is: a hand
        // waving below it moves as much.
        for (s, p) in sum.iter_mut().zip(&pull) {
            *s *= p;
        }
        let sum = blurred(&sum, w, h, 1);
        let mut one = found(&sum, w, h, factor as f64);
        one.time = looked[i].0.0;
        seen.push(one);
    }
    Ok(Kept {
        seen,
        cuts: cuts.iter().map(|cut| cut.0).collect(),
    })
}
