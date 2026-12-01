//! Clips: adding, removing, moving, trimming, splitting and setting them.

use serde_json::{Map, Value};

use super::lookup::{
    Scope, clip_mut, fresh_id, locate, take_clip, track_mut, track_scope, tracks_mut,
};
use super::markers::{open_markers, ripple_markers};
use super::{EPSILON, EditError, merged, seconds, tidy};
use crate::marker::{self, At};
use crate::project::{Clip, Project};

/// `add_clip`.
pub(super) fn add_clip(project: &mut Project, track: &str, clip: &Clip) -> Result<(), EditError> {
    let mut clip = clip.clone();
    if clip.id.is_empty() {
        clip.id = fresh_id(project, "c");
    } else if project.clips().any(|(_, existing)| existing.id == clip.id) {
        return Err(EditError::new(format!("clip {:?} already exists", clip.id))
            .hint("omit the id to have one assigned"));
    }
    track_mut(project, track)?.clips.push(clip);
    Ok(())
}

/// `remove_clip`.
pub(super) fn remove_clip(
    project: &mut Project,
    clip: &str,
    ripple: bool,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let (scope, removed) = take_clip(project, clip)?;
    if ripple {
        shift_from(project, &scope, removed.end(), -removed.duration);
        ripple_markers(project, &scope, removed.start, removed.end(), notes);
    }
    Ok(())
}

/// `move_clip`.
pub(super) fn move_clip(
    project: &mut Project,
    clip: &str,
    start: Option<&At>,
    track: Option<&str>,
) -> Result<(), EditError> {
    // On the timeline it goes to.
    let scope = match track {
        Some(track) => track_scope(project, track)?,
        None => locate(project, clip)?.0,
    };
    let start = start
        .map(|start| seconds(project, scope.as_deref(), start))
        .transpose()?;
    if let Some(track) = track {
        track_mut(project, track)?;
        let (_, moved) = take_clip(project, clip)?;
        track_mut(project, track)?.clips.push(moved);
    }
    let target = clip_mut(project, clip)?;
    if let Some(start) = start {
        target.start = tidy(start);
    }
    Ok(())
}

/// `trim`.
pub(super) fn trim(
    project: &mut Project,
    clip: &str,
    head: f64,
    tail: f64,
    ripple: bool,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let scope = locate(project, clip)?.0;
    let target = clip_mut(project, clip)?;
    let (old_start, old_end) = (target.start, target.end());
    trim_clip(target, head, tail, false)?;
    if ripple {
        shift_from(project, &scope, old_end, -(head + tail));
        // What the clip showed moves as it does: its tail first,
        // then its head, each like a cut (or an opening).
        match tail {
            tail if tail > 0.0 => ripple_markers(project, &scope, old_end - tail, old_end, notes),
            tail if tail < 0.0 => open_markers(project, &scope, old_end, -tail),
            _ => {}
        }
        match head {
            head if head > 0.0 => {
                ripple_markers(project, &scope, old_start, old_start + head, notes)
            }
            head if head < 0.0 => open_markers(project, &scope, old_start, -head),
            _ => {}
        }
    } else {
        target.start = tidy(target.start + head);
    }
    Ok(())
}

/// `split`.
pub(super) fn split(
    project: &mut Project,
    clip: &str,
    at: &At,
    new_id: Option<&str>,
) -> Result<(), EditError> {
    let new_id = match new_id {
        Some(id) if project.clips().any(|(_, existing)| existing.id == id) => {
            return Err(EditError::new(format!("clip {id:?} already exists")));
        }
        Some(id) => id.to_string(),
        None => fresh_id(project, &format!("{clip}_")),
    };
    let (scope, track, index) = locate(project, clip)?;
    let at = &seconds(project, scope.as_deref(), at)?;
    let clips = &mut tracks_mut(project, scope.as_deref())?[track].clips;
    let first = &mut clips[index];
    if *at <= first.start + EPSILON || *at >= first.end() - EPSILON {
        return Err(EditError::new(format!(
            "{at:.3} is not inside clip {clip} ({:.3}-{:.3})",
            first.start,
            first.end()
        )));
    }
    let mut second = first.clone();
    let whole = first.clone();
    first.duration = tidy(at - first.start);
    second.id = new_id;
    second.start = tidy(*at);
    // Forwards the second half starts where the first one's source
    // ends; backwards the first half ends where the second's begins.
    second.source_in = tidy(whole.in_after_trim(first.duration, 0.0));
    if whole.reversed() {
        first.source_in = tidy(whole.in_after_trim(0.0, whole.duration - first.duration));
    }
    second.duration = tidy(second.duration - first.duration);
    // Each half keeps the markers of the moments it shows, the
    // second those from the split on.
    (first.markers, second.markers) = whole
        .markers
        .iter()
        .cloned()
        .partition(|m| marker::offset_on(&whole, m) < first.duration - EPSILON);
    // Each half keeps the fade on its outer edge and its share of the animation.
    second.shift_keys(-first.duration);
    // Each half shows the words said in it; a word cut through goes
    // with the half that has its middle.
    if !first.keep_words() || !second.keep_words() {
        return Err(EditError::new(format!(
            "splitting clip {clip} at {at:.3} leaves one half without any of the words of its text"
        ))
        .hint("each word stays with the half that has its middle; split between words, or trim the clip instead"));
    }
    // The cut between the halves is a plain one.
    second.transition = None;
    second.audio.crossfade = 0.0;
    second.audio.split = 0.0;
    second.fade_in = 0.0;
    second.fade_out = second.fade_out.min(second.duration);
    first.fade_out = 0.0;
    first.fade_in = first.fade_in.min(first.duration);
    clips.insert(index + 1, second);
    Ok(())
}

