//! Markers: named moments and stretches of a timeline, where they fall,
//! and the `@id` references that stand for their times.
//!
//! A marker of the project or of a composition sits at a time of that
//! timeline. A marker of a clip sits at a time of the clip's source (the
//! seconds of its `in`), so it follows the clip around and is only on the
//! timeline while the clip shows that moment.
//!
//! A reference is `@id`, the marker's start; `@id.end`, its end; either
//! with an offset in seconds, `@id+0.5` or `@id.end-1`. A range is
//! `START:END` with a number or a reference on each side, or `@id` alone
//! for a marker that spans a stretch.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Issue;
use crate::project::{Clip, Marker, Project, Track};

const EPSILON: f64 = 1e-9;

/// How deep compositions can play each other before giving up; a loop is
/// reported by validation.
const DEPTH: usize = 16;

/// A time in an edit operation: seconds, or a reference to a marker such
/// as `"@hook_end"`, `"@b_roll.end"` or `"@hook_end+0.5"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum At {
    Seconds(f64),
    Marker(String),
}

impl From<f64> for At {
    fn from(seconds: f64) -> Self {
        At::Seconds(seconds)
    }
}

/// A stretch of time in an edit operation: `[start, end]`, each seconds or
/// a marker reference, or a string: `"@id"` naming a marker that spans a
/// stretch, or `"START:END"` as on the command line (`"@intro:@outro"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Span {
    Pair([At; 2]),
    Marker(String),
}

/// A marker where it falls on one timeline.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Placed {
    pub id: String,
    /// Seconds on the timeline where it begins and ends (the same for a
    /// moment); `None` when it is not on the timeline, see `hidden`.
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// Whether it marks a stretch rather than a moment.
    pub span: bool,
    pub note: Option<String>,
    /// The title of the chapter it starts in the rendered file.
    pub chapter: Option<String>,
    /// The clip it is attached to, if it is a clip's.
    pub clip: Option<String>,
    /// For a clip's marker: its `at`, in seconds of the clip's source.
    pub source: Option<f64>,
    /// The composition it belongs to (itself or through its clip), when
    /// it is not this timeline's own.
    pub composition: Option<String>,
    /// The clips playing the compositions it is seen through on this
    /// timeline, outermost first.
    pub via: Vec<String>,
    /// Why it is not on the timeline.
    pub hidden: Option<String>,
}

impl Placed {
    /// `start` and `end`, when it is on the timeline.
    pub fn times(&self) -> Option<(f64, f64)> {
        Some((self.start?, self.end?))
    }
}

/// Every marker that has a place on one timeline: the project's (`None`)
/// or a composition's, its clips' markers and those of the compositions
/// it plays (each where it is first seen), in time order. On the
/// project's timeline, markers of compositions it never shows are listed
/// too, as hidden.
pub fn place(project: &Project, scope: Option<&str>) -> Vec<Placed> {
    let mut out = collect(project, scope, 0);
    if scope.is_none() {
        let mut known: Vec<String> = out.iter().map(|placed| placed.id.clone()).collect();
        for id in project.compositions.keys() {
            for mut placed in collect(project, Some(id), 0) {
                if known.contains(&placed.id) {
                    continue;
                }
                known.push(placed.id.clone());
                placed.composition = Some(id.clone());
                placed.start = None;
                placed.end = None;
                placed.via.clear();
                placed
                    .hidden
                    .get_or_insert_with(|| format!("composition {id} is not played here"));
                out.push(placed);
            }
        }
    }
    out.sort_by(|a, b| {
        let start = |placed: &Placed| placed.start.unwrap_or(f64::INFINITY);
        start(a).total_cmp(&start(b)).then(a.id.cmp(&b.id))
    });
    out
}

fn lanes<'p>(project: &'p Project, scope: Option<&str>) -> (&'p [Marker], &'p [Track]) {
    match scope {
        None => (&project.markers, &project.tracks),
        Some(id) => project
            .compositions
            .get(id)
            .map_or((&[], &[]), |composition| {
                (&composition.markers, &composition.tracks)
            }),
    }
}

