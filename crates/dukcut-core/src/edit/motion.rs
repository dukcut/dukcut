//! `follow` and `stabilize`: the motion of a clip's footage, found by the
//! engine, written as ordinary `position`, `scale` and `rotation` keys.

use schemars::JsonSchema;
use serde::Deserialize;

use super::lookup::{lanes, locate};
use super::punch::{fine, key_time};
use super::{Context, EditError};
use crate::marker::{self, Span};
use crate::motion::{SteadyRequest, TrackRequest, Zoom, thin};
use crate::project::{Animated, Clip, Ease, Key, Project, TrackKind};
use crate::{FrameRate, Time};

/// What `follow` moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FollowWhat {
    /// The clip's `position`.
    #[default]
    Position,
    /// The `position` of its `mask` (an adjustment clip's, whose picture
    /// is the canvas).
    Mask,
}

/// What `follow` was asked for.
pub(super) struct Follow<'a> {
    pub clip: &'a str,
    pub target: &'a str,
    pub at: f64,
    pub point: [f64; 2],
    pub offset: [f64; 2],
    pub property: FollowWhat,
    pub range: Option<&'a Span>,
    pub size: f64,
    pub tolerance: f64,
}

/// Where a clip is: on the project's own timeline, or the error.
pub(super) fn top_level<'p>(
    project: &'p Project,
    id: &str,
    op: &str,
) -> Result<&'p Clip, EditError> {
    let (scope, track, index) = locate(project, id)?;
    if scope.is_some() {
        return Err(EditError::new(format!(
            "clip {id} is inside a composition: {op} works on clips of the project's own timeline"
        ))
        .hint(format!(
            "{op} the clip that plays the composition, or the footage before grouping it"
        )));
    }
    let lane = &lanes(project, &scope)[track];
    if lane.kind == TrackKind::Audio {
        return Err(EditError::new(format!(
            "clip {id} is on the audio track {}: it shows no picture",
            lane.id
        )));
    }
    Ok(&lane.clips[index])
}

fn frame_of(seconds: f64, fps: FrameRate) -> i64 {
    Time::from_secs_f64(seconds).round_to_frame(fps)
}

