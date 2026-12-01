//! Checks of how a track's sound crosses between its clips apart from the
//! picture: each clip's `audio.crossfade` and `audio.split`, and the
//! track's `audio.crossfade`.

use crate::timeline::{Clip, Issue};
use crate::{FrameRate, Time};

/// Most seconds of a crossfade.
const MOST_CROSSFADE: f64 = 10.0;
/// Most seconds of a split edit either way.
const MOST_SPLIT: f64 = 30.0;

/// Problems with the crossfades and split edits of one track's clips,
/// sorted by start; `crossfade` is the track's own.
pub(in crate::timeline) fn crossfade_issues(
    track_path: &str,
    crossfade: f64,
    clips: &[(usize, Clip)],
    fps: FrameRate,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    if !(crossfade.is_finite() && (0.0..=MOST_CROSSFADE).contains(&crossfade)) {
        issues.push(
            Issue::new(
                "invalid_value",
                format!("{track_path}/audio/crossfade"),
                format!(
                    "track audio crossfade is {crossfade}, must be between 0 and {MOST_CROSSFADE}"
                ),
            )
            .hint("seconds at every hard cut: 0.01 hides a click"),
        );
    }
    let secs = |time: Time| time.as_secs_f64();
    // Where the sound of the clip before is first heard, so that two
    // crossings never overlap.
    let mut heard_from = None;
    for n in 0..clips.len() {
        let (c, clip) = &clips[n];
        let path = format!("{track_path}/clips/{c}/audio");
        let (fade, split) = (clip.audio.crossfade, clip.audio.split);
        let start = fps.frame_time(clip.start_frame);
        let own_start = heard_from.take();
        if fade == 0.0 && split == 0.0 {
            continue;
        }
        if !(fade.is_finite() && (0.0..=MOST_CROSSFADE).contains(&fade)) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/crossfade"),
                    format!("clip {}: audio crossfade is {fade}, must be between 0 and {MOST_CROSSFADE}", clip.id),
                )
                .hint("seconds: 0.01 to 0.05 hides a click at a cut, 0.3 to 1 changes one sound for another smoothly"),
            );
            continue;
        }
        if !(split.is_finite() && split.abs() <= MOST_SPLIT) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/split"),
                    format!("clip {}: audio split is {split}, must be between -{MOST_SPLIT} and {MOST_SPLIT}", clip.id),
                )
                .hint("seconds the sound leads the picture at the cut (a J-cut); negative, the sound before goes on under it (an L-cut)"),
            );
            continue;
        }
        let previous = n
            .checked_sub(1)
            .map(|m| &clips[m])
            .filter(|(_, previous)| previous.end_frame == clip.start_frame);
        let Some((p, previous)) = previous else {
            issues.push(
                Issue::new(
                    "crossfade_without_previous",
                    path,
                    format!(
                        "clip {} crosses its sound over from the clip before it, but no clip on its track ends where it starts",
                        clip.id
                    ),
                )
                .hint("put it right after the clip whose sound it takes over from, or remove audio.crossfade and audio.split; to fade from silence use fade_in"),
            );
            continue;
        };
        if let Some(sped) = [previous, clip].into_iter().find(|both| both.is_sped()) {
            issues.push(
                Issue::new(
                    "crossfade_speed",
                    path,
                    format!(
                        "clip {}: the sound can cross over or split only between clips played at speed 1, and clip {} is not",
                        clip.id, sped.id
                    ),
                )
                .hint("use a transition, which crosses the sound with the picture, or fade_out and fade_in"),
            );
            continue;
        }
        if clip.fade_in > 0 || previous.fade_out > 0 {
            let (at, who) = match clip.fade_in > 0 {
                true => (format!("{track_path}/clips/{c}/fade_in"), &clip.id),
                false => (format!("{track_path}/clips/{p}/fade_out"), &previous.id),
            };
            issues.push(
                Issue::new(
                    "crossfade_and_fade",
                    at,
                    format!(
                        "clip {who} fades at the cut where clip {} crosses its sound over",
                        clip.id
                    ),
                )
                .hint("the crossfade already brings the sound in and out: remove the fade there"),
            );
            continue;
        }
        let at = start - Time::from_secs_f64(split);
        let half = Time::from_secs_f64(fade / 2.0);
        let (from, to) = (at - half, at + half);
        // Inside both clips, and after the crossing into the one before.
        let earliest = own_start.unwrap_or(fps.frame_time(previous.start_frame));
        let latest = fps.frame_time(clip.end_frame);
        if from < earliest || to > latest {
            issues.push(
                Issue::new(
                    "crossfade_too_long",
                    path,
                    format!(
                        "clip {}: the sound crosses from {:.3}s to {:.3}s, past clip {} or clip {} itself",
                        clip.id,
                        secs(from),
                        secs(to),
                        previous.id,
                        clip.id
                    ),
                )
                .hint(format!(
                    "keep the crossing between {:.3}s and {:.3}s: a shorter split or crossfade",
                    secs(earliest),
                    secs(latest)
                )),
            );
            continue;
        }
        heard_from = Some(to);
        // The incoming clip plays its source before its in up to the cut,
        // the outgoing one after its end from it.
        let (have_before, _) = clip.spare(fps);
        let (_, have_after) = previous.spare(fps);
        let need_before = secs(start - from).max(0.0);
        let need_after = secs(to - start).max(0.0);
        let short = |need: f64, have: Option<f64>| have.is_some_and(|have| need > have + 1e-6);
        if short(need_before, have_before) {
            let missing = need_before - have_before.unwrap_or(0.0);
            issues.push(
                Issue::new(
                    "crossfade_handles",
                    path.clone(),
                    format!(
                        "the sound of clip {} starts {need_before:.3}s before its picture, but its source has {:.3}s before its in",
                        clip.id,
                        have_before.unwrap_or(0.0)
                    ),
                )
                .hint(format!(
                    r#"trim {missing:.3}s off its head, keeping it in place: {{"op": "trim", "clip": "{}", "head": {missing:.3}, "ripple": true}}, or a shorter split or crossfade"#,
                    clip.id
                )),
            );
        }
        if short(need_after, have_after) {
            let missing = need_after - have_after.unwrap_or(0.0);
            issues.push(
                Issue::new(
                    "crossfade_handles",
                    path,
                    format!(
                        "the sound of clip {} goes on {need_after:.3}s past its end, but its source has {:.3}s after it",
                        previous.id,
                        have_after.unwrap_or(0.0)
                    ),
                )
                .hint(format!(
                    r#"trim {missing:.3}s off its tail: {{"op": "trim", "clip": "{}", "tail": {missing:.3}, "ripple": true}}, or a shorter split or crossfade"#,
                    previous.id
                )),
            );
        }
    }
    issues
}
