//! How the timeline is put together: stretches with no picture, clips
//! that work on nothing, flashes, jump cuts and replays, and what the
//! project holds that nothing plays.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use dukcut_core::project::CheckRule;
use dukcut_core::{Clip, Source, Timeline, Track, TrackKind};

use super::limits::{JUMP_CUT_SECONDS, REPEAT_SECONDS, SHORT_FRAMES};
use super::scope::{Scope, source_span};
use super::{CheckOptions, Finding, number};

/// Output frames within `frames` where no clip shows a picture, on a
/// timeline that has video tracks.
pub(super) fn no_picture(timeline: &Timeline, frames: &Range<i64>) -> Vec<Range<i64>> {
    match timeline
        .tracks
        .iter()
        .any(|track| track.kind == TrackKind::Video)
    {
        true => dukcut_core::describe::gaps(timeline, frames.clone()),
        false => Vec::new(),
    }
}

/// Stretches where only the background is visible.
pub(super) fn gaps(timeline: &Timeline, no_picture: &[Range<i64>], findings: &mut Vec<Finding>) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for gap in no_picture {
        findings.push(Finding::new(
            CheckRule::Gap,
            seconds(gap.start),
            seconds(gap.end),
            "no clip shows a picture; only the background is visible",
            format!(
                "extend a neighbouring clip, or close it with a cut op from {:.3} to {:.3}",
                seconds(gap.start),
                seconds(gap.end)
            ),
        ));
    }
}

/// A blend mode or an adjustment clip works on what is beneath it; over
/// nothing but the background it is probably on the wrong track.
pub(super) fn nothing_beneath(
    timeline: &Timeline,
    frames: &Range<i64>,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for (t, track) in timeline.tracks.iter().enumerate() {
        for clip in track.clips.iter().filter(|clip| clip.uses_backdrop()) {
            let mut bare = vec![clip.start_frame.max(frames.start)..clip.end_frame.min(frames.end)];
            for below in timeline.tracks[..t]
                .iter()
                .filter(|track| !track.matte)
                .flat_map(|track| &track.clips)
                .filter(|below| below.shows_picture())
            {
                bare = bare
                    .into_iter()
                    .flat_map(|range| {
                        [
                            range.start..range.end.min(below.start_frame),
                            range.start.max(below.end_frame)..range.end,
                        ]
                    })
                    .filter(|range| range.start < range.end)
                    .collect();
            }
            bare.retain(|range| range.start < range.end);
            let (what, hint) = match clip.is_adjustment() {
                true => (
                    format!(
                        "adjustment clip {} has nothing beneath it to change",
                        clip.id
                    ),
                    "move it to a track above the clips it should change, or trim it to them",
                ),
                false => (
                    format!(
                        "clip {} blends ({}) with nothing but the background",
                        clip.id,
                        clip.blend.name()
                    ),
                    "move it to a track above the clips it should blend with, or set blend to normal",
                ),
            };
            for range in bare {
                findings.push(
                    Finding::new(
                        CheckRule::NothingBeneath,
                        seconds(range.start),
                        seconds(range.end),
                        what.clone(),
                        hint,
                    )
                    .about(&clip.id, &track.id),
                );
            }
        }
    }
}

/// A clip with a track matte shows only where that track draws something;
/// where it draws nothing at all, the clip is hidden.
pub(super) fn empty_mattes(timeline: &Timeline, frames: &Range<i64>, findings: &mut Vec<Finding>) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in &track.clips {
            // Inverted, an empty matte hides nothing.
            let Some(matte) = clip.matte.as_ref().filter(|matte| !matte.invert) else {
                continue;
            };
            let mut bare = vec![clip.start_frame.max(frames.start)..clip.end_frame.min(frames.end)];
            for shown in timeline.tracks[matte.track]
                .clips
                .iter()
                .filter(|clip| clip.changes_picture())
                .map(Clip::shown)
            {
                bare = bare
                    .into_iter()
                    .flat_map(|range| {
                        [
                            range.start..range.end.min(shown.start),
                            range.start.max(shown.end)..range.end,
                        ]
                    })
                    .filter(|range| range.start < range.end)
                    .collect();
            }
            for range in bare.into_iter().filter(|range| range.start < range.end) {
                findings.push(
                    Finding::new(
                        CheckRule::EmptyMatte,
                        seconds(range.start),
                        seconds(range.end),
                        format!(
                            "clip {} is matted by track {}, which draws nothing here, so it is hidden",
                            clip.id, matte.track_id
                        ),
                        format!(
                            "move or lengthen the clips of track {} to cover it, or trim clip {}",
                            matte.track_id, clip.id
                        ),
                    )
                    .about(&clip.id, &track.id),
                );
            }
        }
    }
}