/// `follow`.
pub(super) fn follow(
    project: &mut Project,
    context: &dyn Context,
    ask: &Follow,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let finite = |v: [f64; 2]| v.iter().all(|c| c.is_finite());
    if !finite(ask.point) || !ask.point.iter().all(|c| (-1.0..=1.0).contains(c)) {
        return Err(EditError::new(format!(
            "point is [{}, {}], must be on the canvas, each between -1 and 1",
            ask.point[0], ask.point[1]
        ))
        .hint("[0, 0] is the centre, [1, 1] the bottom-right corner, as for position"));
    }
    if !finite(ask.offset) {
        return Err(EditError::new(
            "offset must be two numbers, in position units",
        ));
    }
    if !(ask.size.is_finite() && (0.01..=0.5).contains(&ask.size)) {
        return Err(
            EditError::new(format!("size is {}, must be from 0.01 to 0.5", ask.size))
                .hint("the side of the patch followed, as a fraction of the footage's height; 0.08 by default"),
        );
    }
    if !(ask.tolerance.is_finite() && ask.tolerance > 0.0) {
        return Err(EditError::new(format!(
            "tolerance is {}, must be above 0 pixels",
            ask.tolerance
        )));
    }
    let fps = project.output.fps;
    let (width, height) = (project.output.width as f64, project.output.height as f64);
    let label = top_level(project, ask.clip, "follow")?.clone();
    top_level(project, ask.target, "follow")?;
    if ask.clip == ask.target {
        return Err(EditError::new("a clip cannot follow its own footage").hint(
            "`clip` is what moves (a text, a shape, an adjustment clip), `target` the footage",
        ));
    }
    if ask.property == FollowWhat::Mask {
        if label.mask.is_none() || label.adjustment.is_none() {
            return Err(EditError::new(format!(
                "clip {} is not an adjustment clip with a mask: `property: mask` moves the mask of an adjustment clip",
                label.id
            ))
            .hint("give it {\"adjustment\": {}, \"mask\": {...}} first, or follow with its position"));
        }
        let still = label
            .scale
            .fixed()
            .is_some_and(crate::project::Scale::is_one)
            && label.position == Animated::Fixed([0.0, 0.0])
            && label.rotation == Animated::Fixed(0.0);
        if !still {
            return Err(EditError::new(format!(
                "clip {} moves its own picture (scale, position or rotation), so its mask is not in canvas units",
                label.id
            ))
            .hint("set its scale, position and rotation back to their defaults to follow with its mask"));
        }
    }
    // The stretch: the clip that moves, cut to the range asked.
    let (mut from, mut to) = (label.start, label.end());
    if let Some(range) = ask.range {
        let (a, b) = marker::span_seconds(range, &marker::place(project, None))?;
        (from, to) = (from.max(a), to.min(b));
    }
    if frame_of(to, fps) <= frame_of(from, fps) {
        return Err(EditError::new(format!(
            "clip {} does not play in the range asked",
            label.id
        ))
        .hint("give a range the clip plays in"));
    }
    let track = context
        .track(
            project,
            &TrackRequest {
                clip: ask.target.to_string(),
                at: ask.at,
                point: ask.point,
                range: Some((from, to)),
                size: ask.size,
            },
        )
        .map_err(|message| {
            EditError::new(message).hint(
                "`dukcut track` shows where a point can be followed; pick a point on detail, at a time the footage shows it",
            )
        })?;
    if track.samples.is_empty() {
        return Err(EditError::new(format!(
            "the point could not be followed on any frame of clip {}",
            label.id
        )));
    }
    let times: Vec<f64> = track.samples.iter().map(|s| s.time).collect();
    let values: Vec<Vec<f64>> = track
        .samples
        .iter()
        .map(|s| vec![s.position[0] + ask.offset[0], s.position[1] + ask.offset[1]])
        .collect();
    let tolerance = [2.0 * ask.tolerance / width, 2.0 * ask.tolerance / height];
    let start = frame_of(label.start, fps);
    let keys: Vec<Key<[f64; 2]>> = thin(&times, &values, &tolerance)
        .into_iter()
        .map(|i| Key {
            t: key_time(fps, start, track.samples[i].frame),
            v: [fine(values[i][0]), fine(values[i][1])],
            ease: Ease::default(),
        })
        .collect();
    let count = keys.len();
    let animated = match count {
        1 => Animated::Fixed(keys[0].v),
        _ => Animated::Keys(keys),
    };
    let first = track.samples[0].time;
    let last = track.samples[track.samples.len() - 1].time;
    let (scope, t, index) = locate(project, ask.clip)?;
    let clip = &mut super::lookup::tracks_mut(project, scope.as_deref())?[t].clips[index];
    let (name, slot) = match ask.property {
        FollowWhat::Position => ("position", &mut clip.position),
        FollowWhat::Mask => (
            "mask position",
            &mut clip.mask.as_mut().expect("checked above").position,
        ),
    };
    let replaced = *slot != Animated::Fixed([0.0, 0.0]);
    *slot = animated;
    notes.push(format!(
        "follow: clip {} follows clip {} from {first:.3} to {last:.3}: {count} {name} key{}{}{}",
        ask.clip,
        ask.target,
        if count == 1 { "" } else { "s" },
        if replaced {
            ", in place of its earlier ones"
        } else {
            ""
        },
        if track.cached {
            " (the track was kept from before)"
        } else {
            ""
        },
    ));
    for lost in &track.lost {
        notes.push(format!(
            "follow: the track was lost {} at {:.3} ({}); clip {} holds its {} position {} it",
            lost.direction,
            lost.time,
            lost.reason,
            ask.clip,
            if lost.direction == "forward" {
                "last"
            } else {
                "first"
            },
            if lost.direction == "forward" {
                "after"
            } else {
                "before"
            },
        ));
    }
    Ok(())
}

