//! How the picture of a clip's footage moves: a point followed through it
//! (`dukcut track`, the `follow` edit) and the shake of its camera (the
//! `stabilize` edit).
//!
//! Both work on the luma of the source frames the clip shows, made small
//! ([`TRACK_WIDTH`], [`CAMERA_WIDTH`]), in source frames: an output frame
//! takes what was found for the source frame on screen at its time
//! ([`Clip::source_time`]), so `in`, `speed`, ramps, reversed and looped
//! clips map as they play. Pictures arrive upright (a display matrix is
//! applied by the reader) and each at its own time, so a variable frame
//! rate needs nothing more. What is found is kept in `.dukcut/analysis`
//! beside the file, keyed by the file and the stretch of it, so asking
//! again is instant. Nothing here takes part in rendering: the edits write
//! what is found as ordinary keyframes.

mod camera;
mod patch;
pub mod reframe;
mod subject;

pub use reframe::{Limits, Look, Planning, planning, reframe};
pub use subject::{RATE, SUBJECT_WIDTH};

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use dukcut_core::motion::{Lost, Steady, SteadyRequest, Track, TrackRequest, TrackSample};
use dukcut_core::project::Fit;
use dukcut_core::{Clip, FrameRate, Project, Time, Timeline};
use dukcut_media::{VideoFrame, VideoReader};
use dukcut_render::flow::Plane;
use serde::{Deserialize, Serialize};

use crate::analyze::{analysis_folder, file_key, keep};
use crate::compose::crop_rect;

/// The widest a frame is followed at, in pixels: a 1080p picture is
/// matched at a third of its size.
pub const TRACK_WIDTH: u32 = 640;
/// The widest a frame is looked at for the camera's motion.
pub const CAMERA_WIDTH: u32 = 320;
/// Absorbs timestamp rounding when comparing frame times, as the decoder
/// does.
const TOLERANCE: Time = Time(1000);

/// The luma of a stretch of a video's frames, made `factor` times smaller.
pub(crate) struct Shots {
    pub times: Vec<Time>,
    pub planes: Vec<Plane>,
    pub factor: u32,
}

/// The frame of `times` on screen at `time`: the last one that starts by it.
fn shown(times: &[Time], time: Time) -> usize {
    times
        .partition_point(|&at| at <= time + TOLERANCE)
        .saturating_sub(1)
}

/// The factor a picture `width` wide is made smaller by to be at most
/// `widest` wide.
fn factor_for(width: u32, widest: u32) -> u32 {
    width.div_ceil(widest).max(1)
}

/// The frames of the video at `path` shown from `from` to `to`, made at
/// most `widest` wide.
fn load(path: &Path, from: Time, to: Time, widest: u32) -> Result<Shots> {
    let mut reader =
        VideoReader::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    let around = reader.frames_around(from)?;
    let factor = factor_for(around.frame.width(), widest);
    let mut shots = Shots {
        times: vec![around.at],
        planes: vec![reduce(around.frame, factor as usize)],
        factor,
    };
    while let Some((time, frame)) = reader.next_frame()? {
        if time > to + TOLERANCE {
            break;
        }
        shots.times.push(time);
        shots.planes.push(reduce(frame, factor as usize));
    }
    Ok(shots)
}

/// A frame's luma, each pixel the mean of `factor`×`factor`; a last row or
/// column that does not make a whole one is left out.
fn reduce(frame: &VideoFrame, factor: usize) -> Plane {
    let (width, height, stride) = (
        frame.width() as usize,
        frame.height() as usize,
        frame.stride(0),
    );
    let luma = frame.data(0);
    let (w, h) = (width / factor, height / factor);
    let mut data = Vec::with_capacity(w * h);
    let area = (factor * factor) as u32;
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for row in luma[y * factor * stride..].chunks(stride).take(factor) {
                sum += row[x * factor..][..factor]
                    .iter()
                    .map(|&v| v as u32)
                    .sum::<u32>();
            }
            data.push(((sum + area / 2) / area) as u8);
        }
    }
    Plane {
        width: w,
        height: h,
        data,
    }
}

