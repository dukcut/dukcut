//! What changed between two versions of a project, in timeline terms.

use std::collections::BTreeMap;
use std::ops::Range;

use serde_json::Value;

use crate::project::{Clip, Composition, Marker, Project, Track};
use crate::timeline::{Playing, Source, Timeline};

/// One line per change, most structural first. Empty when nothing changed.
pub fn diff(old: &Project, new: &Project) -> Vec<String> {
    let mut lines = Vec::new();

    if old.note != new.note {
        lines.push(format!(
            "~ project note {} -> {}",
            shown_note(&old.note),
            shown_note(&new.note)
        ));
    }
    if old.metadata != new.metadata {
        let tags = |project: &Project| {
            let tags = project
                .metadata
                .as_ref()
                .map(|m| m.tags())
                .unwrap_or_default();
            match tags.is_empty() {
                true => "none".to_string(),
                false => tags
                    .iter()
                    .map(|(name, value)| format!("{name} {value:?}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            }
        };
        lines.push(format!("~ project metadata {} -> {}", tags(old), tags(new)));
    }
    if old.check != new.check {
        let ignored = |project: &Project| match &project.check {
            Some(check) if !check.ignore.is_empty() => check.ignore.join(", "),
            _ => "nothing".into(),
        };
        lines.push(format!(
            "~ project check ignores {} -> {}",
            ignored(old),
            ignored(new)
        ));
    }
    for (name, before, after) in changed_fields(&old.output, &new.output) {
        lines.push(format!("~ output {name} {before} -> {after}"));
    }
    for (id, asset) in &new.assets {
        let transcript = |asset: &crate::project::Asset| match &asset.transcript {
            Some(path) => path.clone(),
            None => "none".into(),
        };
        // Where a file is, or the address it is to be fetched from, without
        // the credentials it may hold.
        let file = |asset: &crate::project::Asset| match (&asset.url, asset.path.is_empty()) {
            (Some(url), true) => crate::remote::redact(url),
            _ => asset.path.clone(),
        };
        match old.assets.get(id) {
            None => lines.push(match &asset.transcript {
                Some(path) => format!("+ asset {id} {} transcript {path}", file(asset)),
                None => format!("+ asset {id} {}", file(asset)),
            }),
            Some(before) => {
                if file(before) != file(asset) {
                    lines.push(format!("~ asset {id} {} -> {}", file(before), file(asset)));
                }
                if before.url != asset.url && !asset.path.is_empty() {
                    let url = |asset: &crate::project::Asset| {
                        asset
                            .url
                            .as_deref()
                            .map_or("none".into(), crate::remote::redact)
                    };
                    lines.push(format!(
                        "~ asset {id} url {} -> {}",
                        url(before),
                        url(asset)
                    ));
                }
                if before.sha256 != asset.sha256 {
                    lines.push(format!(
                        "~ asset {id} sha256 {} -> {}",
                        before.sha256.as_deref().unwrap_or("none"),
                        asset.sha256.as_deref().unwrap_or("none")
                    ));
                }
                if before.fingerprint != asset.fingerprint {
                    lines.push(format!("~ asset {id} fingerprint"));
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
                    markers: Vec::new(),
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

    // A style's change shows in every clip that uses it, which are named.
    let users = |id: &str| {
        let count = new
            .clips()
            .filter(|(_, clip)| {
                clip.text
                    .as_ref()
                    .is_some_and(|text| text.style.as_deref() == Some(id))
            })
            .count();
        match count {
            1 => " (1 clip)".to_string(),
            count => format!(" ({count} clips)"),
        }
    };
    for (id, style) in &new.styles {
        match old.styles.get(id) {
            None => lines.push(format!("+ style {id}")),
            Some(before) => {
                let changes: Vec<String> = changed_fields(before, style)
                    .into_iter()
                    .map(|(name, before, after)| format!("{name} {before} -> {after}"))
                    .collect();
                if !changes.is_empty() {
                    lines.push(format!("~ style {id} {}{}", changes.join(", "), users(id)));
                }
            }
        }
    }
    for id in old.styles.keys().filter(|id| !new.styles.contains_key(*id)) {
        lines.push(format!("- style {id}"));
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
                _ if clip.scene.is_some() => "a scene".into(),
                _ if clip.adjustment.is_some() => "an adjustment".into(),
                _ if clip.composition.is_some() => format!(
                    "composition {} from {:.3}",
                    clip.composition.as_deref().unwrap_or_default(),
                    clip.source_in
                ),
                (Some(asset), _, _) => format!("{asset} from {:.3}", clip.source_in),
                (None, Some(text), _) => crate::describe::text_summary(text),
                (None, None, Some(_)) => "a shape".into(),
                (None, None, None) if clip.visualizer.is_some() => format!(
                    "a visualizer, {}",
                    crate::describe::visualizer_summary(clip.visualizer.as_ref().expect("checked"))
                ),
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
        // Its markers are reported with the others below.
        let mut changes = changed_fields(
            &Clip {
                markers: Vec::new(),
                ..old_clip.clone()
            },
            &Clip {
                markers: Vec::new(),
                ..clip.clone()
            },
        );
        if *old_track != track.id {
            changes.insert(0, ("track".into(), old_track.clone(), track.id.clone()));
        }
        // A text with a number or an animation by its fields, its number
        // by what it shows.
        if let (Some(before), Some(after)) = (&old_clip.text, &clip.text)
            && (before.number.is_some()
                || after.number.is_some()
                || before.animate.is_some()
                || after.animate.is_some())
            && let Some(at) = changes.iter().position(|(name, _, _)| name == "text")
        {
            let fields =
                changed_fields(before, after)
                    .into_iter()
                    .map(|(name, was, now)| match name.as_str() {
                        "number" => (
                            "text.number".to_string(),
                            crate::describe::number_shown(before)
                                .unwrap_or_else(|| "default".into()),
                            crate::describe::number_shown(after)
                                .unwrap_or_else(|| "default".into()),
                        ),
                        _ => (format!("text.{name}"), was, now),
                    });
            changes.splice(at..=at, fields);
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
    lines.extend(marker_changes(old, new));
    lines
}

fn shown_note(note: &Option<String>) -> String {
    note.as_ref()
        .map_or("default".into(), |note| format!("{note:?}"))
}

/// A marker as an edit sees it: whose it is and where it is on its own
/// timeline (`None` when trimmed away).
struct Mark {
    /// `""` for the project's, `composition X` or `clip X`.
    owner: String,
    marker: Marker,
    at: Option<(f64, f64)>,
}

impl Mark {
    /// `4.200`, `10.000-16.000`, `on clip a at 2.500 (source 12.500)`,
    /// `in composition title at 1.000`.
    fn place(&self) -> String {
        let times = |(start, end): (f64, f64)| match self.marker.duration > 0.0 {
            true => format!("{start:.3}-{end:.3}"),
            false => format!("{start:.3}"),
        };
        match (self.owner.as_str(), self.at) {
            ("", Some(at)) => times(at),
            (owner, Some(at)) if owner.starts_with("clip ") => {
                format!("on {owner} at {} (source {:.3})", times(at), self.marker.at)
            }
            (owner, Some(at)) => format!("in {owner} at {}", times(at)),
            (owner, None) => format!("on {owner}, trimmed away (source {:.3})", self.marker.at),
        }
    }
}

fn marks(project: &Project) -> BTreeMap<String, Mark> {
    let mut found = BTreeMap::new();
    let mut timeline = |owner: String, markers: &[Marker]| {
        for marker in markers {
            found.insert(
                marker.id.clone(),
                Mark {
                    owner: owner.clone(),
                    at: Some((marker.at, marker.end())),
                    marker: marker.clone(),
                },
            );
        }
    };
    timeline(String::new(), &project.markers);
    for (id, composition) in &project.compositions {
        timeline(format!("composition {id}"), &composition.markers);
    }
    for (_, clip) in project.clips() {
        for marker in &clip.markers {
            found.insert(
                marker.id.clone(),
                Mark {
                    owner: format!("clip {}", clip.id),
                    at: crate::marker::on_clip(clip, marker).times(),
                    marker: marker.clone(),
                },
            );
        }
    }
    found
}

/// One line per marker added, removed or changed; markers that only moved
/// by the same amount are reported together, like clips.
fn marker_changes(old: &Project, new: &Project) -> Vec<String> {
    let (before, after) = (marks(old), marks(new));
    let mut lines = Vec::new();
    // Many removed from one owner (as `mark_beats` replaces them) make
    // one line.
    let removed: Vec<(&String, &Mark)> = before
        .iter()
        .filter(|(id, _)| !after.contains_key(*id))
        .collect();
    let mut owners: Vec<&str> = removed.iter().map(|(_, m)| m.owner.as_str()).collect();
    owners.dedup();
    owners.sort();
    owners.dedup();
    for owner in owners {
        let theirs: Vec<&(&String, &Mark)> =
            removed.iter().filter(|(_, m)| m.owner == owner).collect();
        if theirs.len() >= MANY {
            let whose = match owner {
                "" => "the timeline".to_string(),
                owner => owner.to_string(),
            };
            lines.push(format!("- {} markers of {whose}", theirs.len()));
        } else {
            for (id, mark) in theirs {
                lines.push(format!("- marker {id} ({})", mark.place()));
            }
        }
    }
    let mut order: Vec<(&String, &Mark)> = after.iter().collect();
    let start = |mark: &Mark| mark.at.map_or(f64::INFINITY, |(start, _)| start);
    order.sort_by(|a, b| start(a.1).total_cmp(&start(b.1)).then(a.0.cmp(b.0)));
    let mut moved: Vec<(String, f64)> = Vec::new();
    let flush = |moved: &mut Vec<(String, f64)>, lines: &mut Vec<String>| {
        if let (Some((first, delta)), Some((last, _))) = (moved.first(), moved.last()) {
            let who = match moved.len() {
                1 => format!("marker {first}"),
                count => format!("markers {first}..{last} ({count} markers)"),
            };
            lines.push(format!("~ {who} moved {delta:+.3}s"));
        }
        moved.clear();
    };
    // Markers added in a row to one owner without notes (a series, as
    // `mark_beats` makes) are one line when there are many.
    let mut added: Vec<(&String, &Mark)> = Vec::new();
    let flush_added = |added: &mut Vec<(&String, &Mark)>, lines: &mut Vec<String>| {
        match added.len() >= MANY {
            true => {
                let (first, last) = (added[0], added[added.len() - 1]);
                let at = |mark: &Mark| mark.at.map_or("-".to_string(), |(s, _)| format!("{s:.3}"));
                let whose = match first.1.owner.as_str() {
                    "" => String::new(),
                    owner => format!(" on {owner}"),
                };
                lines.push(format!(
                    "+ markers {}..{} ({} markers){whose} {}-{}",
                    first.0,
                    last.0,
                    added.len(),
                    at(first.1),
                    at(last.1)
                ));
            }
            false => {
                for (id, mark) in added.iter() {
                    let note = mark
                        .marker
                        .note
                        .as_ref()
                        .map_or(String::new(), |note| format!(" note {note:?}"));
                    let chapter = mark
                        .marker
                        .chapter
                        .as_ref()
                        .map_or(String::new(), |title| format!(" chapter {title:?}"));
                    lines.push(format!("+ marker {id} {}{chapter}{note}", mark.place()));
                }
            }
        }
        added.clear();
    };
    for (id, mark) in order {
        let Some(was) = before.get(id) else {
            flush(&mut moved, &mut lines);
            let joins = added
                .last()
                .is_none_or(|(_, last)| last.owner == mark.owner)
                && mark.marker.note.is_none()
                && mark.marker.chapter.is_none();
            if !joins {
                flush_added(&mut added, &mut lines);
            }
            added.push((id, mark));
            if mark.marker.note.is_some() || mark.marker.chapter.is_some() {
                flush_added(&mut added, &mut lines);
            }
            continue;
        };
        let mut changes = Vec::new();
        if was.owner != mark.owner {
            changes.push(format!("{} -> {}", was.owner, mark.owner));
        }
        if was.marker.note != mark.marker.note {
            changes.push(format!(
                "note {} -> {}",
                shown_note(&was.marker.note),
                shown_note(&mark.marker.note)
            ));
        }
        if was.marker.chapter != mark.marker.chapter {
            let shown = |title: &Option<String>| {
                title
                    .as_ref()
                    .map_or("none".into(), |title| format!("{title:?}"))
            };
            changes.push(format!(
                "chapter {} -> {}",
                shown(&was.marker.chapter),
                shown(&mark.marker.chapter)
            ));
        }
        let length = |mark: &Mark| mark.at.map(|(start, end)| end - start);
        let mut shift = None;
        match (was.at, mark.at) {
            (Some(_), None) => changes.push(format!("trimmed away from {}", mark.owner)),
            (None, Some(_)) => changes.push(format!("shown again {}", mark.place())),
            (Some((a, _)), Some((b, _))) => {
                if (length(was).unwrap() - length(mark).unwrap()).abs() > 1e-6 {
                    changes.push(format!(
                        "length {:.3} -> {:.3}",
                        length(was).unwrap(),
                        length(mark).unwrap()
                    ));
                }
                if (a - b).abs() > 1e-6 {
                    shift = Some(b - a);
                }
            }
            (None, None) => {}
        }
        if was.marker.at != mark.marker.at && was.at.is_none() && mark.at.is_none() {
            changes.push(format!(
                "source {:.3} -> {:.3}",
                was.marker.at, mark.marker.at
            ));
        }
        match (changes.is_empty(), shift) {
            (true, None) => {}
            (true, Some(delta)) => {
                flush_added(&mut added, &mut lines);
                if moved
                    .last()
                    .is_some_and(|(_, previous)| (previous - delta).abs() > 1e-9)
                {
                    flush(&mut moved, &mut lines);
                }
                moved.push((id.clone(), delta));
            }
            (false, shift) => {
                flush_added(&mut added, &mut lines);
                flush(&mut moved, &mut lines);
                if let Some(delta) = shift {
                    changes.push(format!("moved {delta:+.3}s"));
                }
                lines.push(format!("~ marker {id} {}", changes.join(", ")));
            }
        }
    }
    flush(&mut moved, &mut lines);
    flush_added(&mut added, &mut lines);
    lines
}

/// From how many markers a series is reported in one line.
const MANY: usize = 4;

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
        old.transparent,
    ) != (
        new.width,
        new.height,
        new.background,
        &new.background_gradient,
        new.transparent,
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
    // Where what is heard changes, for the visualizers that show it.
    let mut heard: Vec<Range<i64>> = Vec::new();
    let shows_sound = |timeline: &Timeline| {
        (timeline.tracks.iter().flat_map(|track| &track.clips))
            .any(|clip| matches!(clip.source, Source::Visualizer(_)))
    };
    let visualized = shows_sound(old) || shows_sound(new);
    for pair in edges.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if playing(old, start, false) != playing(new, start, false) {
            match ranges.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => ranges.push(start..end),
            }
        }
        if visualized && playing(old, start, true) != playing(new, start, true) {
            heard.push(start..end);
        }
    }
    // A mono output sums both sides of everything heard, visualizers'
    // sound included.
    if visualized && old.channels != new.channels {
        heard.push(0..total);
    }
    if heard.is_empty() {
        return ranges;
    }
    // A visualizer draws the sound around each of its frames (a whole-clip
    // waveform, all of its clip's): where that changed, all of it is
    // counted as changed.
    let fps = old.fps;
    let frames = |seconds: f64| (seconds * fps.as_f64()).ceil() as i64;
    for timeline in [old, new] {
        for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
            let Source::Visualizer(visualizer) = &clip.source else {
                continue;
            };
            let hears = match visualizer.look.hears_around() {
                Some((before, after)) => {
                    clip.start_frame - frames(before)..clip.end_frame + frames(after)
                }
                None => clip.start_frame..clip.end_frame,
            };
            if heard
                .iter()
                .any(|range| range.start < hears.end && hears.start < range.end)
            {
                ranges.push(clip.shown());
            }
        }
    }
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<i64>> = Vec::new();
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// What a timeline plays at a frame: each track's clip, its settings and
/// the source time it has reached. With `heard`, only the clips that are
/// heard.
fn playing(timeline: &Timeline, frame: i64, heard: bool) -> Vec<String> {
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
            .filter(|(_, clip)| !heard || clip.plays_audio())
            .map(|(index, clip)| {
                let source_time = clip.source_time(frame, timeline.fps);
                // The sound of the next clip may cross in, or lead, under this one.
                let next = (track.clips.get(index + 1))
                    .map(|next| (next.audio.crossfade, next.audio.split, next.audio.curve));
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
                    (&clip.position, &clip.anchor),
                    &clip.opacity,
                    (&clip.rotation, &clip.plane),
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
                        (
                            &clip.chroma_key,
                            &clip.luma_key,
                            // The track by id: one added beneath moves
                            // its index, not what it shows.
                            (clip.matte.as_ref()).map(|m| (&m.track_id, m.from, m.invert)),
                            // Drawn only as a matte, or by itself.
                            track.matte,
                        ),
                        (&clip.shake, &clip.motion_blur),
                        clip.blend,
                        // The sound: the clip's own processing and its track's.
                        (&clip.audio, &track.audio, next),
                    ),
                );
                // Where the clip begins in its source is covered by `source_time`.
                let what = match &clip.source {
                    // A sequence's rate says which of its files a source
                    // time shows.
                    Source::Media(media) => format!(
                        "{:?} {:?} {} {} {:?}",
                        media.path, media.picture, media.still, media.audio, media.rate
                    ),
                    // Its words by how far they have got, not by their
                    // times, so moving one word changes only its frames.
                    Source::Text {
                        text,
                        font,
                        word_fonts,
                    } => match clip.words_at(frame, timeline.fps) {
                        Some(words) => format!(
                            "{:?} {font:?} {word_fonts:?} words {words}",
                            text.without_times()
                        ),
                        None => format!("{:?} {font:?} {word_fonts:?}", text.without_times()),
                    },
                    Source::Scene(scene) => format!("{scene:?}"),
                    Source::Shape(shape) => format!("{shape:?}"),
                    // What it draws follows the sound; see `changed_frames`.
                    Source::Visualizer(visualizer) => format!("{visualizer:?}"),
                    Source::Composition(nested) => format!(
                        "composition {} {}{} [{}]",
                        nested.picture,
                        nested.audio,
                        match nested.fitted {
                            true => format!(
                                " fitted {}x{}",
                                nested.timeline.width, nested.timeline.height
                            ),
                            false => String::new(),
                        },
                        playing(
                            &nested.timeline,
                            nested.frame_at(frame, clip.start_frame),
                            heard
                        )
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
                audio_streams: Vec::new(),
                duration: crate::Time::from_secs_f64(60.0),
                still: false,
                video: Some(crate::VideoStreamInfo {
                    codec: "h264".into(),
                    width: 1920,
                    height: 1080,
                    fps: crate::FrameRate::new(30, 1),
                    pixel_format: "yuv420p".into(),
                    color: Default::default(),
                    rotation: 0,
                    mirrored: false,
                    rotation_ignored: false,
                    variable_frame_rate: false,
                    alpha: false,
                    alpha_undecodable: false,
                }),
                sequence: None,
                audio: None,
            })
        })
        .unwrap()
    }

    #[test]
    fn a_new_caption_shows_its_text_or_its_words() {
        assert_eq!(
            after(
                r#"[{"op": "add_track", "id": "subs", "kind": "video"},
                    {"op": "add_clip", "track": "subs", "clip": {"id": "said", "start": 1, "duration": 0.64,
                     "text": {"words": [{"text": "todavía", "start": 0, "end": 0.2},
                                        {"text": "es", "start": 0.2, "end": 0.4},
                                        {"text": "más", "start": 0.4, "end": 0.64}]}}},
                    {"op": "add_clip", "track": "subs", "clip": {"id": "title", "start": 2, "duration": 1,
                     "text": {"content": "Hello"}}}]"#
            ),
            [
                "+ track subs (video)",
                r#"+ said (subs 1.000-1.640, text "todavía es más" 3 words 0.000-0.640)"#,
                r#"+ title (subs 2.000-3.000, text "Hello")"#
            ]
        );
    }

    #[test]
    fn a_number_is_shown_by_what_it_counts() {
        let add = r#"{"op": "add_clip", "track": "v1", "clip": {"id": "n", "start": 14, "duration": 2,
            "text": {"content": "{#} users", "number": {"value": [{"t": 0, "v": 0}, {"t": 1.5, "v": 12500}], "separator": ","}}}}"#;
        assert_eq!(
            after(&format!("[{add}]")),
            [
                r#"+ n (v1 14.000-16.000, text "{#} users" number "0 users".."12,500 users" 0.000-1.500)"#
            ]
        );
        let mut before = project();
        apply(&mut before, &serde_json::from_str(add).unwrap()).unwrap();
        let mut edited = before.clone();
        let set = r#"{"op": "set", "clip": "n", "fields": {"text": {"content": "{#} users",
            "number": {"value": [{"t": 0, "v": 0}, {"t": 1.5, "v": 9000}], "separator": ","}}}}"#;
        apply(&mut edited, &serde_json::from_str(set).unwrap()).unwrap();
        assert_eq!(
            diff(&before, &edited),
            [
                r#"~ n text.number "0 users".."12,500 users" 0.000-1.500 -> "0 users".."9,000 users" 0.000-1.500"#
            ]
        );
        // Every frame of the clip is redrawn, since another count may
        // reach the same value at another time.
        let changed = changed_frames(&resolve(&before), &resolve(&edited));
        assert_eq!(changed, [420..480]);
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
        // A montage kind's shutter is part of what it shows.
        let mut whipped = edited.clone();
        let whip = r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "whip", "duration": 1}}}"#;
        apply(&mut whipped, &serde_json::from_str(whip).unwrap()).unwrap();
        let mut sharper = whipped.clone();
        let shutter = r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "whip", "duration": 1, "shutter": 0.5}}}"#;
        apply(&mut sharper, &serde_json::from_str(shutter).unwrap()).unwrap();
        assert_eq!(
            changed_frames(&resolve(&whipped), &resolve(&sharper)),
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

    #[test]
    fn markers_and_notes_show_in_the_changes_and_the_descriptions() {
        let marked = r#"[{"op": "add_marker", "id": "hook_end", "at": 4.2, "note": "hook ends"},
            {"op": "add_marker", "id": "b_roll", "at": 10, "duration": 3, "note": "needs b-roll"},
            {"op": "add_marker", "id": "late", "at": 13},
            {"op": "add_marker", "id": "laugh", "clip": "b", "at": 5},
            {"op": "set", "clip": "a", "fields": {"note": "shorter?"}},
            {"op": "set_track", "track": "v1", "fields": {"note": "main"}},
            {"op": "set_project", "fields": {"note": "rough cut"}}]"#;
        assert_eq!(
            after(marked),
            [
                r#"~ project note default -> "rough cut""#,
                r#"~ track v1 note default -> "main""#,
                r#"~ a note default -> "shorter?""#,
                r#"+ marker hook_end 4.200 note "hook ends""#,
                "+ marker laugh on clip b at 5.000 (source 21.000)",
                r#"+ marker b_roll 10.000-13.000 note "needs b-roll""#,
                "+ marker late 13.000",
            ]
        );
        let mut before = project();
        for op in serde_json::from_str::<Vec<Op>>(marked).unwrap() {
            apply(&mut before, &op).unwrap();
        }
        let mut edited = before.clone();
        let ops = r#"[{"op": "cut", "start": 4.5, "end": 6}, {"op": "set_marker", "id": "late", "note": "x"}]"#;
        for op in serde_json::from_str::<Vec<Op>>(ops).unwrap() {
            apply(&mut edited, &op).unwrap();
        }
        assert_eq!(
            diff(&before, &edited),
            [
                "~ b duration 6.0 -> 0.5",
                "+ b_2 (v1 4.500-8.500, x from 22.000)",
                "~ c..d (2 clips) moved -1.500s",
                "~ marker b_roll moved -1.500s",
                r#"~ marker late note default -> "x", moved -1.500s"#,
                "~ marker laugh trimmed away from clip b",
            ]
        );
        let text = crate::describe::overview(&resolve(&edited), None);
        assert!(
            text.contains("note \"rough cut\"\nv1 video note \"main\"\n  a  0.000-4.000  x 0.000-4.000 silent note \"shorter?\"\n")
                && text.contains(
                    "markers\n  hook_end  4.200 note \"hook ends\"\n  b_roll  8.500-11.500 note \"needs b-roll\"\n  late  11.500 note \"x\"\n  laugh  - on clip b (source 21.000), not on the timeline: trimmed away from clip b\n"
                ),
            "{text}"
        );
        let part = crate::describe::overview(&resolve(&edited), Some(0..150));
        assert!(
            part.ends_with("markers\n  hook_end  4.200 note \"hook ends\"\n"),
            "{part}"
        );
        let at = crate::describe::at(&resolve(&edited), 126);
        assert!(
            at.ends_with("marker  hook_end  4.200 note \"hook ends\"\n"),
            "{at}"
        );
        let clip = crate::describe::clip(&resolve(&before), "b").unwrap();
        assert!(
            clip.contains("marker    laugh  5.000 on clip b (source 21.000)\n"),
            "{clip}"
        );
        // Markers and notes change no frame.
        assert!(changed_frames(&resolve(&project()), &resolve(&before)).is_empty());
    }
}
