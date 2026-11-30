//! Markers: adding, changing and removing them, and moving them as the
//! time around them is taken out or opened up.

use super::lookup::{Scope, clip_mut, locate, scopes, unknown_composition, unknown_marker};
use super::{EPSILON, EditError, seconds, tidy};
use crate::marker::{self, At};
use crate::project::{Clip, Marker, Project};

/// `Ok` when `id` can name a new marker.
fn fresh_marker_id(project: &Project, id: &str) -> Result<(), EditError> {
    marker::valid_id(id).map_err(|problem| {
        EditError::new(format!("marker id {id:?} {problem}"))
            .hint("use letters, digits and _, e.g. hook_end; @id refers to it")
    })?;
    if marker::ids(project).contains(&id) {
        return Err(EditError::new(format!("marker {id:?} already exists"))
            .hint("pick another id, or move it with set_marker"));
    }
    Ok(())
}

fn check_marker_times(marker: &Marker) -> Result<(), EditError> {
    if !marker.at.is_finite() || marker.at < 0.0 {
        return Err(EditError::new(format!(
            "marker {} would be at {}, before the start",
            marker.id, marker.at
        )));
    }
    if !marker.duration.is_finite() || marker.duration < 0.0 {
        return Err(EditError::new(format!(
            "marker {}: duration {} is negative",
            marker.id, marker.duration
        ))
        .hint("0 marks a moment; a stretch runs from at to at + duration"));
    }
    Ok(())
}

/// Puts `marker` on `clip` at timeline seconds `at` (of the clip's own
/// timeline) for `duration`, in seconds of the clip's source.
fn anchor(clip: &Clip, marker: &mut Marker, at: f64, duration: f64) -> Result<(), EditError> {
    let local = at - clip.start;
    let fits = match duration > 0.0 {
        true => local >= -EPSILON && local + duration <= clip.duration + 1e-6,
        false => local >= -EPSILON && local < clip.duration - EPSILON,
    };
    if !fits {
        return Err(EditError::new(format!(
            "marker {} at {at:.3}{} is not inside clip {} ({:.3}-{:.3})",
            marker.id,
            match duration > 0.0 {
                true => format!("-{:.3}", at + duration),
                false => String::new(),
            },
            clip.id,
            clip.start,
            clip.end()
        ))
        .hint("a clip's marker marks a moment the clip shows; put it on the timeline instead (no clip)"));
    }
    let (a, b) = (clip.source_at(local), clip.source_at(local + duration));
    marker.at = tidy(a.min(b));
    marker.duration = tidy((b - a).abs());
    Ok(())
}

/// `add_marker`.
#[allow(clippy::too_many_arguments)]
pub(super) fn add_marker(
    project: &mut Project,
    id: &str,
    at: &At,
    duration: f64,
    note: Option<&str>,
    chapter: Option<&str>,
    clip: Option<&str>,
    composition: Option<&str>,
) -> Result<(), EditError> {
    fresh_marker_id(project, id)?;
    if clip.is_some() && composition.is_some() {
        return Err(
            EditError::new("a marker goes on a clip or on a composition, not both").hint(
                "a clip inside a composition carries its markers with it; name only the clip",
            ),
        );
    }
    let scope = match (clip, composition) {
        (Some(clip), _) => locate(project, clip)?.0,
        (None, Some(composition)) => {
            if !project.compositions.contains_key(composition) {
                return Err(unknown_composition(project, composition));
            }
            Some(composition.to_string())
        }
        (None, None) => None,
    };
    let at = seconds(project, scope.as_deref(), at)?;
    let mut marker = Marker {
        id: id.to_string(),
        at: tidy(at),
        duration: tidy(duration),
        note: note.map(str::to_string).filter(|note| !note.is_empty()),
        chapter: chapter
            .map(str::to_string)
            .filter(|title| !title.trim().is_empty()),
    };
    check_marker_times(&marker)?;
    match clip {
        Some(clip) => {
            let target = clip_mut(project, clip)?;
            anchor(target, &mut marker, at, duration)?;
            target.markers.push(marker);
        }
        None => markers_mut(project, &scope)?.push(marker),
    }
    Ok(())
}

/// `remove_marker`.
pub(super) fn remove_marker(project: &mut Project, id: &str) -> Result<(), EditError> {
    let markers = owner_of_marker(project, id)?;
    markers.retain(|marker| marker.id != id);
    Ok(())
}