/// The footage clip `id` of the timeline and the file it plays.
fn footage<'t>(timeline: &'t Timeline, id: &str) -> Result<&'t Clip> {
    let clip = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == id)
        .ok_or_else(|| {
            anyhow!("no clip named {id:?} on the project's own timeline (clips inside compositions cannot be followed)")
        })?;
    match clip.media() {
        Some(media) if media.picture.is_some() && !media.still => Ok(clip),
        Some(media) if media.still => {
            bail!("clip {id} shows a still picture: nothing moves in it to follow or steady")
        }
        _ => bail!(
            "clip {id} plays no video footage: only a clip of a video file can be followed or stabilized"
        ),
    }
}

fn resolved(project: &Project, path: &Path) -> Result<Timeline> {
    crate::resolve(project, path).map_err(|issues| {
        let first = issues.first().map_or(String::new(), |issue| {
            format!(": {} ({})", issue.message, issue.code)
        });
        anyhow!("the project is not valid{first}; run `dukcut validate`")
    })
}

/// A complex number: the points of a picture as `x + iy`, `y` down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct C(pub f64, pub f64);

impl C {
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn div(self, o: C) -> C {
        let n = o.0 * o.0 + o.1 * o.1;
        C(
            (self.0 * o.0 + self.1 * o.1) / n,
            (self.1 * o.0 - self.0 * o.1) / n,
        )
    }
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
    fn sub(self, o: C) -> C {
        C(self.0 - o.0, self.1 - o.1)
    }
    fn scaled(self, k: f64) -> C {
        C(self.0 * k, self.1 * k)
    }
    fn abs(self) -> f64 {
        self.0.hypot(self.1)
    }
    fn arg(self) -> f64 {
        self.1.atan2(self.0)
    }
    fn polar(length: f64, angle: f64) -> C {
        C(length * angle.cos(), length * angle.sin())
    }
}

/// How a clip puts its source picture on the canvas on one frame: a source
/// point `p` (in pixels, the top-left corner at 0) lands at
/// `centre + turn × (k·(p - origin))`, `k` per axis.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    /// Canvas pixels.
    pub centre: C,
    /// `scale` times the fit, per axis.
    pub k: (f64, f64),
    /// The turn, as a unit complex number.
    pub turn: C,
    pub angle: f64,
    pub scale: f64,
    /// The middle of the picture shown (after `crop`), in source pixels.
    pub origin: C,
    /// The size of the picture shown.
    pub size: (f64, f64),
    /// The fit alone, per axis.
    pub fit: (f64, f64),
}

impl Placed {
    /// Where the clip puts its picture at `frame`: with its `shake`
    /// (`jolted`), or only as its own `position`, `scale` and `rotation`.
    pub fn of(clip: &Clip, frame: i64, timeline: &Timeline, jolted: bool) -> Placed {
        let canvas = (timeline.width, timeline.height);
        let local = clip.local_seconds(frame, timeline.fps);
        let (scale, position, anchor, rotation) = match jolted {
            true => {
                let pose = clip.pose_at(local, canvas);
                (pose.scale, pose.position, pose.anchor, pose.rotation)
            }
            false => (
                clip.scale
                    .at(local)
                    .map_or([1.0, 1.0], dukcut_core::Scale::xy),
                clip.position.at(local).unwrap_or([0.0, 0.0]),
                clip.anchor.at(local).unwrap_or([0.0, 0.0]),
                clip.rotation.at(local).unwrap_or(0.0),
            ),
        };
        let (sw, sh) = clip
            .media()
            .and_then(|media| media.picture)
            .expect("footage has a picture");
        let crop = clip.crop.as_ref().and_then(|crop| crop.at(local));
        let (x0, y0, cw, ch) = crop_rect(crop, sw, sh);
        let (cw, ch) = (cw as f64, ch as f64);
        let (w, h) = (canvas.0 as f64, canvas.1 as f64);
        let fit = match clip.fit {
            Fit::Contain => {
                let k = (w / cw).min(h / ch);
                (k, k)
            }
            Fit::Cover => {
                let k = (w / cw).max(h / ch);
                (k, k)
            }
            Fit::Stretch => (w / cw, h / ch),
        };
        let angle = rotation.to_radians();
        let (mut cx, mut cy) = ((1.0 + position[0]) * w / 2.0, (1.0 + position[1]) * h / 2.0);
        if anchor[0] != 0.0 || anchor[1] != 0.0 {
            let px = anchor[0] * cw * fit.0 / 2.0;
            let py = anchor[1] * ch * fit.1 / 2.0;
            let dx = -px * scale[0];
            let dy = -py * scale[1];
            let (cos, sin) = (angle.cos(), angle.sin());
            cx += px + dx * cos - dy * sin;
            cy += py + dx * sin + dy * cos;
        }
        Placed {
            centre: C(cx, cy),
            k: (scale[0] * fit.0, scale[1] * fit.1),
            turn: C::polar(1.0, angle),
            angle,
            scale: scale[0],
            origin: C(x0 as f64 + cw / 2.0, y0 as f64 + ch / 2.0),
            size: (cw, ch),
            fit,
        }
    }

