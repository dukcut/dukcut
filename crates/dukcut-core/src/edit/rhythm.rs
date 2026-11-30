//! Edits by the rhythm of the music: `mark_beats` and `snap`.

use super::clips::trim_clip;
use super::lookup::{Scope, clip_mut, lanes, locate, track_scope, unknown_asset};
use super::{Context, EPSILON, EditError, tidy};
use crate::Issue;
use crate::beats::{self, Pick, Rhythm};
use crate::marker::{self, Span};
use crate::project::{Clip, Marker, Project};

/// The rhythm of the sound clip `id` plays, the timeline it is on, and
/// the clip.
fn rhythm_of<'a>(
    project: &'a Project,
    context: &dyn Context,
    id: &str,
) -> Result<(Rhythm, Scope, &'a Clip), EditError> {
    let (scope, track, index) = locate(project, id)?;
    let clip = &lanes(project, &scope)[track].clips[index];
    let Some(asset) = &clip.asset else {
        return Err(
            EditError::new(format!("clip {id} plays no media file, so it has no beats"))
                .hint("name the clip that plays the music"),
        );
    };
    if clip.speed == crate::project::Animated::Fixed(0.0) {
        return Err(EditError::new(format!(
            "clip {id} is a freeze frame: it plays no sound, so no beats"
        )));
    }
    let path = &project
        .assets
        .get(asset)
        .ok_or_else(|| unknown_asset(project, asset))?
        .path;
    let rhythm = context
        .rhythm(path)
        .map_err(|error| EditError::new(format!("clip {id}: {error}")))?;
    Ok((rhythm, scope, clip))
}