fn collect(project: &Project, scope: Option<&str>, depth: usize) -> Vec<Placed> {
    let (markers, tracks) = lanes(project, scope);
    let mut out: Vec<Placed> = markers
        .iter()
        .map(|marker| Placed {
            id: marker.id.clone(),
            start: Some(marker.at),
            end: Some(marker.end()),
            span: marker.duration > 0.0,
            note: marker.note.clone(),
            chapter: marker.chapter.clone(),
            clip: None,
            source: None,
            composition: None,
            via: Vec::new(),
            hidden: None,
        })
        .collect();
    // Markers inside the compositions this timeline plays, each where it
    // is first seen.
    let mut nested: BTreeMap<String, Placed> = BTreeMap::new();
    for clip in tracks.iter().flat_map(|track| &track.clips) {
        out.extend(clip.markers.iter().map(|marker| on_clip(clip, marker)));
        let Some(composition) = &clip.composition else {
            continue;
        };
        if depth >= DEPTH {
            continue;
        }
        for inner in collect(project, Some(composition), depth + 1) {
            let shown = inner
                .times()
                .and_then(|(start, end)| through(clip, start, end, !inner.span));
            let placed = Placed {
                start: shown.map(|(start, _)| start),
                end: shown.map(|(_, end)| end),
                composition: inner.composition.clone().or(Some(composition.clone())),
                via: match shown {
                    Some(_) => std::iter::once(clip.id.clone())
                        .chain(inner.via.iter().cloned())
                        .collect(),
                    None => Vec::new(),
                },
                hidden: match shown {
                    Some(_) => None,
                    None => inner.hidden.clone().or_else(|| {
                        Some(format!(
                            "outside the part of composition {composition} that is played"
                        ))
                    }),
                },
                ..inner
            };
            let better =
                nested
                    .get(&placed.id)
                    .is_none_or(|known| match (known.start, placed.start) {
                        (None, Some(_)) => true,
                        (Some(a), Some(b)) => b < a,
                        _ => false,
                    });
            if better {
                nested.insert(placed.id.clone(), placed);
            }
        }
    }
    out.extend(nested.into_values());
    out
}

/// A clip's marker where the clip shows it, in the seconds of the clip's
/// timeline.
pub(crate) fn on_clip(clip: &Clip, marker: &Marker) -> Placed {
    let shown = through(clip, marker.at, marker.end(), marker.duration <= 0.0);
    Placed {
        id: marker.id.clone(),
        start: shown.map(|(start, _)| start),
        end: shown.map(|(_, end)| end),
        span: marker.duration > 0.0,
        note: marker.note.clone(),
        chapter: marker.chapter.clone(),
        clip: Some(clip.id.clone()),
        source: Some(marker.at),
        composition: None,
        via: Vec::new(),
        hidden: shown
            .is_none()
            .then(|| format!("trimmed away from clip {}", clip.id)),
    }
}

/// Where `clip` shows its source from `from` to `to` (a moment when
/// `point`), on its timeline: `None` when it does not show it.
fn through(clip: &Clip, from: f64, to: f64, point: bool) -> Option<(f64, f64)> {
    let (a, b) = (clip.seconds_showing(from), clip.seconds_showing(to));
    let (low, high) = (a.min(b), a.max(b));
    let length = clip.duration;
    let shown = match point {
        true => low >= -EPSILON && low < length - EPSILON,
        false => low < length - EPSILON && high > EPSILON,
    };
    shown.then(|| {
        (
            tidy(clip.start + low.max(0.0)),
            tidy(clip.start + high.min(length)),
        )
    })
}

/// The point of a clip's marker relative to its start, in timeline
/// seconds: what decides which part of a split clip it goes with.
pub(crate) fn offset_on(clip: &Clip, marker: &Marker) -> f64 {
    clip.seconds_showing(marker.at)
}

