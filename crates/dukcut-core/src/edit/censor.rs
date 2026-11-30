//! `censor`: hides a region of the picture for a stretch, written as an
//! adjustment clip with a mask on a track above, which pixelates, blurs or
//! covers what the tracks beneath it show there.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::lookup::{fresh_id, lanes, locate};
use super::{EditError, clips, structure, tidy};
use crate::Time;
use crate::marker::{self, Span};
use crate::project::{Animated, Key, Mask, Project, TrackKind};

/// How `censor` hides its region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Hide {
    /// A mosaic of flat blocks (`effects.pixelate`).
    #[default]
    Pixelate,
    /// A heavy blur (`effects.blur`): weaker than a mosaic.
    Blur,
    /// Flat gray (`grade.contrast` 0): nothing of what is there is left.
    Cover,
}

/// What `censor` was asked for.
pub(super) struct Censor<'a> {
    pub clip: Option<&'a str>,
    pub range: Option<&'a Span>,
    pub region: &'a Mask,
    pub how: Hide,
    pub amount: Option<f64>,
    pub track: Option<&'a str>,
    pub id: Option<&'a str>,
}

/// Blocks across the region's shorter side that `censor` makes by default.
const BLOCKS: f64 = 8.0;

/// The region's shorter side over the blur radius `censor` uses by default.
const BLUR_SPAN: f64 = 4.0;

/// `censor`.
pub(super) fn censor(
    project: &mut Project,
    censor: &Censor,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let fps = project.output.fps;
    // The stretch, and the track beneath which what it hides must be.
    let (from, to, under) = match (censor.clip, censor.range) {
        (Some(id), None) => {
            let (scope, track, index) = locate(project, id)?;
            if scope.is_some() {
                return Err(EditError::new(format!(
                    "clip {id} is inside a composition: censor works on the project's own timeline"
                ))
                .hint("give the `range` where the composition plays its clip instead"));
            }
            let lane = &project.tracks[track];
            let clip = &lane.clips[index];
            // A transition is centred on its cut, so the clip shows half
            // of its own before its start and half of the next one's after
            // its end.
            let half =
                |t: Option<&crate::project::Transition>| t.map_or(0.0, |t| t.duration() / 2.0);
            let next = lane
                .clips
                .iter()
                .find(|next| (next.start - clip.end()).abs() < 1e-9)
                .and_then(|next| next.transition.as_ref());
            let (start, end) = (
                clip.start - half(clip.transition.as_ref()),
                clip.end() + half(next),
            );
            (start.max(0.0), end, Some(track))
        }
        (None, Some(range)) => {
            let (from, to) = marker::span_seconds(range, &marker::place(project, None))?;
            (from, to, None)
        }
        _ => {
            return Err(EditError::new("censor takes either `clip` or `range`")
                .hint("`clip` hides the region for as long as that clip shows; `range` for a stretch [start, end]"));
        }
    };
    // Out to whole frames, so that no frame of the stretch is left out.
    let frame = |seconds: f64, up: bool| {
        let time = Time::from_secs_f64(seconds);
        let mut index = time.frame_index(fps);
        if up && fps.frame_time(index) < time {
            index += 1;
        }
        tidy(fps.frame_time(index).as_secs_f64())
    };
    let (start, end) = (frame(from.max(0.0), false), frame(to, true));
    if end <= start {
        return Err(EditError::new(format!(
            "the range {from:.3}-{to:.3} is not at least a frame long"
        ))
        .hint("give the stretch to hide as [start, end], end after start"));
    }
    let region = outward(censor.region, (project.output.width, project.output.height))?;
    let side = shorter_side(censor.region, (project.output.width, project.output.height));
    let up = |v: f64| ((v * 1000.0).ceil() / 1000.0).min(0.5);
    let (grade, effects, what) = match censor.how {
        Hide::Pixelate => {
            let block = censor.amount.unwrap_or_else(|| up(side / BLOCKS));
            (
                json!({}),
                json!({"pixelate": block}),
                format!("pixelates it in blocks of {block}"),
            )
        }
        Hide::Blur => {
            let radius = censor.amount.unwrap_or_else(|| up(side / BLUR_SPAN));
            (
                json!({}),
                json!({"blur": radius}),
                format!("blurs it by {radius}"),
            )
        }
        Hide::Cover => {
            if censor.amount.is_some() {
                return Err(EditError::new(
                    "`amount` is for pixelate and blur; a cover hides all of the region",
                )
                .hint("leave out `amount`, or cover it with a shape clip of a color of your own"));
            }
            (
                json!({"contrast": 0}),
                json!({}),
                "covers it in flat gray".to_string(),
            )
        }
    };

    // The track it goes on: the one named, above what it hides, or a new
    // one on top.
    let track = match censor.track {
        Some(id) => {
            let Some(index) = project.tracks.iter().position(|track| track.id == id) else {
                let inside = lanes(project, &None).iter().all(|track| track.id != id)
                    && project.all_tracks().any(|track| track.id == id);
                return Err(match inside {
                    true => EditError::new(format!("track {id} is inside a composition"))
                        .hint("censor puts its clip on a track of the project's own timeline"),
                    false => super::lookup::unknown_track(project, id),
                });
            };
            if project.tracks[index].kind != TrackKind::Video {
                return Err(EditError::new(format!("track {id} is not a video track"))
                    .hint("leave out `track` to put the censor on a new track on top"));
            }
            if under.is_some_and(|under| under >= index) {
                return Err(EditError::new(format!(
                    "track {id} is not above the track of clip {}: an adjustment clip changes only the tracks beneath it",
                    censor.clip.unwrap_or_default()
                ))
                .hint("name a track above it, or leave out `track` for a new one on top"));
            }
            id.to_string()
        }
        None => {
            let id = (1..)
                .map(|n| match n {
                    1 => "censor".to_string(),
                    n => format!("censor{n}"),
                })
                .find(|id| project.all_tracks().all(|track| track.id != *id))
                .expect("some id is free");
            structure::add_track(project, &id, TrackKind::Video, None, None)?;
            notes.push(format!("censor: added track {id} on top"));
            id
        }
    };
    let id = match censor.id {
        Some(id) => id.to_string(),
        None if project.clips().all(|(_, clip)| clip.id != "censor") => "censor".into(),
        None => fresh_id(project, "censor"),
    };
    let clip = json!({
        "id": id,
        "adjustment": {},
        "start": start,
        "duration": tidy(end - start),
        "mask": region,
        "grade": grade,
        "effects": effects,
    });
    let clip = serde_json::from_value(clip)
        .map_err(|error| EditError::new(format!("the censor clip is not valid: {error}")))?;
    clips::add_clip(project, &track, &clip)?;
    notes.push(format!(
        "censor: added adjustment clip {id} on track {track}, {start:.3}-{end:.3}: it {what} in everything beneath it"
    ));
    Ok(())
}