/// `mark_beats`.
#[allow(clippy::too_many_arguments)]
pub(super) fn mark_beats(
    project: &mut Project,
    context: &dyn Context,
    id: &str,
    what: Option<Pick>,
    every: Option<u32>,
    prefix: Option<&str>,
    range: Option<&Span>,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let (rhythm, scope, clip) = rhythm_of(project, context, id)?;
    // Bars when there are, else every 4th beat: a marker every bar or so.
    let (what, every) = match (what, every) {
        (Some(what), every) => (what, every.unwrap_or(1)),
        (None, every) if rhythm.meter.is_some() => (Pick::Bars, every.unwrap_or(1)),
        (None, every) => (Pick::Beats, every.unwrap_or(4)),
    };
    if every == 0 {
        return Err(EditError::new("every must be 1 or more"));
    }
    if let Some(why) = beats::missing(&rhythm, what) {
        return Err(EditError::new(format!("clip {id}: {why}")));
    }
    let prefix = prefix.unwrap_or(what.prefix()).to_string();
    marker::valid_id(&prefix).map_err(|problem| {
        EditError::new(format!("prefix {prefix:?} {problem}")).hint("use letters, digits and _")
    })?;
    let within = range
        .map(|range| marker::span_seconds(range, &marker::place(project, scope.as_deref())))
        .transpose()?;
    let picked: Vec<beats::Placed> = beats::place(clip, &rhythm, what, every)
        .into_iter()
        .filter(|placed| {
            within.is_none_or(|(from, to)| placed.time >= from - EPSILON && placed.time < to)
        })
        .collect();
    if picked.is_empty() {
        return Err(EditError::new(format!(
            "clip {id} plays none of the {} of its sound{}",
            what.name(),
            match within {
                Some(_) => " in that range",
                None => "",
            }
        )));
    }
    // This clip's markers of the same name go, to be made again.
    let ours = |marker_id: &str| {
        marker_id
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    let target = clip_mut(project, id)?;
    let replaced = target.markers.len();
    target.markers.retain(|marker| !ours(&marker.id));
    let replaced = replaced - target.markers.len();
    let taken: Vec<String> = marker::ids(project).into_iter().map(String::from).collect();
    let mut made = Vec::new();
    for placed in &picked {
        let marker_id = format!("{prefix}_{}", placed.number);
        if taken.contains(&marker_id) {
            return Err(
                EditError::new(format!("marker id {marker_id:?} is already used"))
                    .hint("give these markers another prefix, e.g. \"prefix\": \"song_bar\""),
            );
        }
        made.push(Marker {
            id: marker_id,
            at: tidy(placed.source),
            duration: 0.0,
            note: None,
            chapter: None,
        });
    }
    let target = clip_mut(project, id)?;
    target.markers.extend(made);
    target.markers.sort_by(|a, b| a.at.total_cmp(&b.at));
    let (first, last) = (&picked[0], &picked[picked.len() - 1]);
    let mut note = format!(
        "marked {} {} of clip {id}: {prefix}_{} at {:.3} to {prefix}_{} at {:.3}",
        picked.len(),
        what.name(),
        first.number,
        first.time,
        last.number,
        last.time
    );
    if replaced > 0 {
        note.push_str(&format!(", replacing {replaced} marked before"));
    }
    notes.push(note);
    Ok(())
}

/// `snap`: rolling edits that put cuts on beats.
#[allow(clippy::too_many_arguments)]
pub(super) fn snap(
    project: &mut Project,
    context: &dyn Context,
    track: Option<&str>,
    clips: &[String],
    of: &str,
    to: Pick,
    every: u32,
    within: f64,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    if !(within.is_finite() && within >= 0.0) {
        return Err(EditError::new(format!(
            "within is {within}, must be 0 or more seconds"
        )));
    }
    if every == 0 {
        return Err(EditError::new("every must be 1 or more"));
    }
    let (rhythm, music_scope, music) = rhythm_of(project, context, of)?;
    if let Some(why) = beats::missing(&rhythm, to) {
        return Err(EditError::new(format!("clip {of}: {why}")));
    }
    let targets: Vec<f64> = beats::place(music, &rhythm, to, every)
        .iter()
        .map(|placed| placed.time)
        .collect();
    // The tracks whose cuts move, with the clips whose edges do.
    let (scope, tracks): (Scope, Vec<usize>) = match (track, clips.is_empty()) {
        (Some(_), false) => {
            return Err(EditError::new("snap takes a track or clips, not both"));
        }
        (None, true) => {
            return Err(
                EditError::new("snap needs the track whose cuts move, or the clips")
                    .hint(r#"e.g. {"op": "snap", "track": "v1", "of": "song"}"#),
            );
        }
        (Some(id), true) => {
            let scope = track_scope(project, id)?;
            let index = lanes(project, &scope)
                .iter()
                .position(|t| t.id == id)
                .expect("the track is in its scope");
            (scope, vec![index])
        }
        (None, false) => {
            let mut scope = None;
            let mut tracks = Vec::new();
            for id in clips {
                let (own, track, _) = locate(project, id)?;
                if scope.as_ref().is_some_and(|s| *s != own) {
                    return Err(EditError::new(
                        "the clips to snap are on different timelines",
                    ));
                }
                scope = Some(own);
                if !tracks.contains(&track) {
                    tracks.push(track);
                }
            }
            (scope.flatten(), tracks)
        }
    };
    if scope != music_scope {
        let name = |scope: &Scope| match scope {
            Some(id) => format!("composition {id}"),
            None => "the project".to_string(),
        };
        return Err(EditError::new(format!(
            "clip {of} is on the timeline of {}, the cuts on that of {}",
            name(&music_scope),
            name(&scope)
        ))
        .hint("snap to a clip on the same timeline as the cuts"));
    }
    let fps = project.output.fps;
    let frame = |seconds: f64| crate::Time::from_secs_f64(seconds).round_to_frame(fps);
    let at_frame = |frame: i64| tidy(fps.frame_time(frame).as_secs_f64());
    // Each cut by the clips on either side of it, in time order.
    let mut cuts: Vec<(f64, String, String)> = Vec::new();
    for &t in &tracks {
        let mut order: Vec<&Clip> = lanes(project, &scope)[t].clips.iter().collect();
        order.sort_by(|a, b| a.start.total_cmp(&b.start));
        for pair in order.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            let wanted =
                clips.is_empty() || clips.iter().any(|id| *id == before.id || *id == after.id);
            if wanted && frame(before.end()) == frame(after.start) {
                cuts.push((after.start, before.id.clone(), after.id.clone()));
            }
        }
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if cuts.is_empty() {
        notes.push("snap: no cuts there: no two clips meet".into());
        return Ok(());
    }
    let key = |issue: &Issue| (issue.code, issue.path.clone());
    let mut known: Vec<_> = context.problems(project).iter().map(key).collect();
    let one_frame = at_frame(1);
    let (mut moved, mut kept) = (0, 0);
    for (_, before, after) in cuts {
        let cut = clip_mut(project, &after)?.start;
        let name = format!("cut {before}|{after} at {cut:.3}");
        let Some(&beat) = targets
            .iter()
            .filter(|t| (*t - cut).abs() <= within + EPSILON)
            .min_by(|a, b| (*a - cut).abs().total_cmp(&(*b - cut).abs()))
        else {
            notes.push(format!(
                "{name}: stays, no {} within {within}s",
                what_one(to)
            ));
            kept += 1;
            continue;
        };
        let target = at_frame(frame(beat));
        let delta = tidy(target - cut);
        if delta.abs() < 1e-6 {
            continue;
        }
        let mut changed = project.clone();
        let rolled = (|| -> Result<(), EditError> {
            let out = clip_mut(&mut changed, &before)?;
            let tail = out.end() - target;
            trim_clip(out, 0.0, tail, true)?;
            let into = clip_mut(&mut changed, &after)?;
            let head = target - into.start;
            trim_clip(into, head, 0.0, true)?;
            into.start = target;
            for id in [&before, &after] {
                let clip = clip_mut(&mut changed, id)?;
                if clip.duration < one_frame - 1e-6 {
                    return Err(EditError::new(format!(
                        "clip {id} would be shorter than a frame"
                    )));
                }
            }
            Ok(())
        })();
        let problem = match rolled {
            Err(error) => Some(error.message),
            Ok(()) => {
                let now = context.problems(&changed);
                now.iter()
                    .find(|issue| !known.contains(&key(issue)))
                    .map(|issue| issue.message.clone())
            }
        };
        match problem {
            Some(why) => {
                notes.push(format!(
                    "{name}: stays, moving it {delta:+.3}s to the {} at {beat:.3}: {why}",
                    what_one(to)
                ));
                kept += 1;
            }
            None => {
                notes.push(format!(
                    "{name} -> {target:.3} ({delta:+.3}s), the {} at {beat:.3}",
                    what_one(to)
                ));
                *project = changed;
                known = context.problems(project).iter().map(key).collect();
                moved += 1;
            }
        }
    }
    notes.push(format!("snap: {moved} cuts moved, {kept} stayed"));
    Ok(())
}

/// One of what `pick` names: `beat`, `bar`, `accent`, `onset`.
fn what_one(pick: Pick) -> &'static str {
    pick.prefix()
}
