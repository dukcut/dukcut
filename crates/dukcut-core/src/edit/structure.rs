//! What a project holds besides its clips: assets, tracks and its own
//! fields.

use serde_json::{Map, Value};

use super::lookup::{lanes, scopes, track_mut, tracks_mut, unknown_asset, unknown_track};
use super::{EditError, merged};
use crate::FrameRate;
use crate::project::{Asset, CheckSettings, Metadata, Project, Track, TrackKind};

/// `add_asset`.
pub(super) fn add_asset(
    project: &mut Project,
    id: &str,
    path: &str,
    transcript: Option<&str>,
    fps: Option<FrameRate>,
    url: Option<&str>,
    sha256: Option<&str>,
) -> Result<(), EditError> {
    if project.assets.contains_key(id) {
        return Err(EditError::new(format!("asset {id:?} already exists"))
            .hint("pick another id, or remove_asset first"));
    }
    if path.is_empty() && url.is_none() {
        return Err(EditError::new(format!("asset {id:?} needs a path or a url"))
            .hint("give the file's path, relative to the project file, or a url for `dukcut fetch` to download"));
    }
    project.assets.insert(
        id.to_string(),
        Asset {
            svg_layer: None,
            path: path.to_string(),
            transcript: transcript.map(str::to_string),
            fps,
            url: url.map(str::to_string),
            sha256: sha256.map(str::to_string),
            fingerprint: None,
        },
    );
    Ok(())
}

/// `set_asset`.
pub(super) fn set_asset(
    project: &mut Project,
    id: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    if fields.contains_key("id") {
        return Err(EditError::new("an asset's id cannot be set this way")
            .hint("add_asset under the new id, move the clips to it, then remove_asset"));
    }
    let target = project
        .assets
        .get(id)
        .ok_or_else(|| unknown_asset(project, id))?;
    let changed =
        merged(target, fields).map_err(|error| EditError::new(format!("asset {id}: {error}")))?;
    project.assets.insert(id.to_string(), changed);
    Ok(())
}

/// `remove_asset`.
pub(super) fn remove_asset(project: &mut Project, id: &str) -> Result<(), EditError> {
    let users: Vec<&str> = project
        .clips()
        .filter(|(_, clip)| clip.asset.as_deref() == Some(id))
        .map(|(_, clip)| clip.id.as_str())
        .collect();
    if !users.is_empty() {
        return Err(
            EditError::new(format!("asset {id:?} is used by {}", users.join(", ")))
                .hint("remove those clips first"),
        );
    }
    project
        .assets
        .remove(id)
        .ok_or_else(|| unknown_asset(project, id))?;
    Ok(())
}

/// `add_track`.
pub(super) fn add_track(
    project: &mut Project,
    id: &str,
    kind: TrackKind,
    index: Option<usize>,
    composition: Option<&str>,
) -> Result<(), EditError> {
    if project.all_tracks().any(|track| track.id == id) {
        return Err(EditError::new(format!("track {id:?} already exists"))
            .hint("track ids are unique across the project and its compositions"));
    }
    let tracks = tracks_mut(project, composition)?;
    let index = index.unwrap_or(tracks.len()).min(tracks.len());
    tracks.insert(
        index,
        Track {
            id: id.to_string(),
            kind,
            duck: None,
            audio: Default::default(),
            note: None,
            language: None,
            clips: Vec::new(),
        },
    );
    Ok(())
}

/// `remove_track`: the track, its clips, and any ducking under it.
pub(super) fn remove_track(project: &mut Project, id: &str) -> Result<(), EditError> {
    let scope = scopes(project)
        .into_iter()
        .find(|scope| lanes(project, scope).iter().any(|track| track.id == id))
        .ok_or_else(|| unknown_track(project, id))?;
    // Its clips would show where they were only a matte.
    if let Some(user) = lanes(project, &scope)
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.matte.as_ref().is_some_and(|matte| matte.track == id))
    {
        return Err(
            EditError::new(format!("track {id} is the matte of clip {}", user.id)).hint(format!(
                "first set matte of clip {} to null, or remove that clip",
                user.id
            )),
        );
    }
    tracks_mut(project, scope.as_deref())?.retain(|track| track.id != id);
    // Other tracks stop ducking under it.
    for track in &mut project.tracks {
        if let Some(duck) = &mut track.duck {
            duck.under.retain(|under| under != id);
            if duck.under.is_empty() {
                track.duck = None;
            }
        }
    }
    Ok(())
}

/// `set_track`.
pub(super) fn set_track(
    project: &mut Project,
    track: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    if let Some(name) = ["id", "clips"]
        .iter()
        .find(|name| fields.contains_key(**name))
    {
        let hint = match *name {
            "id" => "ids are how edits and duck.under find the track",
            _ => "use the clip operations to change clips",
        };
        return Err(EditError::new(format!("a track's {name} cannot be set this way")).hint(hint));
    }
    let target = track_mut(project, track)?;
    *target = merged(&*target, fields)
        .map_err(|error| EditError::new(format!("track {track}: {error}")))?;
    Ok(())
}

/// `set_project`: the project's own fields, note and check.
pub(super) fn set_project(
    project: &mut Project,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    for (name, value) in fields {
        let hint = match name.as_str() {
            "note" | "check" | "metadata" | "fonts" => None,
            "output" => Some("use set_output"),
            "assets" => Some("use add_asset, set_asset and remove_asset"),
            "tracks" => Some("use the track and clip operations"),
            "compositions" => Some("use add_composition and set_composition"),
            "styles" => Some("use add_style, set_style and remove_style"),
            "markers" => Some("use add_marker, set_marker and remove_marker"),
            _ => Some("the project's own fields are note, check, metadata and fonts"),
        };
        if let Some(hint) = hint {
            return Err(
                EditError::new(format!("a project's {name} cannot be set this way")).hint(hint),
            );
        }
        if name == "metadata" {
            project.metadata = match value {
                Value::Null => None,
                value => Some(
                    serde_json::from_value::<Metadata>(value.clone()).map_err(|error| {
                        EditError::new(format!("metadata: {error}")).hint(
                            r#"{"metadata": {"title": "...", "artist": "...", "comment": "...", "date": "2026", "copyright": "..."}}"#,
                        )
                    })?,
                ),
            };
            continue;
        }
        if name == "fonts" {
            project.fonts = match value {
                Value::Null => Vec::new(),
                value => serde_json::from_value::<Vec<String>>(value.clone()).map_err(|error| {
                    EditError::new(format!("fonts: {error}"))
                        .hint(r#"{"fonts": ["../../media/fonts"]}: folders or font files"#)
                })?,
            };
            continue;
        }
        if name == "check" {
            project.check = match value {
                Value::Null => None,
                value => Some(
                    serde_json::from_value::<CheckSettings>(value.clone()).map_err(|error| {
                        EditError::new(format!("check: {error}"))
                            .hint(r#"{"check": {"ignore": ["jump_cut", "upscaled:logo"]}}"#)
                    })?,
                ),
            };
            continue;
        }
        project.note = match value {
            Value::Null => None,
            Value::String(text) if text.is_empty() => None,
            Value::String(text) => Some(text.clone()),
            other => {
                return Err(EditError::new(format!(
                    "note must be text or null, not {other}"
                )));
            }
        };
    }
    Ok(())
}