/// The region's shorter side at its smallest, as a fraction of the canvas
/// height, on a `size` canvas.
pub(crate) fn shorter_side(region: &Mask, (width, height): (u32, u32)) -> f64 {
    let ratio = width as f64 / height as f64;
    region
        .size
        .values()
        .iter()
        .map(|[w, h]| (w * ratio).min(*h))
        .fold(f64::INFINITY, f64::min)
}

/// `region` with its soft edge moved outside it: a mask's feather is
/// centred on its edge, so the box grows by the feather, half each side,
/// and everything inside the region asked for is hidden in full.
fn outward(region: &Mask, (width, height): (u32, u32)) -> Result<Mask, EditError> {
    let Some(feather) = region.feather.fixed() else {
        return Err(
            EditError::new("the region's feather must be a number for censor")
                .hint("give one feather for the whole stretch; size and position can be animated"),
        );
    };
    let mut region = region.clone();
    if feather > 0.0 {
        let grow = |[w, h]: [f64; 2]| {
            [
                tidy(w + feather * height as f64 / width as f64),
                tidy(h + feather),
            ]
        };
        region.size = match &region.size {
            Animated::Fixed(size) => Animated::Fixed(grow(*size)),
            Animated::Keys(keys) => Animated::Keys(
                keys.iter()
                    .map(|key| Key {
                        v: grow(key.v),
                        ..key.clone()
                    })
                    .collect(),
            ),
        };
    }
    Ok(region)
}
