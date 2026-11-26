//! What changed between two versions of a project, in timeline terms.

use std::collections::BTreeMap;
use std::ops::Range;

use serde_json::Value;

use crate::project::{Clip, Composition, Project, Track};
use crate::timeline::{Playing, Source, Timeline};

/// One line per change, most structural first. Empty when nothing changed.
pub fn diff(old: &Project, new: &Project) -> Vec<String> {
    let mut lines = Vec::new();

    for (name, before, after) in changed_fields(&old.output, &new.output) {
        lines.push(format!("~ output {name} {before} -> {after}"));
    }
    for (id, asset) in &new.assets {
        let transcript = |asset: &crate::project::Asset| match &asset.transcript {
            Some(path) => path.clone(),
            None => "none".into(),
        };
        match old.assets.get(id) {
            None => lines.push(match &asset.transcript {
                Some(path) => format!("+ asset {id} {} transcript {path}", asset.path),
                None => format!("+ asset {id} {}", asset.path),
            }),
            Some(before) => {
                if before.path != asset.path {
                    lines.push(format!("~ asset {id} {} -> {}", before.path, asset.path));
                }
                if before.transcript != asset.transcript {
                    lines.push(format!(
                        "~ asset {id} transcript {} -> {}",
                        transcript(before),
                        transcript(asset)
                    ));
                }
            }
        }
    }
    for id in old.assets.keys().filter(|id| !new.assets.contains_key(*id)) {
        lines.push(format!("- asset {id}"));
    }

    for (id, composition) in &new.compositions {
        match old.compositions.get(id) {
            None => lines.push(format!("+ composition {id}")),
            Some(before) => {
                // Its tracks and clips are reported with the others below.
                let settings = |composition: &Composition| Composition {
                    tracks: Vec::new(),
                    ..composition.clone()
                };
                for (name, before, after) in
                    changed_fields(&settings(before), &settings(composition))
                {
                    if name != "tracks" {
                        lines.push(format!("~ composition {id} {name} {before} -> {after}"));
                    }
                }
            }
        }
    }
    for id in old
        .compositions
        .keys()
        .filter(|id| !new.compositions.contains_key(*id))
    {
        lines.push(format!("- composition {id}"));
    }

    // Tracks of compositions count for what was added, removed and set;
    // only the project's own are stacked in an order worth reporting.
    let every_id = |project: &Project| {
        project
            .all_tracks()
            .map(|track| track.id.clone())
            .collect::<Vec<_>>()
    };
    let track_ids = |project: &Project| {
        project
            .tracks
            .iter()
            .map(|track| track.id.clone())
            .collect::<Vec<_>>()
    };
    let (old_every, new_every) = (every_id(old), every_id(new));
    let (old_tracks, new_tracks) = (track_ids(old), track_ids(new));
    for track in new
        .all_tracks()
        .filter(|track| !old_every.contains(&track.id))
    {
        lines.push(format!("+ track {} ({:?})", track.id, track.kind).to_lowercase());
    }
    for id in old_every.iter().filter(|id| !new_every.contains(id)) {
        lines.push(format!("- track {id}"));
    }
    let surviving = |ids: &[String], other: &[String]| {
        ids.iter()
            .filter(|id| other.contains(id))
            .cloned()
            .collect::<Vec<_>>()
    };
    if surviving(&old_tracks, &new_tracks) != surviving(&new_tracks, &old_tracks) {
        lines.push(format!("~ track order {}", new_tracks.join(", ")));
    }
    for track in new.all_tracks() {
        let Some(before) = old.all_tracks().find(|t| t.id == track.id) else {
            continue;
        };
        // Clips are reported one by one below.
        let settings = |track: &Track| Track {
            clips: Vec::new(),
            ..track.clone()
        };
        for (name, before, after) in changed_fields(&settings(before), &settings(track)) {
            lines.push(format!("~ track {} {name} {before} -> {after}", track.id));
        }
    }

    let index = |project: &'_ Project| -> BTreeMap<String, (String, Clip)> {
        project
            .clips()
            .map(|(track, clip)| (clip.id.clone(), (track.id.clone(), clip.clone())))
            .collect()
    };
    let (before, after) = (index(old), index(new));
    for (id, (track, clip)) in before.iter().filter(|(id, _)| !after.contains_key(*id)) {
        lines.push(format!("- {id} ({track} {})", span(clip)));
    }

    // Report in timeline order of the new project; group clips that only moved by the same amount.
    let mut moved: Vec<(String, f64)> = Vec::new();
    let flush = |moved: &mut Vec<(String, f64)>, lines: &mut Vec<String>| {
        if let (Some((first, delta)), Some((last, _))) = (moved.first(), moved.last()) {
            let who = match moved.len() {
                1 => first.clone(),
                count => format!("{first}..{last} ({count} clips)"),
            };
            lines.push(format!("~ {who} moved {delta:+.3}s"));
        }
        moved.clear();
    };
    for (track, clip) in new.clips() {
        let Some((old_track, old_clip)) = before.get(&clip.id) else {
            flush(&mut moved, &mut lines);
            let what = match (&clip.asset, &clip.text, &clip.shape) {
                _ if clip.adjustment.is_some() => "an adjustment".into(),
                _ if clip.composition.is_some() => format!(
                    "composition {} from {:.3}",
                    clip.composition.as_deref().unwrap_or_default(),
                    clip.source_in
                ),
                (Some(asset), _, _) => format!("{asset} from {:.3}", clip.source_in),
                (None, Some(text), _) => format!("text {:?}", text.content),
                (None, None, Some(_)) => "a shape".into(),
                (None, None, None) => "nothing".into(),
            };
            lines.push(format!(
                "+ {} ({} {}, {what})",
                clip.id,
                track.id,
                span(clip)
            ));
            continue;
        };
        let mut changes = changed_fields(old_clip, clip);
        if *old_track != track.id {
            changes.insert(0, ("track".into(), old_track.clone(), track.id.clone()));
        }
        match changes.as_slice() {
            [] => {}
            [(name, _, _)] if name == "start" => {
                let delta = clip.start - old_clip.start;
                if moved
                    .last()
                    .is_some_and(|(_, previous)| (previous - delta).abs() > 1e-9)
                {
                    flush(&mut moved, &mut lines);
                }
                moved.push((clip.id.clone(), delta));
            }
            changes => {
                flush(&mut moved, &mut lines);
                let list: Vec<String> = changes
                    .iter()
                    .map(|(name, before, after)| format!("{name} {before} -> {after}"))
                    .collect();
                lines.push(format!("~ {} {}", clip.id, list.join(", ")));
            }
        }
    }
    flush(&mut moved, &mut lines);
    lines
}