/// `stabilize`.
pub(super) fn stabilize(
    project: &mut Project,
    context: &dyn Context,
    id: &str,
    strength: f64,
    zoom: Zoom,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    if !(strength.is_finite() && (0.0..=1.0).contains(&strength)) {
        return Err(
            EditError::new(format!("strength is {strength}, must be from 0 to 1"))
                .hint("1 holds the shot still as far as the crop allows; 0.5 smooths the shake and keeps slow moves"),
        );
    }
    if let Zoom::Scale(scale) = zoom
        && !(scale.is_finite() && (1.0..=4.0).contains(&scale))
    {
        return Err(EditError::new(format!(
            "crop is {scale}, must be \"auto\" or a zoom from 1 to 4"
        ))
        .hint("\"auto\" zooms in just enough to keep the frame covered"));
    }
    let fps = project.output.fps;
    let width = project.output.width as f64;
    let height = project.output.height as f64;
    let clip = top_level(project, id, "stabilize")?.clone();
    let steady = context
        .steady(
            project,
            &SteadyRequest {
                clip: id.to_string(),
                strength,
                zoom,
            },
        )
        .map_err(EditError::new)?;
    if steady.frames.is_empty() {
        return Err(EditError::new(format!(
            "clip {id} shows no frame to stabilize"
        )));
    }
    let start = frame_of(clip.start, fps);
    let times: Vec<f64> = steady
        .frames
        .iter()
        .map(|f| fps.frame_time(f.frame).as_secs_f64())
        .collect();
    let key_t = |i: usize| key_time(fps, start, steady.frames[i].frame);
    let positions: Vec<Vec<f64>> = steady.frames.iter().map(|f| f.position.to_vec()).collect();
    let position = written(
        &times,
        &positions,
        &[0.25 * 2.0 / width, 0.25 * 2.0 / height],
        |i| [fine(positions[i][0]), fine(positions[i][1])],
        key_t,
    );
    let scales: Vec<Vec<f64>> = steady.frames.iter().map(|f| vec![f.scale]).collect();
    let scale = written(
        &times,
        &scales,
        &[2e-4],
        |i| crate::project::Scale::Uniform(fine(scales[i][0])),
        key_t,
    );
    let turns: Vec<Vec<f64>> = steady.frames.iter().map(|f| vec![f.rotation]).collect();
    let rotation = written(&times, &turns, &[0.01], |i| fine(turns[i][0]), key_t);
    let counts = (counted(&position), counted(&scale), counted(&rotation));
    let changed = super::lookup::clip_mut(project, id)?;
    changed.position = position;
    changed.scale = scale;
    changed.rotation = rotation;
    notes.push(format!(
        "stabilize: clip {id}: {} position, {} scale and {} rotation keys, zoomed in ×{:.3}; the picture moved {:.1} px a frame on average, now {:.1}{}",
        counts.0,
        counts.1,
        counts.2,
        steady.zoom,
        steady.moved_before,
        steady.moved_after,
        if steady.cached { " (the analysis was kept from before)" } else { "" },
    ));
    if !steady.uncovered.is_empty() {
        let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
        notes.push(format!(
            "stabilize: edges show on {} frame{} of clip {id}, from {:.3} to {:.3}: holding it that still needs more than ×{:.3}; lower `strength` or give `crop` a larger zoom",
            steady.uncovered.len(),
            if steady.uncovered.len() == 1 { "" } else { "s" },
            seconds(steady.uncovered[0]),
            seconds(steady.uncovered[steady.uncovered.len() - 1]),
            steady.zoom,
        ));
    }
    if steady.unmatched > 0 {
        notes.push(format!(
            "stabilize: on {} frame{} of clip {id} the motion could not be found (a cut, a blur, a picture without detail) and is taken as none",
            steady.unmatched,
            if steady.unmatched == 1 { "" } else { "s" },
        ));
    }
    Ok(())
}

/// How many keys an animation has; none when it is fixed.
fn counted<T>(animated: &Animated<T>) -> usize {
    match animated {
        Animated::Keys(keys) => keys.len(),
        Animated::Fixed(_) => 0,
    }
}