fn tidy(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

/// Problems with the markers of a project: ids, times and lengths.
pub fn issues(project: &Project) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut check = |marker: &Marker, path: String, on_clip: bool| {
        if let Err(problem) = valid_id(&marker.id) {
            issues.push(
                Issue::new(
                    "invalid_marker",
                    format!("{path}/id"),
                    format!("marker id {:?} {problem}", marker.id),
                )
                .hint("use letters, digits and _, e.g. hook_end"),
            );
        } else if seen.contains(&marker.id) {
            issues.push(
                Issue::new(
                    "duplicate_id",
                    format!("{path}/id"),
                    format!("marker id {:?} is already used", marker.id),
                )
                .hint("give every marker a unique id, those of compositions and clips included"),
            );
        } else {
            seen.push(marker.id.clone());
        }
        let what = match on_clip {
            true => "seconds of the clip's source, 0 or more",
            false => "seconds of the timeline, 0 or more",
        };
        if !marker.at.is_finite() || marker.at < 0.0 {
            issues.push(Issue::new(
                "invalid_time",
                format!("{path}/at"),
                format!("marker {}: at is {}, must be {what}", marker.id, marker.at),
            ));
        }
        if !marker.duration.is_finite() || marker.duration < 0.0 {
            issues.push(
                Issue::new(
                    "invalid_time",
                    format!("{path}/duration"),
                    format!(
                        "marker {}: duration is {}, must be 0 or more",
                        marker.id, marker.duration
                    ),
                )
                .hint("0 marks a moment; a stretch runs from at to at + duration"),
            );
        }
    };
    let mut timelines: Vec<(String, &[Marker], &[Track])> =
        vec![(String::new(), &project.markers, &project.tracks)];
    for (id, composition) in &project.compositions {
        timelines.push((
            format!("/compositions/{}", crate::timeline::pointer(id)),
            &composition.markers,
            &composition.tracks,
        ));
    }
    for (prefix, markers, tracks) in timelines {
        for (m, marker) in markers.iter().enumerate() {
            check(marker, format!("{prefix}/markers/{m}"), false);
        }
        for (t, track) in tracks.iter().enumerate() {
            for (c, clip) in track.clips.iter().enumerate() {
                for (m, marker) in clip.markers.iter().enumerate() {
                    check(
                        marker,
                        format!("{prefix}/tracks/{t}/clips/{c}/markers/{m}"),
                        true,
                    );
                }
            }
        }
    }
    issues
}

/// A chapter of the rendered file, in frames of the rendered stretch.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Chapter {
    /// First frame, and the frame after its last.
    pub start: i64,
    pub end: i64,
    pub title: String,
    /// The marker it starts at; `None` for the opening chapter added
    /// before the first marked one.
    pub marker: Option<String>,
}

/// The title of the chapter added before the first one when no marked
/// chapter starts at the beginning: players and sites such as YouTube
/// want the chapters to start at 0. A marker at 0 with a `chapter` title
/// takes its place.
pub const OPENING_CHAPTER: &str = "Intro";

/// The chapters of `frames` of `timeline`, counted from `frames.start`:
/// one at each marker with a `chapter` title that is on the timeline,
/// each running to the next or to the end. When none starts at the
/// beginning, one more comes first, titled [`OPENING_CHAPTER`]. Empty when no marker has a chapter title. A
/// chapter that starts before `frames` begins with it; two that start on
/// the same frame keep the first of them in time order.
pub fn chapters(timeline: &crate::Timeline, frames: &std::ops::Range<i64>) -> Vec<Chapter> {
    let fps = timeline.fps;
    let mut starts: Vec<(i64, String, Option<String>)> = Vec::new();
    for placed in &timeline.markers {
        let (Some(title), Some((start, _))) = (&placed.chapter, placed.times()) else {
            continue;
        };
        let title = title.trim();
        let frame = crate::Time::from_secs_f64(start).round_to_frame(fps);
        if title.is_empty() || frame >= timeline.frames {
            continue;
        }
        if starts.iter().any(|(known, ..)| *known == frame) {
            continue;
        }
        starts.push((frame, title.to_string(), Some(placed.id.clone())));
    }
    if starts.is_empty() {
        return Vec::new();
    }
    starts.sort_by_key(|(frame, ..)| *frame);
    if starts[0].0 > 0 {
        starts.insert(0, (0, OPENING_CHAPTER.to_string(), None));
    }
    let ends: Vec<i64> = (starts.iter().skip(1).map(|(frame, ..)| *frame))
        .chain([timeline.frames])
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .filter_map(|((start, title, marker), end)| {
            let (start, end) = (start.max(frames.start), end.min(frames.end));
            (start < end).then(|| Chapter {
                start: start - frames.start,
                end: end - frames.start,
                title,
                marker,
            })
        })
        .collect()
}