fn span(clip: &Clip) -> String {
    format!("{:.3}-{:.3}", clip.start, clip.end())
}

/// Fields whose JSON differs, as `(name, before, after)`. A field at its
/// default is absent from the JSON and shown as `default`.
fn changed_fields<T: serde::Serialize>(old: &T, new: &T) -> Vec<(String, String, String)> {
    let object = |value: &T| match serde_json::to_value(value) {
        Ok(Value::Object(map)) => map,
        _ => unreachable!("structs serialize to objects"),
    };
    let (old, new) = (object(old), object(new));
    let show = |value: Option<&Value>| value.map_or("default".to_string(), Value::to_string);
    // Keep the struct's own field order, then fields only the old value had.
    let mut names: Vec<&String> = new.keys().collect();
    names.extend(old.keys().filter(|name| !new.contains_key(*name)));
    names
        .into_iter()
        .filter(|name| old.get(*name) != new.get(*name))
        .map(|name| (name.clone(), show(old.get(name)), show(new.get(name))))
        .collect()
}

/// Output frames whose picture or sound differs between two timelines,
/// as sorted, merged ranges.
pub fn changed_frames(old: &Timeline, new: &Timeline) -> Vec<Range<i64>> {
    let total = old.frames.max(new.frames);
    let format_differs = (
        old.width,
        old.height,
        old.background,
        &old.background_gradient,
    ) != (
        new.width,
        new.height,
        new.background,
        &new.background_gradient,
    ) || !old.fps.is_same_rate(new.fps);
    if format_differs {
        return vec![0..total];
    }
    // Between two consecutive clip edges neither timeline changes what it
    // plays, so comparing the start of each such stretch is enough.
    let mut edges: Vec<i64> = [old, new]
        .iter()
        .flat_map(|timeline| timeline.edges(false))
        // A caption changes as its words are said, between edges too.
        .chain(old.caption_changes())
        .chain(new.caption_changes())
        .chain([0, old.frames, new.frames])
        .collect();
    edges.sort_unstable();
    edges.dedup();

    let mut ranges: Vec<Range<i64>> = Vec::new();
    for pair in edges.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if playing(old, start) != playing(new, start) {
            match ranges.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => ranges.push(start..end),
            }
        }
    }
    ranges
}