/// A value on every frame as keys within `tolerance` of it, or one fixed
/// value when it holds within it.
fn written<T: Copy>(
    times: &[f64],
    values: &[Vec<f64>],
    tolerance: &[f64],
    value: impl Fn(usize) -> T,
    t: impl Fn(usize) -> f64,
) -> Animated<T> {
    let kept = thin(times, values, tolerance);
    let flat = values.iter().all(|v| {
        v.iter()
            .zip(&values[0])
            .zip(tolerance)
            .all(|((a, b), tol)| (a - b).abs() <= *tol)
    });
    match flat || kept.len() == 1 {
        true => Animated::Fixed(value(0)),
        false => Animated::Keys(
            kept.into_iter()
                .map(|i| Key {
                    t: t(i),
                    v: value(i),
                    ease: Ease::default(),
                })
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Issue;
    use crate::beats::Rhythm;
    use crate::motion::{Lost, Steady, SteadyFrame, Track, TrackSample};

    /// A point moving straight across, lost at frame 60, and a clip held
    /// still by a fixed move.
    struct Fake;

    impl Context for Fake {
        fn rhythm(&self, _: &str) -> Result<Rhythm, String> {
            unreachable!()
        }

        fn problems(&self, _: &Project) -> Vec<Issue> {
            Vec::new()
        }

        fn track(&self, _: &Project, request: &TrackRequest) -> Result<Track, String> {
            assert_eq!(request.range, Some((1.0, 3.0)));
            Ok(Track {
                samples: (30..60)
                    .map(|frame| TrackSample {
                        frame,
                        time: frame as f64 / 30.0,
                        position: [frame as f64 / 100.0, 0.25],
                        source: [0.0, 0.0],
                        confidence: 1.0,
                    })
                    .collect(),
                lost: vec![Lost {
                    frame: 60,
                    time: 2.0,
                    direction: "forward".into(),
                    reason: "it reached the edge of the picture".into(),
                }],
                cached: false,
            })
        }

        fn steady(&self, _: &Project, _: &SteadyRequest) -> Result<Steady, String> {
            Ok(Steady {
                frames: (0..90)
                    .map(|frame| SteadyFrame {
                        frame,
                        position: [0.01, -0.02],
                        scale: 1.1,
                        rotation: if frame < 45 { 0.0 } else { 0.5 },
                    })
                    .collect(),
                zoom: 1.1,
                ..Steady::default()
            })
        }
    }

    fn project() -> Project {
        Project::parse(
            r##"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
                "assets": {"x": {"path": "x.mp4"}},
                "tracks": [
                    {"id": "v1", "kind": "video", "clips": [{"id": "f", "asset": "x", "start": 0, "duration": 3}]},
                    {"id": "v2", "kind": "video", "clips": [
                        {"id": "label", "start": 1, "duration": 2, "shape": {"size": [0.1, 0.1], "color": "#ffffff"}},
                        {"id": "censor", "adjustment": {}, "start": 3, "duration": 1, "scale": 1.2}]}]}"##,
        )
        .unwrap()
    }

    fn run(project: &mut Project, op: &str) -> Result<Vec<String>, EditError> {
        let op: super::super::Op = serde_json::from_str(op).unwrap();
        let mut notes = Vec::new();
        super::super::apply_in(project, &op, &mut notes, &Fake)?;
        Ok(notes)
    }

    #[test]
    fn follow_writes_few_keys_in_the_clips_own_seconds_and_says_where_it_was_lost() {
        let mut project = project();
        let notes = run(
            &mut project,
            r#"{"op": "follow", "clip": "label", "target": "f", "at": 1.5, "point": [0.3, 0.25], "offset": [0, -0.1]}"#,
        )
        .unwrap();
        let label = project.clips().find(|(_, c)| c.id == "label").unwrap().1;
        // A straight line: its two ends, in seconds from the label's start.
        let Animated::Keys(keys) = &label.position else {
            panic!("{:?}", label.position)
        };
        let keys: Vec<(f64, [f64; 2])> = keys.iter().map(|k| (k.t, k.v)).collect();
        assert_eq!(keys, vec![(0.0, [0.3, 0.15]), (0.966666, [0.59, 0.15])]);
        assert!(notes[0].contains("2 position keys"), "{notes:?}");
        assert!(notes[1].contains("lost forward at 2.000"), "{notes:?}");
        // A mask only of an adjustment clip whose picture is the canvas.
        let error = run(
            &mut project,
            r#"{"op": "follow", "clip": "censor", "target": "f", "at": 1.5, "point": [0, 0], "property": "mask"}"#,
        )
        .unwrap_err();
        assert!(error.message.contains("with a mask"), "{}", error.message);
    }

    #[test]
    fn stabilize_writes_fixed_values_where_they_hold_and_keys_where_they_move() {
        let mut project = project();
        let notes = run(&mut project, r#"{"op": "stabilize", "clip": "f"}"#).unwrap();
        let f = project.clips().find(|(_, c)| c.id == "f").unwrap().1;
        assert_eq!(f.position, Animated::Fixed([0.01, -0.02]));
        assert_eq!(
            f.scale,
            Animated::Fixed(crate::project::Scale::Uniform(1.1))
        );
        let Animated::Keys(keys) = &f.rotation else {
            panic!("{:?}", f.rotation)
        };
        assert_eq!(keys.len(), 4, "{keys:?}");
        assert!(notes[0].contains("zoomed in ×1.100"), "{notes:?}");
        let error = run(
            &mut project,
            r#"{"op": "stabilize", "clip": "f", "strength": 2}"#,
        )
        .unwrap_err();
        assert!(error.message.contains("from 0 to 1"));
    }
}