/// A clip that shows footage: a picture from media or a composition.
pub(super) fn footage(clip: &Clip) -> bool {
    clip.shows_picture() && matches!(clip.source, Source::Media(_) | Source::Composition(_))
}

/// Whether frames of `scope`'s timeline play within what is checked.
fn inside(scope: &Scope, range: &Range<i64>) -> bool {
    range.start + scope.offset < scope.within.end && range.end + scope.offset > scope.within.start
}

/// Short clips and slivers, jump cuts and replays in one scope.
pub(super) fn structure(
    timeline: &Timeline,
    scope: &Scope,
    options: &CheckOptions,
    no_picture: &[Range<i64>],
    findings: &mut Vec<Finding>,
) {
    for (t, track) in scope.timeline.tracks.iter().enumerate() {
        if options.wants(CheckRule::ShortClip) {
            short_clips(timeline, scope, track, findings);
            slivers(timeline, scope, t, track, no_picture, findings);
        }
        if options.wants_any(&[CheckRule::JumpCut, CheckRule::RepeatedFrames]) {
            jumps(timeline, scope, track, findings);
        }
    }
}

/// Footage seen for so few frames that it flashes by.
fn short_clips(timeline: &Timeline, scope: &Scope, track: &Track, findings: &mut Vec<Finding>) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let frame_seconds = 1.0 / fps.as_f64();
    for clip in track.clips.iter().filter(|clip| footage(clip)) {
        let seen = clip.shown();
        let length = seen.end - seen.start;
        if length < SHORT_FRAMES && inside(scope, &seen) {
            findings.push(
                Finding::new(
                    CheckRule::ShortClip,
                    seconds(seen.start + scope.offset),
                    seconds(seen.end + scope.offset),
                    format!(
                        "clip {} is seen for {length} frame{} ({:.3}s): it flashes by like a glitch",
                        clip.id,
                        if length == 1 { "" } else { "s" },
                        length as f64 * frame_seconds
                    ),
                    format!(
                        "remove it ({{\"op\":\"remove_clip\",\"clip\":\"{}\",\"ripple\":true}}) or lengthen it to at least {SHORT_FRAMES} frames",
                        clip.id
                    ),
                )
                .about(format!("{}{}", scope.prefix, clip.id), &track.id),
            );
        }
    }
}

/// A sliver between two pieces of footage shows what is beneath for a
/// moment; over nothing at all, `gap` says so.
fn slivers(
    timeline: &Timeline,
    scope: &Scope,
    t: usize,
    track: &Track,
    no_picture: &[Range<i64>],
    findings: &mut Vec<Finding>,
) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let frame_seconds = 1.0 / fps.as_f64();
    for pair in track.clips.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let sliver = a.end_frame..b.start_frame;
        let length = sliver.end - sliver.start;
        let outer = sliver.start + scope.offset..sliver.end + scope.offset;
        let reported = scope.top
            && no_picture
                .iter()
                .any(|gap| gap.start <= outer.start && outer.end <= gap.end);
        if length > 0
            && length < SHORT_FRAMES
            && footage(a)
            && footage(b)
            && inside(scope, &sliver)
            && !reported
            && (t > 0 || !scope.top)
        {
            findings.push(
                Finding::new(
                    CheckRule::ShortClip,
                    seconds(outer.start),
                    seconds(outer.end),
                    format!(
                        "a {length}-frame gap between clips {} and {} on track {} flashes what is beneath",
                        a.id, b.id, track.id
                    ),
                    format!(
                        "close it: {{\"op\":\"trim\",\"clip\":\"{}\",\"tail\":{}}}",
                        a.id,
                        number(-(length as f64 * frame_seconds))
                    ),
                )
                .about(format!("{}{}", scope.prefix, b.id), &track.id),
            );
        }
    }
}

