//! What the rules walk: the clips seen on the timeline and the timelines
//! the project plays.

use std::ops::Range;

use dukcut_core::project::Animated;
use dukcut_core::{Clip, Source, Timeline};

/// A clip seen on the timeline.
pub(super) struct Shown<'t> {
    pub(super) clip: &'t Clip,
    pub(super) track: &'t dukcut_core::Track,
    /// Output frames it covers within those checked.
    pub(super) frames: Range<i64>,
    /// Add to the clip's own frames for output frames.
    pub(super) offset: i64,
    /// `outer/` for each composition it is inside.
    pub(super) prefix: String,
}

impl Shown<'_> {
    pub(super) fn path(&self) -> String {
        format!("{}{}", self.prefix, self.clip.id)
    }
}

/// The clips that touch `within`, each with the output frames it covers
/// there: the timeline's own, `offset` frames from its start, and those of
/// the compositions that clips show where and as they are. A composition
/// that is moved, scaled, turned, shaken or cropped puts its clips somewhere only
/// a look at the picture can tell, and so does an adjustment clip above
/// them that moves what is beneath it: while it plays, they are left out.
pub(super) fn placed<'t>(
    timeline: &'t Timeline,
    offset: i64,
    within: Range<i64>,
    prefix: &str,
    found: &mut Vec<Shown<'t>>,
) {
    for (t, track) in timeline.tracks.iter().enumerate() {
        // A matte's text is never seen as it is.
        if track.matte {
            continue;
        }
        let moved: Vec<Range<i64>> = timeline.tracks[t + 1..]
            .iter()
            .flat_map(|track| &track.clips)
            .filter(|clip| clip.moves_beneath())
            .map(|clip| {
                let shown = clip.shown();
                shown.start + offset..shown.end + offset
            })
            .collect();
        for clip in &track.clips {
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            for shown in unmoved(shown, &moved) {
                found.push(Shown {
                    clip,
                    track,
                    frames: shown.clone(),
                    offset,
                    prefix: prefix.to_string(),
                });
                if let Source::Composition(nested) = &clip.source {
                    let as_it_is = !nested.fitted
                        && clip.scale.fixed().is_some_and(dukcut_core::Scale::is_one)
                        && clip.position == Animated::Fixed([0.0, 0.0])
                        && clip.plane.is_none()
                        && clip.rotation == Animated::Fixed(0.0)
                        && clip.shake.is_none()
                        && clip.crop.is_none();
                    if as_it_is {
                        let start = offset + clip.start_frame - nested.first;
                        placed(
                            &nested.timeline,
                            start,
                            shown,
                            &format!("{prefix}{}/", clip.id),
                            found,
                        );
                    }
                }
            }
        }
    }
}

/// The parts of `frames` outside every range of `moved`, none of them empty.
fn unmoved(frames: Range<i64>, moved: &[Range<i64>]) -> Vec<Range<i64>> {
    let mut left = vec![frames];
    for cut in moved {
        left = left
            .into_iter()
            .flat_map(|range| {
                [
                    range.start..range.end.min(cut.start),
                    range.start.max(cut.end)..range.end,
                ]
            })
            .collect();
        left.retain(|range| range.start < range.end);
    }
    left.retain(|range| range.start < range.end);
    left
}

/// A timeline the project plays: its own, or a composition where a clip
/// plays it.
pub(super) struct Scope<'t> {
    pub(super) timeline: &'t Timeline,
    /// Add to its frames for output frames.
    pub(super) offset: i64,
    /// Output frames where it plays, within those checked.
    pub(super) within: Range<i64>,
    /// `outer/` for each clip playing it.
    pub(super) prefix: String,
    /// Whether it is the project's own timeline.
    pub(super) top: bool,
}

/// The project's timeline and every composition it plays, however a clip
/// shows it.
pub(super) fn scopes(timeline: &Timeline, frames: Range<i64>) -> Vec<Scope<'_>> {
    let mut out = vec![Scope {
        timeline,
        offset: 0,
        within: frames,
        prefix: String::new(),
        top: true,
    }];
    let mut next = 0;
    while next < out.len() {
        let (timeline, offset, within, prefix) = (
            out[next].timeline,
            out[next].offset,
            out[next].within.clone(),
            out[next].prefix.clone(),
        );
        for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
            let Source::Composition(nested) = &clip.source else {
                continue;
            };
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if shown.start < shown.end {
                out.push(Scope {
                    timeline: &nested.timeline,
                    offset: offset + clip.start_frame - nested.first,
                    within: shown,
                    prefix: format!("{prefix}{}/", clip.id),
                    top: false,
                });
            }
        }
        next += 1;
    }
    out
}

/// Where a clip's sound begins and ends in its source, at a fixed forward
/// speed: `None` for anything else.
pub(super) fn source_span(
    clip: &Clip,
    fps: dukcut_core::FrameRate,
) -> Option<(String, f64, f64, f64)> {
    let media = clip.media()?;
    let speed = clip.speed.fixed().filter(|&speed| speed > 0.0)?;
    if media.still {
        return None;
    }
    let from = media.source_in.as_secs_f64();
    let length = (fps.frame_time(clip.end_frame) - fps.frame_time(clip.start_frame)).as_secs_f64();
    Some((media.asset.clone(), from, from + length * speed, speed))
}