    pub fn to_canvas(self, p: C) -> C {
        let d = p.sub(self.origin);
        self.centre
            .add(self.turn.mul(C(d.0 * self.k.0, d.1 * self.k.1)))
    }

    pub fn to_source(self, q: C) -> C {
        let d = q.sub(self.centre).div(self.turn);
        C(d.0 / self.k.0, d.1 / self.k.1).add(self.origin)
    }
}

/// Canvas pixels as `position` units.
fn units(q: C, timeline: &Timeline) -> [f64; 2] {
    [
        2.0 * q.0 / timeline.width as f64 - 1.0,
        2.0 * q.1 / timeline.height as f64 - 1.0,
    ]
}

fn frame_of(seconds: f64, fps: FrameRate) -> i64 {
    Time::from_secs_f64(seconds).round_to_frame(fps)
}

/// Changes whenever [`track`] would follow the same point differently.
const TRACK_VERSION: u32 = 1;

/// What is kept of a track: where the point is on each source frame of the
/// stretch, from its first, and why it was lost on either side.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// When each source frame of the stretch starts, in flicks.
    times: Vec<i64>,
    factor: u32,
    found: Vec<Option<([f64; 2], f64)>>,
    /// Why it was lost before the start, and after the end.
    lost: [Option<String>; 2],
}

