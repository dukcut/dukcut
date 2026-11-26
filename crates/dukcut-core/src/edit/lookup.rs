//! Finding what edits name: timelines, tracks and clips, and the errors
//! that list what exists when the name is unknown.

use super::EditError;
use crate::marker;
use crate::project::{Clip, Project, Track};

/// The timeline the track `id` is on.
pub(super) fn track_scope(project: &Project, id: &str) -> Result<Scope, EditError> {
    scopes(project)
        .into_iter()
        .find(|scope| lanes(project, scope).iter().any(|track| track.id == id))
        .ok_or_else(|| unknown_track(project, id))
}

/// `prefix2`, `prefix3`, … whichever is not taken yet.
pub(super) fn fresh_id(project: &Project, prefix: &str) -> String {
    let first = if prefix == "c" {
        project.clips().count() + 1
    } else {
        2
    };
    (first..)
        .map(|n| format!("{prefix}{n}"))
        .find(|id| project.clips().all(|(_, clip)| clip.id != *id))
        .unwrap()
}

/// A timeline with a time of its own: the project's (`None`) or that of
/// the composition named.
pub(super) type Scope = Option<String>;

pub(super) fn scopes(project: &Project) -> Vec<Scope> {
    std::iter::once(None)
        .chain(project.compositions.keys().cloned().map(Some))
        .collect()
}

pub(super) fn lanes<'a>(project: &'a Project, scope: &Scope) -> &'a [Track] {
    match scope {
        None => &project.tracks,
        Some(id) => project
            .compositions
            .get(id)
            .map_or(&[], |composition| &composition.tracks),
    }
}

pub(super) fn tracks_mut<'a>(
    project: &'a mut Project,
    scope: Option<&str>,
) -> Result<&'a mut Vec<Track>, EditError> {
    match scope {
        None => Ok(&mut project.tracks),
        Some(id) if project.compositions.contains_key(id) => {
            Ok(&mut project.compositions.get_mut(id).unwrap().tracks)
        }
        Some(id) => Err(unknown_composition(project, id)),
    }
}

/// The timeline a clip is on, and its track and place there.
pub(super) fn locate(project: &Project, id: &str) -> Result<(Scope, usize, usize), EditError> {
    scopes(project)
        .into_iter()
        .find_map(|scope| {
            lanes(project, &scope)
                .iter()
                .enumerate()
                .find_map(|(t, track)| {
                    track
                        .clips
                        .iter()
                        .position(|clip| clip.id == id)
                        .map(|c| (t, c))
                })
                .map(|(t, c)| (scope, t, c))
        })
        .ok_or_else(|| {
            let known: Vec<&str> = project.clips().map(|(_, clip)| clip.id.as_str()).collect();
            EditError::new(format!("no clip named {id:?}")).hint(format!("clips: {}", list(&known)))
        })
}

pub(super) fn clip_mut<'a>(project: &'a mut Project, id: &str) -> Result<&'a mut Clip, EditError> {
    let (scope, track, index) = locate(project, id)?;
    Ok(&mut tracks_mut(project, scope.as_deref())?[track].clips[index])
}

pub(super) fn take_clip(project: &mut Project, id: &str) -> Result<(Scope, Clip), EditError> {
    let (scope, track, index) = locate(project, id)?;
    let clip = tracks_mut(project, scope.as_deref())?[track]
        .clips
        .remove(index);
    Ok((scope, clip))
}

pub(super) fn track_mut<'a>(
    project: &'a mut Project,
    id: &str,
) -> Result<&'a mut Track, EditError> {
    if !project.all_tracks().any(|track| track.id == id) {
        return Err(unknown_track(project, id));
    }
    Ok(project
        .all_tracks_mut()
        .find(|track| track.id == id)
        .expect("just found"))
}

pub(super) fn unknown_track(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project
        .all_tracks()
        .map(|track| track.id.as_str())
        .collect();
    EditError::new(format!("no track named {id:?}")).hint(format!("tracks: {}", list(&known)))
}

pub(super) fn unknown_composition(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project.compositions.keys().map(String::as_str).collect();
    EditError::new(format!("no composition named {id:?}"))
        .hint(format!("compositions: {}", list(&known)))
}

pub(super) fn unknown_asset(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project.assets.keys().map(String::as_str).collect();
    EditError::new(format!("no asset named {id:?}")).hint(format!("assets: {}", list(&known)))
}

pub(super) fn list(names: &[&str]) -> String {
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

pub(super) fn unknown_marker(project: &Project, id: &str) -> EditError {
    let known = marker::ids(project);
    EditError::new(format!("no marker named {id:?}")).hint(format!("markers: {}", list(&known)))
}