/// `set`: clip fields.
pub(super) fn set_clip(
    project: &mut Project,
    clip: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    if fields.contains_key("id") {
        return Err(EditError::new("clip ids cannot be changed")
            .hint("ids are how later edits find the clip"));
    }
    let target = clip_mut(project, clip)?;
    *target = merged(&*target, fields)
        .map_err(|error| EditError::new(format!("clip {clip}: {error}")))?;
    Ok(())
}

/// `set` with `track`: the same fields on every clip of a track.
pub(super) fn set_track_clips(
    project: &mut Project,
    track: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    if fields.contains_key("id") {
        return Err(EditError::new("clip ids cannot be changed")
            .hint("ids are how later edits find the clip"));
    }
    let target = track_mut(project, track)?;
    if target.clips.is_empty() {
        return Err(EditError::new(format!("track {track} has no clips to set")));
    }
    for clip in &mut target.clips {
        *clip = merged(&*clip, fields)
            .map_err(|error| EditError::new(format!("clip {}: {error}", clip.id)))?;
    }
    Ok(())
}

/// Takes `head` seconds off the start of `target` and `tail` off its end
/// (negative lengthens it), keeping its start: what `trim` does to the
/// clip itself. With `free`, a clip that plays no source (text, a shape,
/// an adjustment) may grow at its head past `in` 0.
pub(super) fn trim_clip(
    target: &mut Clip,
    head: f64,
    tail: f64,
    free: bool,
) -> Result<(), EditError> {
    let clip = target.id.clone();
    let duration = target.duration - head - tail;
    if duration <= EPSILON {
        return Err(EditError::new(format!(
            "trimming {:.3}s leaves nothing of clip {clip} ({:.3}s long)",
            head + tail,
            target.duration
        ))
        .hint("use remove_clip to delete it"));
    }
    let source_in = target.in_after_trim(head, tail);
    let sourceless = target.asset.is_none() && target.composition.is_none();
    if source_in < -EPSILON && !(free && sourceless) {
        // Played backwards, the clip ends on its `in`.
        let pace = target.speed.magnitude();
        return Err(match target.reversed() {
            false => EditError::new(format!(
                "clip {clip} has only {:.3}s of source before its start",
                target.source_in
            ))
            .hint(format!(
                "use head of at least {:.3}",
                pace.seconds_for(-target.source_in)
            )),
            true => EditError::new(format!(
                "clip {clip} plays backwards and has only {:.3}s of source after its end",
                target.source_in
            ))
            .hint(format!(
                "use tail of at least {:.3}",
                target.duration
                    - pace.seconds_for(target.source_seconds(target.duration) + target.source_in)
            )),
        });
    }
    target.source_in = tidy(source_in.max(0.0));
    target.duration = tidy(duration);
    // Animations stay where they were on the timeline, and a fade
    // does not survive losing the edge it was on.
    target.shift_keys(-head);
    if !target.keep_words() {
        return Err(EditError::new(format!(
            "trimming clip {clip} leaves none of the words of its text"
        ))
        .hint("each word stays with the part that has its middle; use remove_clip to delete it"));
    }
    if head > 0.0 {
        target.fade_in = 0.0;
    }
    if tail > 0.0 {
        target.fade_out = 0.0;
    }
    target.fade_in = target.fade_in.min(target.duration);
    target.fade_out = target.fade_out.min(target.duration - target.fade_in);
    Ok(())
}

/// Moves every clip of one timeline that starts at or after `time` by
/// `delta` seconds.
fn shift_from(project: &mut Project, scope: &Scope, time: f64, delta: f64) {
    let Ok(tracks) = tracks_mut(project, scope.as_deref()) else {
        return;
    };
    for clip in tracks.iter_mut().flat_map(|track| &mut track.clips) {
        if clip.start >= time - EPSILON {
            clip.start = tidy(clip.start + delta);
        }
    }
}