/// Whether `id` can name a marker: letters, digits and `_`.
pub fn valid_id(id: &str) -> Result<(), &'static str> {
    if id.is_empty() {
        return Err("is empty");
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("may only hold letters, digits and _");
    }
    Ok(())
}

/// Every marker id of the project.
pub fn ids(project: &Project) -> Vec<&str> {
    project
        .markers
        .iter()
        .chain(project.compositions.values().flat_map(|c| &c.markers))
        .chain(project.clips().flat_map(|(_, clip)| &clip.markers))
        .map(|marker| marker.id.as_str())
        .collect()
}

/// Why a time or range could not be read or found.
#[derive(Clone, Debug, PartialEq)]
pub struct RefError {
    pub message: String,
    pub hint: Option<String>,
}

impl RefError {
    fn new(message: impl Into<String>) -> Self {
        RefError {
            message: message.into(),
            hint: None,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl std::fmt::Display for RefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.hint {
            Some(hint) => write!(f, "{} ({hint})", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

/// A parsed `@id[.start|.end][+seconds|-seconds]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub id: String,
    /// Its end rather than its start.
    pub end: bool,
    pub offset: f64,
}

const SYNTAX: &str = "a time is seconds (12.5) or a marker: @id, @id.end, @id+0.5, @id.end-1";

/// Reads a reference; `None` when `text` does not start with `@`.
pub fn reference(text: &str) -> Option<Result<Reference, RefError>> {
    let rest = text.trim().strip_prefix('@')?;
    let length = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (id, mut rest) = rest.split_at(length);
    let bad = || {
        Some(Err(
            RefError::new(format!("{text:?} is not a time")).hint(SYNTAX)
        ))
    };
    if id.is_empty() {
        return bad();
    }
    let mut end = false;
    if let Some(after) = rest.strip_prefix(".end") {
        (end, rest) = (true, after);
    } else if let Some(after) = rest.strip_prefix(".start") {
        rest = after;
    }
    let offset = match rest.chars().next() {
        None => 0.0,
        Some('+' | '-') => match rest[1..].parse::<f64>() {
            Ok(value) if value.is_finite() && !rest[1..].starts_with(['+', '-']) => {
                if rest.starts_with('-') { -value } else { value }
            }
            _ => return bad(),
        },
        Some(_) => return bad(),
    };
    Some(Ok(Reference {
        id: id.to_string(),
        end,
        offset,
    }))
}

/// The marker named `id` among `placed`, on the timeline.
fn find<'a>(placed: &'a [Placed], id: &str) -> Result<&'a Placed, RefError> {
    let Some(found) = placed.iter().find(|placed| placed.id == id) else {
        let known: Vec<&str> = placed.iter().map(|placed| placed.id.as_str()).collect();
        let known = match known.is_empty() {
            true => "none".to_string(),
            false => known.join(", "),
        };
        return Err(
            RefError::new(format!("no marker named {id:?} on this timeline"))
                .hint(format!("markers: {known}")),
        );
    };
    if let Some(why) = &found.hidden {
        return Err(
            RefError::new(format!("marker {id} is not on the timeline: {why}")).hint(
                match &found.clip {
                    Some(clip) => format!(
                        "extend clip {clip} to show it again (trim with a negative head or tail), or remove the marker"
                    ),
                    None => "use a marker that is on the timeline (`dukcut markers` lists them)"
                        .to_string(),
                },
            ),
        );
    }
    Ok(found)
}

/// The seconds a time stands for: a number as it is, a reference where its
/// marker is among `placed`.
pub fn seconds(text: &str, placed: &[Placed]) -> Result<f64, RefError> {
    match reference(text) {
        None => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| RefError::new(format!("{text:?} is not a time")).hint(SYNTAX)),
        Some(parsed) => {
            let parsed = parsed?;
            let found = find(placed, &parsed.id)?;
            let (start, end) = found.times().expect("found markers are on the timeline");
            let time = tidy(if parsed.end { end } else { start } + parsed.offset);
            if time < -EPSILON {
                return Err(RefError::new(format!(
                    "{text} is {time:.3}, before the start of the timeline"
                )));
            }
            Ok(time.max(0.0))
        }
    }
}

/// Like [`seconds`], for a time of an edit operation.
pub fn at_seconds(at: &At, placed: &[Placed]) -> Result<f64, RefError> {
    match at {
        At::Seconds(seconds) => Ok(*seconds),
        At::Marker(text) if text.trim_start().starts_with('@') => seconds(text, placed),
        At::Marker(text) => Err(RefError::new(format!(
            "{text:?} is not a time: a marker reference starts with @"
        ))
        .hint(SYNTAX)),
    }
}

/// The `(start, end)` a range stands for: `START:END`, each a number or a
/// reference, or `@id` alone for a marker that spans a stretch.
pub fn range(text: &str, placed: &[Placed]) -> Result<(f64, f64), RefError> {
    let syntax = "a range is START:END in seconds (2.5:10), with markers (@intro:@outro, @a:@a.end+1), or @id for a marker that spans a stretch";
    let (start, end) = match text.split_once(':') {
        Some((start, end)) => (
            seconds(start, placed).map_err(|error| error.hint(syntax))?,
            seconds(end, placed).map_err(|error| error.hint(syntax))?,
        ),
        None => match reference(text) {
            Some(parsed) => {
                let parsed = parsed?;
                if parsed.end || parsed.offset != 0.0 {
                    return Err(
                        RefError::new(format!("{text:?} is one time, not a range")).hint(syntax)
                    );
                }
                let found = find(placed, &parsed.id)?;
                if !found.span {
                    return Err(RefError::new(format!(
                        "marker {} marks a moment, not a stretch",
                        found.id
                    ))
                    .hint(format!(
                        "use @{0}:@other, or @{0}-1:@{0}+1 for the seconds around it",
                        found.id
                    )));
                }
                found.times().expect("found markers are on the timeline")
            }
            None => return Err(RefError::new(format!("{text:?} is not a range")).hint(syntax)),
        },
    };
    if !(0.0 <= start && start < end) {
        return Err(RefError::new(format!(
            "range {text} is {start:.3}-{end:.3}, which is empty or backwards"
        ))
        .hint(syntax));
    }
    Ok((start, end))
}

/// Like [`range`], for a range of an edit operation.
pub fn span_seconds(span: &Span, placed: &[Placed]) -> Result<(f64, f64), RefError> {
    match span {
        Span::Pair([start, end]) => Ok((at_seconds(start, placed)?, at_seconds(end, placed)?)),
        Span::Marker(text) => range(text, placed),
    }
}

/// Moves the markers of a timeline as an edit that takes `from..to` out of
/// it and closes the gap: later ones move earlier, a moment inside the
/// stretch goes to `from`, and a stretch loses what it had inside it.
/// What a marker lost is said in `notes`.
pub(crate) fn close_gap(markers: &mut [Marker], from: f64, to: f64, notes: &mut Vec<String>) {
    let removed = to - from;
    let map = |t: f64| {
        if t <= from + EPSILON {
            t
        } else if t >= to - EPSILON {
            t - removed
        } else {
            from
        }
    };
    for marker in markers {
        let (start, end) = (map(marker.at), map(marker.end()));
        let inside = |t: f64| from + EPSILON < t && t < to - EPSILON;
        if marker.duration <= 0.0 {
            if inside(marker.at) {
                notes.push(format!(
                    "marker {} was inside the removed {from:.3}-{to:.3}: it is now at {from:.3}, where the cut is",
                    marker.id
                ));
            }
        } else if end - start < marker.duration - EPSILON {
            match end - start <= EPSILON {
                true => notes.push(format!(
                    "marker {} lay inside the removed {from:.3}-{to:.3}: it is now a moment at {from:.3}, where the cut is",
                    marker.id
                )),
                false => notes.push(format!(
                    "marker {} lost {:.3}s to the removed {from:.3}-{to:.3}: it now spans {:.3}-{:.3}",
                    marker.id,
                    marker.duration - (end - start),
                    tidy(start),
                    tidy(end)
                )),
            }
        }
        marker.at = tidy(start);
        marker.duration = tidy((end - start).max(0.0));
    }
}

/// Moves the markers of a timeline as an edit that opens `length` seconds
/// at `at`: those from `at` on move later, a stretch across it grows.
pub(crate) fn open_gap(markers: &mut [Marker], at: f64, length: f64) {
    for marker in markers {
        if marker.at >= at - EPSILON {
            marker.at = tidy(marker.at + length);
        } else if marker.end() > at + EPSILON {
            marker.duration = tidy(marker.duration + length);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(json_tracks: &str, markers: &str) -> Project {
        Project::parse(&format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                "assets": {{"x": {{"path": "x.mp4"}}}},
                "markers": [{markers}],
                "tracks": [{json_tracks}]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn chapters_start_at_their_markers_and_cover_the_whole_timeline() {
        let chapters = |markers: &str, frames: std::ops::Range<i64>| {
            let project = Project::parse(&format!(
                r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30}},
                    "markers": [{markers}],
                    "tracks": [{{"id": "v", "kind": "video", "clips": [{{"id": "s", "start": 0,
                        "duration": 10, "shape": {{"size": [1, 1]}},
                        "markers": [{{"id": "inside", "at": 6, "chapter": "From the clip"}}]}}]}}]}}"#
            ))
            .unwrap();
            let timeline = crate::resolve(&project, std::path::Path::new("."), &mut |_| {
                Err("no media".into())
            })
            .unwrap();
            chapters(&timeline, &frames)
                .into_iter()
                .map(|chapter| (chapter.start, chapter.end, chapter.title, chapter.marker))
                .collect::<Vec<_>>()
        };
        let some = |id: &str| Some(id.to_string());
        // The same frame twice keeps the first; past the end and empty
        // titles are not chapters; a clip's marker is one where it shows.
        let marked = r#"{"id": "four", "at": 4, "chapter": "Four"},
            {"id": "again", "at": 4.01, "chapter": "Same frame"},
            {"id": "blank", "at": 5, "chapter": " "},
            {"id": "late", "at": 12, "chapter": "Too late"},
            {"id": "plain", "at": 8}"#;
        assert_eq!(
            chapters(marked, 0..300),
            [
                (0, 120, "Intro".into(), None),
                (120, 180, "Four".into(), some("four")),
                (180, 300, "From the clip".into(), some("inside")),
            ]
        );
        // A marked chapter at 0 takes the opening's place; a range is
        // counted from its start.
        let at_zero = format!(r#"{{"id": "start", "at": 0, "chapter": "Start"}}, {marked}"#);
        assert_eq!(
            chapters(&at_zero, 0..300)[0],
            (0, 120, "Start".into(), some("start"))
        );
        assert_eq!(
            chapters(&at_zero, 150..210),
            [
                (0, 30, "Four".into(), some("four")),
                (30, 60, "From the clip".into(), some("inside"))
            ]
        );
        // The clip's own marker alone makes chapters: the opening and its.
        assert_eq!(chapters(r#"{"id": "plain", "at": 8}"#, 0..300).len(), 2);
    }

    #[test]
    fn references_read_ids_ends_and_offsets() {
        let read = |text: &str| reference(text).unwrap();
        assert_eq!(
            read("@hook_end").unwrap(),
            Reference {
                id: "hook_end".into(),
                end: false,
                offset: 0.0
            }
        );
        assert_eq!(
            read("@b_roll.end-0.5").unwrap(),
            Reference {
                id: "b_roll".into(),
                end: true,
                offset: -0.5
            }
        );
        assert_eq!(read("@a.start+2").unwrap().offset, 2.0);
        assert!(reference("12.5").is_none());
        for bad in ["@", "@a+", "@a.middle", "@a+-1", "@a b", "@a+x"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn times_and_ranges_resolve_against_the_markers_and_name_what_exists() {
        let p = project(
            r#"{"id": "v", "kind": "video", "clips": [{"id": "a", "asset": "x", "start": 0, "duration": 20}]}"#,
            r#"{"id": "hook_end", "at": 4.2, "note": "hook ends"}, {"id": "b_roll", "at": 10, "duration": 6}"#,
        );
        let placed = place(&p, None);
        assert_eq!(seconds("@hook_end", &placed).unwrap(), 4.2);
        assert_eq!(seconds("@hook_end+0.5", &placed).unwrap(), 4.7);
        assert_eq!(seconds("@b_roll.end", &placed).unwrap(), 16.0);
        assert_eq!(seconds(" 3 ", &placed).unwrap(), 3.0);
        assert_eq!(range("@b_roll", &placed).unwrap(), (10.0, 16.0));
        assert_eq!(range("@hook_end:@b_roll", &placed).unwrap(), (4.2, 10.0));
        assert_eq!(range("1:@hook_end-1", &placed).unwrap(), (1.0, 3.2));
        let unknown = seconds("@outro", &placed).unwrap_err();
        assert_eq!(
            unknown.message,
            r#"no marker named "outro" on this timeline"#
        );
        assert_eq!(unknown.hint.as_deref(), Some("markers: hook_end, b_roll"));
        let point = range("@hook_end", &placed).unwrap_err();
        assert!(point.message.contains("marks a moment"), "{point:?}");
        assert!(range("@b_roll:@hook_end", &placed).is_err());
        assert!(seconds("@hook_end-5", &placed).is_err());
        assert!(seconds("soon", &placed).is_err());
        assert_eq!(
            span_seconds(&Span::Marker("@b_roll".into()), &placed).unwrap(),
            (10.0, 16.0)
        );
        assert_eq!(
            span_seconds(
                &Span::Pair([At::Seconds(1.0), At::Marker("@hook_end".into())]),
                &placed
            )
            .unwrap(),
            (1.0, 4.2)
        );
        assert!(at_seconds(&At::Marker("hook_end".into()), &placed).is_err());
    }

    #[test]
    fn markers_are_validated() {
        let p = project(
            r#"{"id": "v", "kind": "video", "clips": [{"id": "a", "asset": "x", "start": 0, "duration": 2,
                "markers": [{"id": "dup", "at": -1}]}]}"#,
            r#"{"id": "dup", "at": 1}, {"id": "bad-id", "at": 1}, {"id": "neg", "at": -2, "duration": -1}"#,
        );
        let found: Vec<(&str, String)> = issues(&p)
            .into_iter()
            .map(|issue| (issue.code, issue.path))
            .collect();
        assert_eq!(
            found,
            [
                ("invalid_marker", "/markers/1/id".to_string()),
                ("invalid_time", "/markers/2/at".to_string()),
                ("invalid_time", "/markers/2/duration".to_string()),
                ("duplicate_id", "/tracks/0/clips/0/markers/0/id".to_string()),
                ("invalid_time", "/tracks/0/clips/0/markers/0/at".to_string()),
            ]
        );
    }

    /// Where the clip marker `m` (at `at` seconds of the source) of a clip
    /// with `fields` falls on the timeline.
    fn clip_marker(fields: &str, at: f64) -> Option<(f64, f64)> {
        let p = project(
            &format!(
                r#"{{"id": "v", "kind": "video", "clips": [{{"id": "a", "asset": "x", "start": 10, {fields},
                    "markers": [{{"id": "m", "at": {at}}}]}}]}}"#
            ),
            "",
        );
        place(&p, None)[0].times()
    }

    #[test]
    fn clip_markers_are_where_the_clip_shows_their_moment() {
        // in 20, 4 s long: shows 20-24 at 10-14.
        assert_eq!(
            clip_marker(r#""in": 20, "duration": 4"#, 21.0),
            Some((11.0, 11.0))
        );
        assert_eq!(clip_marker(r#""in": 20, "duration": 4"#, 19.0), None);
        assert_eq!(clip_marker(r#""in": 20, "duration": 4"#, 24.0), None);
        // Twice as fast: 20-28; half as fast: 20-22.
        let fast = r#""in": 20, "duration": 4, "speed": 2"#;
        assert_eq!(clip_marker(fast, 26.0), Some((13.0, 13.0)));
        let slow = r#""in": 20, "duration": 4, "speed": 0.5"#;
        assert_eq!(clip_marker(slow, 21.0), Some((12.0, 12.0)));
        assert_eq!(clip_marker(slow, 23.0), None);
        // Backwards: 24 at its start, down to 20 at its end.
        let back = r#""in": 20, "duration": 4, "speed": -1"#;
        assert_eq!(clip_marker(back, 23.0), Some((11.0, 11.0)));
        // A freeze frame counts from its in at speed 1.
        assert_eq!(
            clip_marker(r#""in": 20, "duration": 4, "speed": 0"#, 21.0),
            Some((11.0, 11.0))
        );
    }

    #[test]
    fn markers_inside_compositions_are_where_they_are_first_seen() {
        let p = Project::parse(
            r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
                "compositions": {"title": {"markers": [{"id": "pop", "at": 1}, {"id": "late", "at": 9}],
                    "tracks": [{"id": "t", "kind": "video", "clips": [
                        {"id": "band", "shape": {}, "start": 0, "duration": 3, "markers": [{"id": "inner", "at": 2}]}]}]},
                  "unused": {"markers": [{"id": "lost", "at": 0}],
                    "tracks": [{"id": "u", "kind": "video", "clips": [{"id": "dot", "shape": {}, "start": 0, "duration": 1}]}]}},
                "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "t1", "composition": "title", "start": 5, "in": 1.5, "duration": 1.5},
                    {"id": "t2", "composition": "title", "start": 10, "duration": 3}]}]}"#,
        )
        .unwrap();
        let placed = place(&p, None);
        let find = |id: &str| placed.iter().find(|p| p.id == id).unwrap();
        // pop (1) is cut off by t1, which starts at 1.5: t2 shows it at 11.
        assert_eq!(find("pop").times(), Some((11.0, 11.0)));
        assert_eq!(find("pop").via, ["t2"]);
        assert_eq!(find("inner").times(), Some((5.5, 5.5)));
        assert_eq!(
            (find("inner").via.clone(), find("inner").clip.clone()),
            (vec!["t1".to_string()], Some("band".to_string()))
        );
        assert!(find("late").hidden.is_some());
        assert_eq!(find("lost").composition.as_deref(), Some("unused"));
        assert!(
            find("lost")
                .hidden
                .as_deref()
                .unwrap()
                .contains("not played")
        );
        // In the composition's own time.
        let own = place(&p, Some("title"));
        assert_eq!(
            own.iter().find(|p| p.id == "inner").unwrap().times(),
            Some((2.0, 2.0))
        );
    }

    fn moved(markers: &str, from: f64, to: f64) -> (Vec<(String, f64, f64)>, Vec<String>) {
        let mut markers: Vec<Marker> = serde_json::from_str(markers).unwrap();
        let mut notes = Vec::new();
        close_gap(&mut markers, from, to, &mut notes);
        (
            markers
                .into_iter()
                .map(|m| (m.id, m.at, m.duration))
                .collect(),
            notes,
        )
    }

    #[test]
    fn closing_a_gap_moves_shortens_and_collapses_markers() {
        let (after, notes) = moved(
            r#"[{"id": "before", "at": 1}, {"id": "edge", "at": 4}, {"id": "inside", "at": 5},
                {"id": "end", "at": 6}, {"id": "after", "at": 8},
                {"id": "over_start", "at": 3, "duration": 2}, {"id": "over_end", "at": 5, "duration": 3},
                {"id": "across", "at": 2, "duration": 6}, {"id": "within", "at": 4.5, "duration": 1},
                {"id": "later", "at": 7, "duration": 1}]"#,
            4.0,
            6.0,
        );
        let expect: Vec<(String, f64, f64)> = [
            ("before", 1.0, 0.0),
            ("edge", 4.0, 0.0),
            ("inside", 4.0, 0.0),
            ("end", 4.0, 0.0),
            ("after", 6.0, 0.0),
            ("over_start", 3.0, 1.0),
            ("over_end", 4.0, 2.0),
            ("across", 2.0, 4.0),
            ("within", 4.0, 0.0),
            ("later", 5.0, 1.0),
        ]
        .into_iter()
        .map(|(id, at, d)| (id.to_string(), at, d))
        .collect();
        assert_eq!(after, expect);
        assert_eq!(notes.len(), 5, "{notes:#?}");
        assert!(notes[0].starts_with("marker inside was inside the removed 4.000-6.000"));
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("marker within lay inside"))
        );
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("marker across lost 2.000s"))
        );

        let mut markers: Vec<Marker> = serde_json::from_str(
            r#"[{"id": "a", "at": 1}, {"id": "b", "at": 3}, {"id": "c", "at": 2, "duration": 2}]"#,
        )
        .unwrap();
        open_gap(&mut markers, 3.0, 1.5);
        let after: Vec<(f64, f64)> = markers.iter().map(|m| (m.at, m.duration)).collect();
        assert_eq!(after, [(1.0, 0.0), (4.5, 0.0), (2.0, 3.5)]);
    }
}