/// Follows `request.point` of the footage of `request.clip` in the project
/// at `path` (its timeline as `project` has it).
pub fn track(project: &Project, path: &Path, request: &TrackRequest) -> Result<Track> {
    let timeline = resolved(project, path)?;
    let clip = footage(&timeline, &request.clip)?;
    let media = clip.media().expect("footage");
    let fps = timeline.fps;
    let at = frame_of(request.at, fps);
    if at < clip.start_frame || at >= clip.end_frame {
        bail!(
            "clip {} does not play at {:.3}: it plays from {:.3} to {:.3}",
            clip.id,
            request.at,
            fps.frame_time(clip.start_frame).as_secs_f64(),
            fps.frame_time(clip.end_frame).as_secs_f64()
        );
    }
    let (first, last) = match request.range {
        Some((a, b)) => (
            frame_of(a, fps).max(clip.start_frame),
            frame_of(b, fps).min(clip.end_frame),
        ),
        None => (clip.start_frame, clip.end_frame),
    };
    if last <= first {
        bail!("clip {} does not play in the range asked", clip.id);
    }
    // Every frame from `at` out to the range, and the source frames they show.
    let (lo, hi) = (first.min(at), last.max(at + 1));
    let times: Vec<Time> = (lo..hi).map(|f| clip.source_time(f, fps)).collect();
    let from = *times.iter().min().expect("a frame");
    let to = *times.iter().max().expect("a frame");
    let placed = Placed::of(clip, at, &timeline, true);
    let q = C(
        (1.0 + request.point[0]) * timeline.width as f64 / 2.0,
        (1.0 + request.point[1]) * timeline.height as f64 / 2.0,
    );
    let p = placed.to_source(q);
    let (sw, sh) = media.picture.expect("footage");
    if !(0.0..sw as f64).contains(&p.0) || !(0.0..sh as f64).contains(&p.1) {
        bail!(
            "the point [{}, {}] is not on clip {}'s picture at {:.3}",
            request.point[0],
            request.point[1],
            clip.id,
            request.at
        );
    }
    let at_time = clip.source_time(at, fps);
    let factor = factor_for(sw, TRACK_WIDTH);
    let radius = ((request.size * sh as f64 / factor as f64) / 2.0)
        .round()
        .max(4.0) as usize;
    let key = file_key(
        &media.path,
        &format!(
            "track {TRACK_VERSION} {} {} {} {:.3} {:.3} {radius} {factor}",
            from.0, to.0, at_time.0, p.0, p.1
        ),
    )?;
    let folder = analysis_folder(&media.path);
    let entry = folder.join(format!("{key}.json"));
    let (kept, cached) = match std::fs::read_to_string(&entry)
        .ok()
        .and_then(|text| serde_json::from_str::<Kept>(&text).ok())
    {
        Some(kept) => (kept, true),
        None => {
            // The patch is judged on its own frame before the stretch is read.
            let mut reader = VideoReader::open(&media.path)
                .with_context(|| format!("cannot read {}", media.path.display()))?;
            let first = reduce(reader.frame_at(at_time)?, factor as usize);
            drop(reader);
            let f = factor as f64;
            patch::check(&first, [p.0 / f - 0.5, p.1 / f - 0.5], radius)?;
            let shots = load(&media.path, from, to, TRACK_WIDTH)?;
            let start = shown(&shots.times, at_time);
            let f = shots.factor as f64;
            let point = [p.0 / f - 0.5, p.1 / f - 0.5];
            let found = patch::follow(&shots.planes, start, point, radius)?;
            let kept = Kept {
                times: shots.times.iter().map(|time| time.0).collect(),
                factor: shots.factor,
                found: found.found,
                lost: found.lost,
            };
            keep(&folder, &entry, &serde_json::to_string(&kept)?);
            (kept, false)
        }
    };
    let source_times: Vec<Time> = kept.times.iter().map(|&t| Time(t)).collect();
    let start = shown(&source_times, at_time);
    let f = kept.factor as f64;
    let sample = |frame: i64| -> Option<TrackSample> {
        let index = shown(&source_times, times[(frame - lo) as usize]);
        let (found, confidence) = kept.found[index]?;
        let source = C((found[0] + 0.5) * f, (found[1] + 0.5) * f);
        let canvas = Placed::of(clip, frame, &timeline, true).to_canvas(source);
        Some(TrackSample {
            frame,
            time: fps.frame_time(frame).as_secs_f64(),
            position: units(canvas, &timeline).map(round),
            source: [round(source.0), round(source.1)],
            confidence: (confidence * 1000.0).round() / 1000.0,
        })
    };
    let reason = |frame: i64| {
        let index = shown(&source_times, times[(frame - lo) as usize]);
        let side = usize::from(index > start);
        kept.lost[side]
            .clone()
            .unwrap_or_else(|| "it could not be followed".into())
    };
    let mut track = Track {
        cached,
        ..Track::default()
    };
    let mut before = Vec::new();
    for frame in (lo..at).rev() {
        match sample(frame) {
            Some(found) => before.push(found),
            None => {
                if frame >= first {
                    track.lost.push(Lost {
                        frame,
                        time: fps.frame_time(frame).as_secs_f64(),
                        direction: "backward".into(),
                        reason: reason(frame),
                    });
                }
                break;
            }
        }
    }
    before.reverse();
    track.samples = before;
    for frame in at..hi {
        match sample(frame) {
            Some(found) => track.samples.push(found),
            None => {
                if frame < last {
                    track.lost.push(Lost {
                        frame,
                        time: fps.frame_time(frame).as_secs_f64(),
                        direction: "forward".into(),
                        reason: reason(frame),
                    });
                }
                break;
            }
        }
    }
    track
        .samples
        .retain(|sample| sample.frame >= first && sample.frame < last);
    Ok(track)
}

fn round(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// Holds the footage of `request.clip` still (see [`camera`]).
pub fn steady(project: &Project, path: &Path, request: &SteadyRequest) -> Result<Steady> {
    let timeline = resolved(project, path)?;
    let clip = footage(&timeline, &request.clip)?;
    camera::steady(&timeline, clip, request)
}
