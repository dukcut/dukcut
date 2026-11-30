//! Cuts: taking time ranges out of the project's timeline.

use std::collections::{BTreeSet, HashMap};

use super::lookup::fresh_id;
use super::{EPSILON, EditError, seconds, tidy};
use crate::marker::{self, At, Span};
use crate::project::Project;

/// `cut`.
pub(super) fn cut_between(
    project: &mut Project,
    start: &At,
    end: &At,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let (start, end) = (seconds(project, None, start)?, seconds(project, None, end)?);
    if !(0.0 <= start && start < end) {
        return Err(EditError::new(format!(
            "cut range {start}..{end} is empty or negative"
        )));
    }
    cut(project, start, end, notes);
    Ok(())
}

/// `cut_ranges`.
pub(super) fn cut_ranges(
    project: &mut Project,
    ranges: &[Span],
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    if ranges.is_empty() {
        return Err(EditError::new("cut_ranges needs at least one range")
            .hint(r#"ranges: [[12.4, 12.9], [30.1, 30.6]]"#));
    }
    let placed = marker::place(project, None);
    let ranges = ranges
        .iter()
        .map(|span| marker::span_seconds(span, &placed).map(|(a, b)| [a, b]))
        .collect::<Result<Vec<[f64; 2]>, _>>()?;
    cut_seconds(project, &ranges, notes)
}

/// `cut_ranges` of ranges already in seconds of the project's timeline.
pub(super) fn cut_seconds(
    project: &mut Project,
    ranges: &[[f64; 2]],
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    if let Some([start, end]) = ranges.iter().find(|[start, end]| {
        !(start.is_finite() && end.is_finite() && 0.0 <= *start && start < end)
    }) {
        return Err(
            EditError::new(format!("cut range {start}..{end} is empty or negative"))
                .hint("each range is [start, end] with start before end"),
        );
    }
    let mut sorted = ranges.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut joined: Vec<[f64; 2]> = Vec::new();
    for [start, end] in sorted {
        match joined.last_mut() {
            Some(last) if start <= last[1] + EPSILON => last[1] = last[1].max(end),
            _ => joined.push([start, end]),
        }
    }
    // From the last: a cut moves only what comes after it.
    let mut made = Vec::new();
    for [start, end] in joined.into_iter().rev() {
        made.extend(cut(project, start, end, notes));
    }
    name_in_order(project, &made);
    Ok(())
}

/// Cutting from the last range, the pieces a clip is cut into got their
/// ids from the last one back (`main, main_3, main_2`). Gives the same ids
/// to the same pieces in timeline order instead (`main, main_2, main_3`).
/// `made` is every `(original, new id)`, in the order the ids were made.
fn name_in_order(project: &mut Project, made: &[(String, String)]) {
    let start = |id: &str| {
        project
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .find(|clip| clip.id == id)
            .map(|clip| clip.start)
    };
    let originals: BTreeSet<&str> = made.iter().map(|(original, _)| original.as_str()).collect();
    let mut renamed = HashMap::new();
    for original in originals {
        let names: Vec<&str> = made
            .iter()
            .filter(|(from, _)| from == original)
            .map(|(_, id)| id.as_str())
            .collect();
        // A caption piece left without words is gone.
        let mut pieces: Vec<(f64, &str)> = names
            .iter()
            .filter_map(|id| Some((start(id)?, *id)))
            .collect();
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        for ((_, piece), name) in pieces.into_iter().zip(names) {
            if piece != name {
                renamed.insert(piece.to_owned(), name.to_owned());
            }
        }
    }
    for clip in project.tracks.iter_mut().flat_map(|track| &mut track.clips) {
        if let Some(name) = renamed.get(&clip.id) {
            clip.id = name.clone();
        }
    }
}

/// Deletes `from..to` from every track of the project and closes the gap.
/// Returns the clips cut in two, each as its id and the new id of its
/// second piece.
fn cut(
    project: &mut Project,
    from: f64,
    to: f64,
    notes: &mut Vec<String>,
) -> Vec<(String, String)> {
    let removed = to - from;
    let mut split_off = Vec::new();
    for (index, track) in project.tracks.iter_mut().enumerate() {
        track
            .clips
            .retain(|clip| !(clip.start >= from - EPSILON && clip.end() <= to + EPSILON));
        for clip in &mut track.clips {
            let (start, end) = (clip.start, clip.end());
            if end <= from + EPSILON {
                continue;
            } else if start >= to - EPSILON {
                clip.start = tidy(start - removed);
            } else if start < from && end > to {
                // The cut falls inside the clip: keep both sides. Markers
                // after the cut go with the second; those inside it stay,
                // trimmed away, with the first.
                let whole = clip.clone();
                (clip.markers, _) = whole
                    .markers
                    .iter()
                    .cloned()
                    .partition(|m| marker::offset_on(&whole, m) < to - start - EPSILON);
                let mut rest = clip.clone();
                rest.markers = whole
                    .markers
                    .iter()
                    .filter(|m| !clip.markers.contains(m))
                    .cloned()
                    .collect();
                rest.start = tidy(from);
                rest.source_in = tidy(clip.in_after_trim(to - start, 0.0));
                if clip.reversed() {
                    clip.source_in = tidy(clip.in_after_trim(0.0, end - from));
                }
                rest.duration = tidy(end - to);
                rest.shift_keys(-(to - start));
                rest.keep_words();
                rest.transition = None;
                rest.audio.crossfade = 0.0;
                rest.audio.split = 0.0;
                rest.fade_in = 0.0;
                rest.fade_out = rest.fade_out.min(rest.duration);
                clip.duration = tidy(from - start);
                clip.keep_words();
                clip.fade_out = 0.0;
                clip.fade_in = clip.fade_in.min(clip.duration);
                split_off.push((index, clip.id.clone(), rest));
            } else if start < from {
                if clip.reversed() {
                    clip.source_in = tidy(clip.in_after_trim(0.0, end - from));
                }
                clip.duration = tidy(from - start);
                clip.keep_words();
                clip.fade_out = 0.0;
                clip.fade_in = clip.fade_in.min(clip.duration);
            } else {
                clip.source_in = tidy(clip.in_after_trim(to - start, 0.0));
                clip.duration = tidy(end - to);
                clip.start = tidy(from);
                clip.shift_keys(-(to - start));
                clip.keep_words();
                clip.fade_in = 0.0;
                clip.fade_out = clip.fade_out.min(clip.duration);
            }
        }
    }
    let mut made = Vec::new();
    for (index, original, mut rest) in split_off {
        rest.id = fresh_id(project, &format!("{original}_"));
        made.push((original.clone(), rest.id.clone()));
        let clips = &mut project.tracks[index].clips;
        let after = clips.iter().position(|clip| clip.id == original).unwrap() + 1;
        clips.insert(after, rest);
    }
    // A caption whose words were all cut away has nothing left to show.
    for track in &mut project.tracks {
        track.clips.retain_mut(|clip| clip.keep_words());
    }
    marker::close_gap(&mut project.markers, from, to, notes);
    made
}
