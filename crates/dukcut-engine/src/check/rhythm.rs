//! Cuts against the rhythm of what is heard: inside a spoken word, or
//! just off the beat.

use std::collections::BTreeMap;
use std::ops::Range;

use dukcut_core::project::CheckRule;
use dukcut_core::{Clip, Timeline, TrackKind};

use super::limits::WORD_TOLERANCE;
use super::scope::{Scope, source_span};
use super::structure::footage;
use super::{Finding, number};

/// Cuts that fall inside a word of a transcript.
pub(super) fn mid_word(timeline: &Timeline, scope: &Scope, findings: &mut Vec<Finding>) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let tolerance = 1.5 / fps.as_f64();
    for track in &scope.timeline.tracks {
        for (index, clip) in track.clips.iter().enumerate() {
            let Some(media) = clip.media() else {
                continue;
            };
            let Some(transcript) = &media.transcript else {
                continue;
            };
            if !media.audio || clip.is_frozen() {
                continue;
            }
            let Some((asset, from, to, speed)) = source_span(clip, fps) else {
                continue;
            };
            // One recording carried on across the edge is no cut.
            let continues = |other: Option<&Clip>, edge: f64, before: bool| {
                other.is_some_and(|other| {
                    let touching = match before {
                        true => other.end_frame == clip.start_frame,
                        false => other.start_frame == clip.end_frame,
                    };
                    touching
                        && source_span(other, fps).is_some_and(|(other_asset, a, b, _)| {
                            other_asset == asset
                                && (match before {
                                    true => b,
                                    false => a,
                                } - edge)
                                    .abs()
                                    <= tolerance
                        })
                })
            };
            let previous = index.checked_sub(1).map(|i| &track.clips[i]);
            let next = track.clips.get(index + 1);
            let soft_head = clip.fade_in > 0 || clip.transition.is_some();
            let soft_tail = clip.fade_out > 0
                || next.is_some_and(|next| {
                    next.transition.is_some() && next.start_frame == clip.end_frame
                });
            let head = !soft_head && !continues(previous, from, true);
            let tail = !soft_tail && !continues(next, to, false);
            let path = format!("{}{}", scope.prefix, clip.id);
            let start = clip.start_frame + scope.offset;
            let end = clip.end_frame + scope.offset;
            for word in transcript.words().filter(|word| !word.estimated) {
                for (at_head, cut, edge) in [(true, from, start), (false, to, end)] {
                    let hard = match at_head {
                        true => head,
                        false => tail,
                    };
                    if !hard
                        || !(word.start + WORD_TOLERANCE < cut && cut < word.end - WORD_TOLERANCE)
                        || !(scope.within.start <= edge && edge <= scope.within.end)
                    {
                        continue;
                    }
                    let (into, left) = (cut - word.start, word.end - cut);
                    let (side, field, value, heard) = match at_head {
                        // Take the whole word in, or leave all of it out.
                        true if into <= left => ("head", "starts", -into / speed, left),
                        true => ("head", "starts", left / speed, left),
                        false if left <= into => ("tail", "ends", -left / speed, into),
                        false => ("tail", "ends", into / speed, into),
                    };
                    let edge_seconds = seconds(edge);
                    let (a, b) = match at_head {
                        true => (edge_seconds, edge_seconds + heard / speed),
                        false => (edge_seconds - heard / speed, edge_seconds),
                    };
                    findings.push(
                        Finding::new(
                            CheckRule::AudioCutMidWord,
                            a,
                            b,
                            format!(
                                "clip {} {field} in the middle of the word {:?} ({:.3}-{:.3} in {}, cut at {:.3}): it sounds chopped",
                                clip.id, word.text, word.start, word.end, asset, cut
                            ),
                            format!(
                                "move the cut to the word's edge: {{\"op\":\"trim\",\"clip\":\"{}\",\"{side}\":{},\"ripple\":true}}",
                                clip.id,
                                number(value)
                            ),
                        )
                        .about(path.clone(), &track.id),
                    );
                }
            }
        }
    }
}

/// Cuts that just miss the beats a project marked with `mark_beats`, on a
/// track whose other cuts are on them.
pub(super) fn offbeat(timeline: &Timeline, frames: &Range<i64>, findings: &mut Vec<Finding>) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    for ((music, prefix), mut beats) in beat_series(timeline) {
        if beats.len() < 4 {
            continue;
        }
        beats.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gaps: Vec<f64> = beats.windows(2).map(|pair| pair[1].0 - pair[0].0).collect();
        gaps.sort_by(f64::total_cmp);
        let spacing = gaps[gaps.len() / 2];
        let near = (0.04f64).max(0.6 / fps.as_f64());
        let far = (0.25f64).min(spacing / 4.0);
        if far <= near {
            continue;
        }
        let (first, last) = (
            beats[0].0 - spacing / 2.0,
            beats[beats.len() - 1].0 + spacing / 2.0,
        );
        for track in timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
        {
            let cuts: Vec<(&Clip, &Clip, f64, f64, &str)> = track
                .clips
                .windows(2)
                .filter(|pair| pair[0].end_frame == pair[1].start_frame && pair.iter().all(footage))
                .filter_map(|pair| {
                    let at = seconds(pair[1].start_frame);
                    let (distance, beat) = beats
                        .iter()
                        .map(|(time, id)| (at - time, id.as_str()))
                        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))?;
                    (first <= at && at <= last).then_some((&pair[0], &pair[1], at, distance, beat))
                })
                .collect();
            let on = cuts.iter().filter(|cut| cut.3.abs() <= near).count();
            if on < 2 {
                continue;
            }
            for &(a, b, at, distance, beat) in &cuts {
                if distance.abs() <= near
                    || distance.abs() > far
                    || !(frames.start <= b.start_frame && b.start_frame <= frames.end)
                {
                    continue;
                }
                findings.push(
                    Finding::new(
                        CheckRule::OffbeatCut,
                        at,
                        at,
                        format!(
                            "the cut {}|{} at {at:.3} is {:.3}s {} the beat {beat} ({on} other cuts of track {} are on {prefix} markers)",
                            a.id,
                            b.id,
                            distance.abs(),
                            if distance > 0.0 { "after" } else { "before" },
                            track.id
                        ),
                        format!(
                            "move it onto the beat: {{\"op\":\"snap\",\"track\":\"{}\",\"of\":\"{music}\",\"clips\":[\"{}\"]}}, or to @{beat} by hand",
                            track.id, b.id
                        ),
                    )
                    .about(&b.id, &track.id)
                    .info(),
                );
            }
        }
    }
}

/// Series of markers on one clip, `bar_3`, `bar_4` ..., by the clip and
/// what their ids start with: their times and ids.
fn beat_series(timeline: &Timeline) -> BTreeMap<(String, String), Vec<(f64, String)>> {
    let mut series: BTreeMap<(String, String), Vec<(f64, String)>> = BTreeMap::new();
    for marker in &timeline.markers {
        let (Some(clip), Some((at, _)), true) =
            (&marker.clip, marker.times(), marker.via.is_empty())
        else {
            continue;
        };
        let Some((prefix, number)) = marker.id.rsplit_once('_') else {
            continue;
        };
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        series
            .entry((clip.clone(), prefix.to_string()))
            .or_default()
            .push((at, marker.id.clone()));
    }
    series
}
