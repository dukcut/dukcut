//! Checks of the transitions between the clips of a track.

use crate::FrameRate;
use crate::project::{MOST_SPIN, TRANSITION_SHUTTER_RANGE, Transition};
use crate::timeline::{Clip, Issue};

/// Problems with the transitions of one track's clips, sorted by start;
/// the clips' lead-ins and lead-outs are set along the way.
pub(in crate::timeline) fn transition_issues(
    track_path: &str,
    clips: &mut [(usize, Clip)],
    fps: FrameRate,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let one_frame = fps.frame_time(1).as_secs_f64();
    let seconds = |frames: i64| fps.frame_time(frames).as_secs_f64();
    for n in 0..clips.len() {
        let (c, clip) = &clips[n];
        let Some(entering) = &clip.transition else {
            continue;
        };
        let path = format!("{track_path}/clips/{c}/transition");
        let duration = entering.style.duration();
        let name = entering.style.name();
        if !(duration.is_finite() && duration > 0.0 && duration <= 60.0) {
            issues.push(Issue::new(
                "invalid_value",
                format!("{path}/duration"),
                format!(
                    "clip {}: transition duration is {duration}, must be above 0 and at most 60",
                    clip.id
                ),
            ));
            continue;
        }
        if let Some(issue) = montage_issue(&path, &clip.id, &entering.style) {
            issues.push(issue);
            continue;
        }
        if entering.frames() == 0 {
            issues.push(
                Issue::new(
                    "too_short",
                    format!("{path}/duration"),
                    format!(
                        "clip {}: the {name} is shorter than one output frame",
                        clip.id
                    ),
                )
                .hint(format!("use a duration of at least {one_frame:.3}")),
            );
            continue;
        }
        let previous = n
            .checked_sub(1)
            .map(|m| &clips[m])
            .filter(|(_, previous)| previous.end_frame == clip.start_frame);
        let Some((p, previous)) = previous else {
            let hint = match n.checked_sub(1).map(|m| &clips[m].1) {
                Some(before) => format!(
                    "start it at {:.3}, where clip {} ends, or remove the transition",
                    seconds(before.end_frame),
                    before.id
                ),
                None => "a transition needs a clip ending where this one starts; remove it, or use fade_in".into(),
            };
            issues.push(
                Issue::new(
                    "transition_without_previous",
                    path,
                    format!(
                        "clip {} has a {name} but no clip on its track ends where it starts",
                        clip.id
                    ),
                )
                .hint(hint),
            );
            continue;
        };
        // An adjustment clip has no picture of its own to move.
        let moving = matches!(
            entering.style,
            Transition::Slide { .. } | Transition::Push { .. }
        );
        if let Some(adjusting) = [previous, clip]
            .into_iter()
            .find(|both| moving && both.is_adjustment())
        {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/kind"),
                    format!(
                        "clip {}: an adjustment clip cannot {name} in or out (clip {})",
                        clip.id, adjusting.id
                    ),
                )
                .hint("use dissolve, dip or wipe, which work on the picture it changes"),
            );
            continue;
        }
        if clip.fade_in > 0 {
            issues.push(
                Issue::new(
                    "transition_and_fade",
                    format!("{track_path}/clips/{c}/fade_in"),
                    format!("clip {} has both a fade_in and a {name}", clip.id),
                )
                .hint("the transition already brings it in: remove fade_in"),
            );
        }
        if previous.fade_out > 0 {
            issues.push(
                Issue::new(
                    "transition_and_fade",
                    format!("{track_path}/clips/{p}/fade_out"),
                    format!(
                        "clip {} fades out into the {name} of clip {}",
                        previous.id, clip.id
                    ),
                )
                .hint("the transition already takes it out: remove its fade_out"),
            );
        }
        // The transition must fit inside both clips and clear the one
        // before, which may itself have come in with a transition.
        let room_before = (previous.start_frame
            + previous.transition.as_ref().map_or(0, |t| t.after))
        .max(previous.start_frame);
        let fits = clip.start_frame - entering.before >= room_before
            && entering.after <= clip.end_frame - clip.start_frame;
        if !fits {
            let most = (2 * (clip.start_frame - room_before) + 1)
                .min(2 * (clip.end_frame - clip.start_frame));
            issues.push(
                Issue::new(
                    "transition_too_long",
                    format!("{path}/duration"),
                    format!(
                        "clip {}: the {duration:.3}s {name} does not fit between clip {} and the clip's own end",
                        clip.id, previous.id
                    ),
                )
                .hint(format!("use a duration of at most {:.3}", seconds(most.max(0)))),
            );
            continue;
        }
        // Each clip plays on into its spare source: the previous one after
        // its end, this one before its start.
        let (have_before, _) = clip.spare(fps);
        let (_, have_after) = previous.spare(fps);
        let frames_of = |spare: Option<f64>| {
            spare.map_or(i64::MAX / 4, |s| ((s + 1e-6) / one_frame).floor() as i64)
        };
        let (spare_in, spare_out) = (frames_of(have_before), frames_of(have_after));
        let most = (2 * spare_in + 1).min(2 * spare_out);
        let shorter = match most > 0 {
            true => format!(", or make the {name} at most {:.3}s", seconds(most)),
            false => String::new(),
        };
        // A clip played backwards goes on into the source above the
        // stretch it plays before its start, and below its in after its end.
        let source_before = match clip.reversed() {
            true => "above the stretch it plays backwards",
            false => "before its in",
        };
        let source_after = match previous.reversed() {
            true => "below its in, as it plays backwards",
            false => "after its end",
        };
        if entering.before > spare_in {
            let missing = seconds(entering.before) - have_before.unwrap_or(0.0);
            issues.push(
                Issue::new(
                    "transition_handles",
                    format!("{path}/duration"),
                    format!(
                        "the {name} into clip {} needs {:.3}s of its source {source_before}, which has {:.3}s",
                        clip.id,
                        seconds(entering.before),
                        have_before.unwrap_or(0.0)
                    ),
                )
                .hint(format!(
                    r#"trim {missing:.3}s off its head, keeping it in place: {{"op": "trim", "clip": "{}", "head": {missing:.3}, "ripple": true}}{shorter}"#,
                    clip.id
                )),
            );
        }
        if entering.after > spare_out {
            let missing = seconds(entering.after) - have_after.unwrap_or(0.0);
            issues.push(
                Issue::new(
                    "transition_handles",
                    format!("{path}/duration"),
                    format!(
                        "the {name} out of clip {} needs {:.3}s of its source {source_after}, which has {:.3}s",
                        previous.id,
                        seconds(entering.after),
                        have_after.unwrap_or(0.0)
                    ),
                )
                .hint(format!(
                    r#"trim {missing:.3}s off its tail: {{"op": "trim", "clip": "{}", "tail": {missing:.3}, "ripple": true}}{shorter}"#,
                    previous.id
                )),
            );
        }
        let (before, after) = (entering.before, entering.after);
        clips[n - 1].1.lead_out = after;
        clips[n].1.lead_in = before;
    }
    issues
}

