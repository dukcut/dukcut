//! Track mattes: which track each clip's `matte` names, and what may be one.

use super::super::{Issue, Matte, Track};
use crate::TrackKind;
use crate::project;

/// Links each clip's `matte` among `tracks` (those of the project or of one
/// composition, at JSON pointer `prefix`) to the track it names in
/// `resolved`, and marks that track as a matte. Returns what is wrong with
/// them; a clip whose matte is wrong is left without it.
pub(in crate::timeline) fn link_mattes(
    tracks: &[project::Track],
    resolved: &mut [Track],
    prefix: &str,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    // Each matte track with the first clip that uses it.
    let mut used: Vec<(usize, &str)> = Vec::new();
    for (t, track) in tracks.iter().enumerate() {
        // Picture settings play no part on an audio track.
        if track.kind == TrackKind::Audio {
            continue;
        }
        for (c, clip) in track.clips.iter().enumerate() {
            let Some(matte) = &clip.matte else { continue };
            // Reported by `inapplicable_issues`.
            if clip.adjustment.is_some() {
                continue;
            }
            let path = format!("{prefix}/tracks/{t}/clips/{c}/matte/track");
            let issue = |code, message: String| Issue::new(code, path.clone(), message);
            let Some(index) = tracks.iter().position(|other| other.id == matte.track) else {
                let videos: Vec<&str> = tracks
                    .iter()
                    .filter(|other| other.kind == TrackKind::Video && other.id != track.id)
                    .map(|other| other.id.as_str())
                    .collect();
                issues.push(
                    issue(
                        "unknown_track",
                        format!(
                            "clip {}: matte names no track {:?} beside it",
                            clip.id, matte.track
                        ),
                    )
                    .hint(match videos.is_empty() {
                        true => "add a video track that holds the matte's clips, next to this clip's track".to_string(),
                        false => format!(
                            "a matte is a video track of the same timeline: {}",
                            videos.join(", ")
                        ),
                    }),
                );
                continue;
            };
            let problem = if index == t {
                Some("a clip cannot be matted by its own track")
            } else if tracks[index].kind == TrackKind::Audio {
                Some("an audio track has no picture to be a matte")
            } else {
                None
            };
            if let Some(problem) = problem {
                issues.push(
                    issue(
                        "invalid_value",
                        format!("clip {}: matte track {}: {problem}", clip.id, matte.track),
                    )
                    .hint("put the matte's clips (text, a shape, a picture) on a video track of their own and name it"),
                );
                continue;
            }
            if !used.iter().any(|(track, _)| *track == index) {
                used.push((index, clip.id.as_str()));
            }
            let linked = Matte {
                track: index,
                track_id: matte.track.clone(),
                from: matte.from,
                invert: matte.invert,
            };
            for resolved in resolved[t].clips.iter_mut().filter(|c| c.id == clip.id) {
                resolved.matte = Some(linked.clone());
            }
        }
    }
    for (index, user) in used {
        resolved[index].matte = true;
        for (c, clip) in tracks[index].clips.iter().enumerate() {
            let path = format!("{prefix}/tracks/{index}/clips/{c}");
            let field = match (&clip.matte, &clip.adjustment) {
                (Some(_), _) => "matte",
                (None, Some(_)) => "adjustment",
                (None, None) => continue,
            };
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/{field}"),
                    format!(
                        "clip {}: its track {} is the matte of clip {user}, so it {}",
                        clip.id,
                        tracks[index].id,
                        match field {
                            "matte" => "cannot have a matte of its own",
                            _ => "cannot be an adjustment clip: it has no picture to be a matte",
                        }
                    ),
                )
                .hint("a matte's clips draw the matte; move this clip to another track"),
            );
        }
    }
    issues
}