/// What a timeline plays at a frame: each track's clip, its settings and
/// the source time it has reached.
fn playing(timeline: &Timeline, frame: i64) -> Vec<String> {
    let tracks = timeline.tracks.iter().flat_map(|track| {
        let Some(now) = track.playing(frame) else {
            return Vec::new();
        };
        // In a transition every frame differs from the next.
        let blend = match now {
            Playing::Clip(..) => String::new(),
            Playing::Transition { entering, step, .. } => {
                format!("{:?} {step} of {}", entering.style, entering.frames())
            }
        };
        now.clips()
            .into_iter()
            .map(|(_, clip)| {
                let source_time = clip.source_time(frame, timeline.fps);
                // A clip that fades or animates also depends on how far into it we are.
                let progress = if clip.is_steady() {
                    0
                } else {
                    frame - clip.start_frame
                };
                let look = (
                    &clip.crop,
                    &clip.radius,
                    clip.fit,
                    &clip.scale,
                    &clip.position,
                    &clip.opacity,
                    &clip.rotation,
                    &clip.shadow,
                    &clip.gain_db,
                    clip.fade_in,
                    clip.fade_out,
                    (
                        &clip.speed,
                        clip.pitch,
                        clip.frames,
                        &clip.grade,
                        clip.lut.as_ref().map(|cube| &cube.digest),
                        &clip.effects,
                        &clip.mask,
                        &clip.chroma_key,
                        clip.blend,
                        // The sound: the clip's own processing and its track's.
                        &clip.audio,
                        &track.audio,
                    ),
                );
                // Where the clip begins in its source is covered by `source_time`.
                let what = match &clip.source {
                    Source::Media(media) => format!(
                        "{:?} {:?} {} {}",
                        media.path, media.picture, media.still, media.audio
                    ),
                    // Its words by how far they have got, not by their
                    // times, so moving one word changes only its frames.
                    Source::Text { text, font } => match clip.words_at(frame, timeline.fps) {
                        Some(words) => format!("{:?} {font:?} words {words}", text.without_times()),
                        None => format!("{:?} {font:?}", text.without_times()),
                    },
                    Source::Shape(shape) => format!("{shape:?}"),
                    Source::Composition(nested) => format!(
                        "composition {} {} [{}]",
                        nested.picture,
                        nested.audio,
                        playing(&nested.timeline, frame - clip.start_frame + nested.first)
                            .join(" | ")
                    ),
                    Source::Adjustment => "adjustment".into(),
                };
                format!(
                    "{:?} {what} {source_time:?} {progress} {look:?} {blend}",
                    track.kind
                )
            })
            .collect()
    });
    tracks.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Op, apply};

    fn project() -> Project {
        Project::parse(
            r#"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
                "assets": {"x": {"path": "x.mp4"}},
                "tracks": [{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "x", "start": 0, "duration": 4},
                    {"id": "b", "asset": "x", "start": 4, "in": 20, "duration": 6},
                    {"id": "c", "asset": "x", "start": 10, "in": 40, "duration": 2},
                    {"id": "d", "asset": "x", "start": 12, "in": 50, "duration": 2}]}]}"#,
        )
        .unwrap()
    }

    fn after(ops: &str) -> Vec<String> {
        let mut edited = project();
        for op in serde_json::from_str::<Vec<Op>>(ops).unwrap() {
            apply(&mut edited, &op).unwrap();
        }
        diff(&project(), &edited)
    }

    fn resolve(project: &Project) -> Timeline {
        crate::resolve(project, std::path::Path::new("/p"), &mut |_| {
            Ok(crate::MediaInfo {
                duration: crate::Time::from_secs_f64(60.0),
                still: false,
                video: Some(crate::VideoStreamInfo {
                    codec: "h264".into(),
                    width: 1920,
                    height: 1080,
                    fps: crate::FrameRate::new(30, 1),
                    pixel_format: "yuv420p".into(),
                    color: Default::default(),
                }),
                audio: None,
            })
        })
        .unwrap()
    }

    #[test]
    fn a_transition_changes_the_frames_around_its_cut() {
        let mut edited = project();
        let add = r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "dissolve", "duration": 1}}}"#;
        apply(&mut edited, &serde_json::from_str(add).unwrap()).unwrap();
        assert_eq!(
            diff(&project(), &edited),
            [r#"~ b transition default -> {"duration":1.0,"kind":"dissolve"}"#]
        );
        // 15 frames each side of the cut at frame 120.
        assert_eq!(
            changed_frames(&resolve(&project()), &resolve(&edited)),
            [105..135]
        );
        let mut wiped = edited.clone();
        let wipe = r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "wipe", "duration": 1}}}"#;
        apply(&mut wiped, &serde_json::from_str(wipe).unwrap()).unwrap();
        assert_eq!(
            changed_frames(&resolve(&edited), &resolve(&wiped)),
            [105..135]
        );
        // Removing the clip before it drops the transition, and says so.
        let mut removed = edited.clone();
        apply(
            &mut removed,
            &serde_json::from_str(r#"{"op": "remove_clip", "clip": "a"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(
            diff(&edited, &removed),
            [
                "- a (v1 0.000-4.000)",
                r#"~ b transition {"duration":1.0,"kind":"dissolve"} -> default"#
            ]
        );
    }

    #[test]
    fn describes_edits_in_timeline_terms() {
        assert_eq!(diff(&project(), &project()), Vec::<String>::new());
        assert_eq!(
            after(r#"[{"op": "trim", "clip": "b", "tail": 0.4, "ripple": true}]"#),
            ["~ b duration 6.0 -> 5.6", "~ c..d (2 clips) moved -0.400s"]
        );
        assert_eq!(
            after(
                r#"[{"op": "remove_clip", "clip": "a"}, {"op": "set", "clip": "c", "fields": {"opacity": 0.5, "in": 41}}]"#
            ),
            [
                "- a (v1 0.000-4.000)",
                "~ c in 40.0 -> 41.0, opacity default -> 0.5"
            ]
        );
        assert_eq!(
            after(
                r#"[{"op": "add_asset", "id": "y", "path": "y.mp4"}, {"op": "add_track", "id": "v2", "kind": "video"},
                    {"op": "add_clip", "track": "v2", "clip": {"id": "top", "asset": "y", "start": 1, "duration": 2}},
                    {"op": "move_clip", "clip": "d", "track": "v2"}, {"op": "set_output", "fields": {"fps": 25}}]"#
            ),
            [
                "~ output fps 30 -> 25",
                "+ asset y y.mp4",
                "+ track v2 (video)",
                "+ top (v2 1.000-3.000, y from 0.000)",
                "~ d track v1 -> v2"
            ]
        );
        assert_eq!(
            after(
                r#"[{"op": "set_track", "track": "v1", "fields": {"duck": {"under": ["x"]}}},
                    {"op": "set_output", "fields": {"loudness": -14}}]"#
            ),
            [
                "~ output loudness default -> -14.0",
                r#"~ track v1 duck default -> {"under":["x"]}"#
            ]
        );
    }

    #[test]
    fn compositions_show_in_the_changes_and_in_the_frames_they_change() {
        let grouped = r#"[{"op": "add_track", "id": "v2", "kind": "video"},
            {"op": "add_clip", "track": "v2", "clip": {"id": "band", "shape": {"size": [1, 0.2]}, "start": 1, "duration": 2}},
            {"op": "group", "clips": ["band"], "composition": "title"}]"#;
        assert_eq!(
            after(grouped),
            [
                "+ composition title",
                "+ track v2 (video)",
                "+ track title_v2 (video)",
                "+ title (v2 1.000-3.000, composition title from 0.000)",
                "+ band (title_v2 0.000-2.000, a shape)"
            ]
        );
        let mut before = project();
        for op in serde_json::from_str::<Vec<Op>>(grouped).unwrap() {
            apply(&mut before, &op).unwrap();
        }
        // A change inside the composition changes the frames that show it.
        let mut edited = before.clone();
        let ops = r#"[{"op": "set", "clip": "band", "fields": {"start": 1, "duration": 1}},
            {"op": "set", "clip": "title", "fields": {"in": 1, "duration": 1}},
            {"op": "set_composition", "composition": "title", "fields": {"params": {"name": "x"}}}]"#;
        for op in serde_json::from_str::<Vec<Op>>(ops).unwrap() {
            apply(&mut edited, &op).unwrap();
        }
        assert_eq!(
            diff(&before, &edited),
            [
                r#"~ composition title params default -> {"name":"x"}"#,
                "~ title duration 2.0 -> 1.0, in default -> 1.0",
                "~ band duration 2.0 -> 1.0, start 0.0 -> 1.0"
            ]
        );
        // The same picture for its first second, nothing after it.
        assert_eq!(
            changed_frames(&resolve(&before), &resolve(&edited)),
            [60..90]
        );
        let text = crate::describe::overview(&resolve(&edited), None);
        assert!(
            text.contains("  title  1.000-2.000  composition title 1.000-2.000")
                && text.contains("composition title  2.000s (60 frames)\n  title_v2 video\n    band  1.000-2.000  rect"),
            "{text}"
        );
        let at = crate::describe::at(&resolve(&edited), 45);
        assert!(
            at.contains("v2  title  composition title @ 1.500s\n  title_v2  band  rect"),
            "{at}"
        );
        let clip = crate::describe::clip(&resolve(&edited), "band").unwrap();
        assert!(
            clip.starts_with("band  on title_v2 (video) of composition title\n"),
            "{clip}"
        );
    }
}