/// What is wrong with the `shutter` or `angle` of a `zoom`, `whip` or
/// `spin` at `path`, for clip `id`.
fn montage_issue(path: &str, id: &str, style: &Transition) -> Option<Issue> {
    let (low, high, range) = TRANSITION_SHUTTER_RANGE;
    if let Some(shutter) = style.shutter()
        && !(low..=high).contains(&shutter)
    {
        return Some(
            Issue::new(
                "invalid_value",
                format!("{path}/shutter"),
                format!(
                    "clip {id}: the {} has a shutter of {shutter}, must be {range}",
                    style.name()
                ),
            )
            .hint("1 blurs the whole way it moves from one frame to the next, 1.5 (the default) a little more; 0 does not blur"),
        );
    }
    match style {
        Transition::Wipe { softness, .. }
            if !(softness.is_finite()
                && (crate::project::WIPE_SOFTNESS_RANGE.0..=crate::project::WIPE_SOFTNESS_RANGE.1)
                    .contains(softness)) =>
        {
            let (_, _, range) = crate::project::WIPE_SOFTNESS_RANGE;
            Some(
                Issue::new(
                    "invalid_value",
                    format!("{path}/softness"),
                    format!("clip {id}: the wipe has a softness of {softness}, must be {range}"),
                )
                .hint("0 is a hard edge (the default), 0.2 a gentle feather, 1 spans the whole frame"),
            )
        }
        Transition::Spin { angle, .. }
            if !(angle.is_finite() && *angle != 0.0 && angle.abs() <= MOST_SPIN) =>
        {
            Some(
                Issue::new(
                    "invalid_value",
                    format!("{path}/angle"),
                    format!(
                        "clip {id}: the spin turns {angle} degrees, must be from -{MOST_SPIN} to {MOST_SPIN} and not 0"
                    ),
                )
                .hint("360 (the default) is a whole turn clockwise; -360 the other way"),
            )
        }
        _ => None,
    }
}