/// Two touching clips of one recording that leave a little of it out
/// (a jump cut) or play a little of it again (repeated frames).
fn jumps(timeline: &Timeline, scope: &Scope, track: &Track, findings: &mut Vec<Finding>) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let frame_seconds = 1.0 / fps.as_f64();
    for pair in track.clips.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.end_frame != b.start_frame || !inside(scope, &(a.end_frame - 1..b.start_frame + 1)) {
            continue;
        }
        let (Some((asset_a, _, out, speed_a)), Some((asset_b, from, until, speed_b))) =
            (source_span(a, fps), source_span(b, fps))
        else {
            continue;
        };
        if asset_a != asset_b || (speed_a - speed_b).abs() > 1e-9 {
            continue;
        }
        let jump = from - out;
        let tolerance = 1.5 * frame_seconds * speed_a;
        let at = seconds(b.start_frame + scope.offset);
        let path = format!("{}{}", scope.prefix, b.id);
        let same_place = a.scale == b.scale
            && a.position == b.position
            && a.anchor == b.anchor
            && a.crop == b.crop
            && a.plane == b.plane
            && a.rotation == b.rotation
            && a.fit == b.fit;
        if jump > tolerance
            && jump <= JUMP_CUT_SECONDS
            && a.shows_picture()
            && b.shows_picture()
            && same_place
            && b.transition.is_none()
            && a.fade_out == 0
            && b.fade_in == 0
        {
            findings.push(
                Finding::new(
                    CheckRule::JumpCut,
                    at,
                    at,
                    format!(
                        "clips {} and {} show one recording with {:.3}s of it left out: the picture jumps",
                        a.id, b.id, jump
                    ),
                    format!(
                        "fine if intended (a removed word); to smooth it, a short dissolve ({{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"transition\":{{\"kind\":\"dissolve\",\"duration\":0.1}}}}}}) or a punch-in (scale 1.1 on {})",
                        b.id, b.id
                    ),
                )
                .about(path, &track.id)
                .info(),
            );
        } else if jump < -tolerance
            && jump >= -REPEAT_SECONDS
            && -jump < (until - from) / 2.0
            && b.transition.is_none()
        {
            findings.push(
                Finding::new(
                    CheckRule::RepeatedFrames,
                    at,
                    at + -jump / speed_b,
                    format!(
                        "clip {} plays again {:.3}s of {} that clip {} has just played",
                        b.id, -jump, asset_b, a.id
                    ),
                    format!(
                        "{{\"op\":\"trim\",\"clip\":\"{}\",\"head\":{},\"ripple\":true}} starts it where {} ends",
                        b.id,
                        number(-jump / speed_b),
                        a.id
                    ),
                )
                .about(path, &track.id),
            );
        }
    }
}