/// `set_marker`.
pub(super) fn set_marker(
    project: &mut Project,
    id: &str,
    at: Option<&At>,
    duration: Option<f64>,
    note: Option<&str>,
    chapter: Option<&str>,
    rename: Option<&str>,
) -> Result<(), EditError> {
    if let Some(new) = rename.filter(|new| *new != id) {
        fresh_marker_id(project, new)?;
    }
    // Which timeline it is on, and which clip.
    let (scope, clip) = scopes(project)
        .into_iter()
        .find_map(|scope| {
            let (markers, tracks) = match &scope {
                None => (&project.markers, &project.tracks),
                Some(id) => {
                    let composition = &project.compositions[id];
                    (&composition.markers, &composition.tracks)
                }
            };
            if markers.iter().any(|marker| marker.id == id) {
                return Some((scope, None));
            }
            let clip = tracks
                .iter()
                .flat_map(|track| &track.clips)
                .find(|clip| clip.markers.iter().any(|marker| marker.id == id))?;
            Some((scope, Some(clip.clone())))
        })
        .ok_or_else(|| unknown_marker(project, id))?;
    let at = at
        .map(|at| seconds(project, scope.as_deref(), at))
        .transpose()?;
    let markers = owner_of_marker(project, id)?;
    let target = markers
        .iter_mut()
        .find(|marker| marker.id == id)
        .expect("found above");
    if at.is_some() || duration.is_some() {
        match &clip {
            None => {
                target.at = tidy(at.unwrap_or(target.at));
                target.duration = tidy(duration.unwrap_or(target.duration));
                check_marker_times(target)?;
            }
            Some(clip) => {
                // Where it is now, in timeline seconds of the clip.
                let (a, b) = (
                    clip.seconds_showing(target.at),
                    clip.seconds_showing(target.end()),
                );
                let at = at.unwrap_or(clip.start + a.min(b));
                let duration = duration.unwrap_or((b - a).abs());
                let mut moved = target.clone();
                moved.at = at;
                moved.duration = duration;
                check_marker_times(&moved)?;
                anchor(clip, &mut moved, at, duration)?;
                *target = moved;
            }
        }
    }
    if let Some(note) = note {
        target.note = (!note.is_empty()).then(|| note.to_string());
    }
    if let Some(title) = chapter {
        target.chapter = (!title.trim().is_empty()).then(|| title.to_string());
    }
    if let Some(new) = rename {
        target.id = new.to_string();
    }
    Ok(())
}

/// The list holding the marker `id`: a timeline's or a clip's.
fn owner_of_marker<'a>(
    project: &'a mut Project,
    id: &str,
) -> Result<&'a mut Vec<Marker>, EditError> {
    let has = |markers: &Vec<Marker>| markers.iter().any(|marker| marker.id == id);
    if !marker::ids(project).contains(&id) {
        return Err(unknown_marker(project, id));
    }
    if has(&project.markers) {
        return Ok(&mut project.markers);
    }
    let composition = project
        .compositions
        .iter()
        .find(|(_, composition)| has(&composition.markers))
        .map(|(name, _)| name.clone());
    if let Some(name) = composition {
        return Ok(&mut project.compositions.get_mut(&name).unwrap().markers);
    }
    Ok(project
        .all_tracks_mut()
        .flat_map(|track| &mut track.clips)
        .map(|clip| &mut clip.markers)
        .find(|markers| has(markers))
        .expect("its id is known"))
}

/// The markers of the timeline `scope`.
fn markers_mut<'a>(
    project: &'a mut Project,
    scope: &Scope,
) -> Result<&'a mut Vec<Marker>, EditError> {
    match scope {
        None => Ok(&mut project.markers),
        Some(id) if project.compositions.contains_key(id) => {
            Ok(&mut project.compositions.get_mut(id).unwrap().markers)
        }
        Some(id) => Err(unknown_composition(project, id)),
    }
}

/// Moves the markers of a timeline as taking `from..to` out of it does.
pub(super) fn ripple_markers(
    project: &mut Project,
    scope: &Scope,
    from: f64,
    to: f64,
    notes: &mut Vec<String>,
) {
    if let Ok(markers) = markers_mut(project, scope) {
        marker::close_gap(markers, from, to, notes);
    }
}

/// Moves the markers of a timeline as opening `length` seconds at `at` does.
pub(super) fn open_markers(project: &mut Project, scope: &Scope, at: f64, length: f64) {
    if let Ok(markers) = markers_mut(project, scope) {
        marker::open_gap(markers, at, length);
    }
}
