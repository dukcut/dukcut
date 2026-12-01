//! Compositions: adding, removing and setting them, and grouping clips
//! into one.

use serde_json::{Map, Value};

use std::collections::BTreeMap;

use super::lookup::{
    fresh_id, lanes, locate, track_mut, tracks_mut, unknown_composition, unknown_track,
};
use super::{EditError, merged, tidy};
use crate::project::{Clip, Composition, Project, Track, TrackKind};

/// `add_composition`.
pub(super) fn add_composition(
    project: &mut Project,
    id: &str,
    params: &BTreeMap<String, String>,
) -> Result<(), EditError> {
    if project.compositions.contains_key(id) {
        return Err(EditError::new(format!("composition {id:?} already exists"))
            .hint("pick another id, or remove_composition first"));
    }
    project.compositions.insert(
        id.to_string(),
        Composition {
            params: params.clone(),
            tracks: Vec::new(),
            markers: Vec::new(),
            note: None,
        },
    );
    Ok(())
}

/// `remove_composition`.
pub(super) fn remove_composition(project: &mut Project, id: &str) -> Result<(), EditError> {
    let users: Vec<&str> = project
        .clips()
        .filter(|(_, clip)| clip.composition.as_deref() == Some(id))
        .map(|(_, clip)| clip.id.as_str())
        .collect();
    if !users.is_empty() {
        return Err(EditError::new(format!(
            "composition {id:?} is played by {}",
            users.join(", ")
        ))
        .hint("remove those clips first"));
    }
    project
        .compositions
        .remove(id)
        .ok_or_else(|| unknown_composition(project, id))?;
    Ok(())
}

/// `set_composition`.
pub(super) fn set_composition(
    project: &mut Project,
    composition: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    if fields.contains_key("tracks") {
        return Err(
            EditError::new("a composition's tracks cannot be set this way")
                .hint("use the track and clip operations to change them"),
        );
    }
    let target = project
        .compositions
        .get(composition)
        .ok_or_else(|| unknown_composition(project, composition))?;
    let changed = merged(target, fields)
        .map_err(|error| EditError::new(format!("composition {composition}: {error}")))?;
    project
        .compositions
        .insert(composition.to_string(), changed);
    Ok(())
}

/// Moves `clips` into a new composition and leaves one clip playing it.
pub(super) fn group(
    project: &mut Project,
    clips: &[String],
    composition: &str,
    clip: Option<&str>,
    track: Option<&str>,
) -> Result<(), EditError> {
    if project.compositions.contains_key(composition) {
        return Err(
            EditError::new(format!("composition {composition:?} already exists"))
                .hint("pick another id for the group"),
        );
    }
    let Some(first) = clips.first() else {
        return Err(
            EditError::new("group names no clips").hint("list the ids of the clips to group")
        );
    };
    let scope = locate(project, first)?.0;
    for id in clips {
        if locate(project, id)?.0 != scope {
            return Err(EditError::new(format!(
                "clips {first} and {id} are not on the same timeline"
            ))
            .hint("group clips of the project, or clips of one composition"));
        }
        // Inside a composition they would only see its own clips.
        let found = project.clips().find(|(_, clip)| clip.id == *id);
        if let Some((_, clip)) = found.filter(|(_, clip)| {
            clip.adjustment.is_some() || clip.blend != crate::project::BlendMode::Normal
        }) {
            let what = match clip.adjustment {
                Some(_) => "is an adjustment clip, which changes".to_string(),
                None => format!("blends ({}) with", clip.blend.name()),
            };
            return Err(EditError::new(format!(
                "clip {id} {what} what is beneath it; in a group it would only see the group's own clips"
            ))
            .hint("leave it out of the group, on a track above the group's clip"));
        }
    }
    let id = match clip {
        Some(id) => id.to_string(),
        None if project.clips().all(|(_, clip)| clip.id != composition) => composition.to_string(),
        None => fresh_id(project, &format!("{composition}_")),
    };
    if project.clips().any(|(_, clip)| clip.id == id) {
        return Err(EditError::new(format!("clip {id:?} already exists")));
    }
    if let Some(track) = track
        && !lanes(project, &scope).iter().any(|lane| lane.id == track)
    {
        return Err(unknown_track(project, track)
            .hint("the group's clip goes on a track of the timeline its clips were on"));
    }
    let mut taken: Vec<String> = project.all_tracks().map(|track| track.id.clone()).collect();
    // One track of the composition for each track the clips were on, in
    // the same order, so they keep covering each other as they did.
    let mut inside: Vec<Track> = Vec::new();
    // The track each of them came from.
    let mut lanes_of: Vec<String> = Vec::new();
    let mut home = None;
    for lane in tracks_mut(project, scope.as_deref())? {
        let (moved, kept): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut lane.clips)
            .into_iter()
            .partition(|clip| clips.contains(&clip.id));
        lane.clips = kept;
        if moved.is_empty() {
            continue;
        }
        // The topmost of their tracks, a video one if any is.
        if lane.kind == TrackKind::Video
            || home
                .as_ref()
                .is_none_or(|(_, kind)| *kind != TrackKind::Video)
        {
            home = Some((lane.id.clone(), lane.kind));
        }
        let name = (1..)
            .map(|n| match n {
                1 => format!("{composition}_{}", lane.id),
                n => format!("{composition}_{}{n}", lane.id),
            })
            .find(|name| !taken.contains(name))
            .unwrap();
        taken.push(name.clone());
        lanes_of.push(lane.id.clone());
        inside.push(Track {
            id: name,
            kind: lane.kind,
            duck: None,
            // Kept for the tracks other than the one the group's clip goes
            // on, whose own processing goes on applying to them.
            audio: lane.audio.clone(),
            note: None,
            language: None,
            clips: moved,
        });
    }
    let grouped = || inside.iter().flat_map(|track| &track.clips);
    let start = grouped()
        .map(|clip| clip.start)
        .fold(f64::INFINITY, f64::min);
    let end = grouped().map(Clip::end).fold(0.0, f64::max);
    for clip in inside.iter_mut().flat_map(|track| &mut track.clips) {
        clip.start = tidy(clip.start - start);
    }
    let playing: Clip = serde_json::from_value(serde_json::json!({
        "id": id,
        "composition": composition,
        "start": tidy(start),
        "duration": tidy(end - start),
    }))
    .expect("a clip that plays a composition");
    let home = track.map(str::to_string).or(home.map(|(id, _)| id));
    let home = home.expect("the clips were on some track");
    for (inner, lane) in inside.iter_mut().zip(&lanes_of) {
        if *lane == home {
            inner.audio = Default::default();
        }
    }
    track_mut(project, &home)?.clips.push(playing);
    project.compositions.insert(
        composition.to_string(),
        Composition {
            params: BTreeMap::new(),
            tracks: inside,
            markers: Vec::new(),
            note: None,
        },
    );
    Ok(())
}