/// Assets, compositions and styles nothing uses, markers that point
/// nowhere.
pub(super) fn hygiene(timeline: &Timeline, options: &CheckOptions, findings: &mut Vec<Finding>) {
    if options.wants(CheckRule::UnusedAsset) {
        unused_assets(timeline, findings);
    }
    let unused = unused_compositions(timeline);
    if options.wants(CheckRule::UnusedComposition) {
        for id in &unused {
            findings.push(
                Finding::new(
                    CheckRule::UnusedComposition,
                    0.0,
                    0.0,
                    format!("composition {id} is not played by any clip"),
                    format!(
                        "remove it if it is not needed: {{\"op\":\"remove_composition\",\"id\":\"{id}\"}}"
                    ),
                )
                .info(),
            );
        }
    }
    if options.wants(CheckRule::UnusedStyle) {
        for id in &timeline.unused_styles {
            findings.push(
                Finding::new(
                    CheckRule::UnusedStyle,
                    0.0,
                    0.0,
                    format!("style {id} is not used by any text clip"),
                    format!(
                        "remove it if it is not needed: {{\"op\":\"remove_style\",\"id\":\"{id}\"}}"
                    ),
                )
                .info(),
            );
        }
    }
    if options.wants(CheckRule::MarkerPastEnd) {
        markers_past_end(timeline, findings);
    }
    if options.wants(CheckRule::HiddenMarker) {
        hidden_markers(timeline, &unused, findings);
    }
}

fn unused_assets(timeline: &Timeline, findings: &mut Vec<Finding>) {
    for id in &timeline.unused_assets {
        findings.push(
            Finding::new(
                CheckRule::UnusedAsset,
                0.0,
                0.0,
                format!("asset {id} is not played by any clip"),
                format!(
                    "remove it if it is not needed: {{\"op\":\"remove_asset\",\"id\":\"{id}\"}}"
                ),
            )
            .info(),
        );
    }
}

/// The compositions no clip plays, however deep.
fn unused_compositions(timeline: &Timeline) -> Vec<&String> {
    let played: BTreeSet<&str> = timeline
        .all_clips()
        .into_iter()
        .filter_map(|(_, clip)| match &clip.source {
            Source::Composition(nested) => Some(nested.id.as_str()),
            _ => None,
        })
        .collect();
    timeline
        .compositions
        .keys()
        .filter(|id| !played.contains(id.as_str()))
        .collect()
}

fn markers_past_end(timeline: &Timeline, findings: &mut Vec<Finding>) {
    let end = timeline.duration().as_secs_f64();
    for marker in &timeline.markers {
        let Some((start, _)) = marker.times() else {
            continue;
        };
        if start > end + 1e-9 {
            findings.push(
                Finding::new(
                    CheckRule::MarkerPastEnd,
                    end,
                    end,
                    format!(
                        "marker {} at {start:.3} is past the end of the timeline ({end:.3})",
                        marker.id
                    ),
                    format!(
                        "move it ({{\"op\":\"set_marker\",\"id\":\"{}\",\"at\":{}}}) or remove it",
                        marker.id,
                        number(end)
                    ),
                )
                .info(),
            );
        }
    }
}

/// Markers on what is trimmed away from a clip or not played of a
/// composition (one that is played at all: `unused_composition` tells of
/// the others).
fn hidden_markers(timeline: &Timeline, unused: &[&String], findings: &mut Vec<Finding>) {
    // One note per clip or composition the markers are hidden in.
    let mut hidden: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for marker in &timeline.markers {
        if marker.hidden.is_none() {
            continue;
        }
        let owner = match (&marker.clip, &marker.composition) {
            (Some(clip), _) => format!("clip {clip}"),
            (None, Some(composition)) if unused.contains(&composition) => {
                continue;
            }
            (None, Some(composition)) => format!("composition {composition}"),
            (None, None) => continue,
        };
        hidden.entry(owner).or_default().push(&marker.id);
    }
    for (owner, ids) in hidden {
        let listed = match ids.len() {
            n if n > 5 => format!("{} and {} more", ids[..5].join(", "), n - 5),
            _ => ids.join(", "),
        };
        let verb = match ids.len() {
            1 => "is",
            _ => "are",
        };
        let what = match owner.starts_with("clip") {
            true => format!("{verb} trimmed away from"),
            false => format!("{verb} outside what is played of"),
        };
        findings.push(
            Finding::new(
                CheckRule::HiddenMarker,
                0.0,
                0.0,
                format!(
                    "marker{} {listed} {what} {owner}",
                    if ids.len() == 1 { "" } else { "s" }
                ),
                "fine if kept for later; otherwise remove them with remove_marker",
            )
            .info(),
        );
    }
}
