//! Decides which stretches of a timeline can be copied from their source
//! instead of being decoded, composited and encoded again.
//!
//! A stretch qualifies when the output would show exactly the source's own
//! frames: one clip filling the canvas at full opacity with nothing above it,
//! from an H.264 source of the same size and frame rate. Within it, only
//! whole groups of pictures are copied — runs of packets that start at a
//! keyframe and decode without any other packet — so cuts stay frame-accurate:
//! the partial groups at each edge are re-encoded.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use dukcut_core::project::BlendMode;
use dukcut_core::{Clip, FrameRate, Time, Timeline};
use dukcut_media::{CopySource, PacketInfo, ParameterSets};
use dukcut_render::cpu::Rect;

use crate::compose::placement;

/// Absorbs timestamp rounding when comparing frame times (about 1.4 µs).
const TOLERANCE: Time = Time(1000);

#[derive(Debug, Default)]
pub(crate) struct CopyPlan {
    /// Sorted by start frame, never overlapping.
    pub segments: Vec<CopySegment>,
    /// Parameter sets of every source in `segments`.
    pub sets: ParameterSets,
    pub reorder_delay: i64,
}

#[derive(Debug)]
pub(crate) struct CopySegment {
    /// Output frames the copied packets cover.
    pub frames: Range<i64>,
    pub path: PathBuf,
    /// The keyframe that opens the segment, shown at `frames.start`.
    pub key: PacketInfo,
}

pub(crate) fn plan(timeline: &Timeline, frames: &Range<i64>) -> CopyPlan {
    let canvas = (timeline.width, timeline.height);
    let fps = timeline.fps;
    let mut plan = CopyPlan::default();
    let mut sources: HashMap<&PathBuf, Option<CopySource>> = HashMap::new();
    // Whether each source's parameter sets could join those of the plan.
    let mut merged: HashMap<&PathBuf, bool> = HashMap::new();
    let covered = covered_above(timeline);

    for (index, track) in timeline.tracks.iter().enumerate() {
        for clip in &track.clips {
            // A loop jumps back to its source's start, which no run of
            // its packets shows: it is always drawn.
            let Some(media) = clip
                .media()
                .filter(|media| !media.looped && fills_canvas(clip, canvas))
            else {
                continue;
            };
            // Only an H.264 source of the canvas's size and frame rate can be
            // copied; find that out before looking at what covers the clip.
            let source = sources.entry(&media.path).or_insert_with(|| {
                let source = CopySource::open(&media.path).ok().flatten()?;
                (source.size() == canvas && source.fps().is_same_rate(fps)).then_some(source)
            });
            let Some(source) = source else { continue };

            // Stretches of the clip shown untouched: no fade or transition
            // in progress and no picture drawn over it, nor anything that
            // changes it from above, such as an adjustment clip.
            let (into, out_of) = (
                clip.transition.as_ref().map_or(0, |t| t.after),
                track
                    .clips
                    .iter()
                    .find(|next| next.start_frame == clip.end_frame)
                    .and_then(|next| next.transition.as_ref())
                    .map_or(0, |t| t.before),
            );
            let open = uncovered(
                (clip.start_frame + clip.fade_in + into).max(frames.start)
                    ..(clip.end_frame - clip.fade_out - out_of).min(frames.end),
                &covered[index],
            );
            if open.is_empty() {
                continue;
            }
            let sets = &mut plan.sets;
            if !*merged
                .entry(&media.path)
                .or_insert_with(|| sets.merge(source.parameter_sets()))
            {
                continue;
            }

            for range in open {
                let shown_at_start = clip.source_time(range.start, fps);
                // A source that cannot be scanned is simply not copied.
                let Ok((packets, ended)) =
                    source.scan(shown_at_start, clip.source_time(range.end, fps))
                else {
                    continue;
                };
                for run in copyable_runs(
                    &packets,
                    ended,
                    range.clone(),
                    shown_at_start,
                    fps,
                    clip.blends_frames(),
                ) {
                    plan.reorder_delay = plan.reorder_delay.max(run.reorder_delay);
                    plan.segments.push(CopySegment {
                        frames: run.frames,
                        path: media.path.clone(),
                        key: run.key,
                    });
                }
            }
        }
    }
    plan.segments.sort_by_key(|segment| segment.frames.start);
    plan
}

/// Whether the clip shows its source's pictures exactly as they are.
fn fills_canvas(clip: &Clip, canvas: (u32, u32)) -> bool {
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: canvas.0 as f32,
        height: canvas.1 as f32,
    };
    let (Some(media), Some(scale), Some(position), Some(opacity)) = (
        clip.media(),
        clip.scale.fixed(),
        clip.position.fixed(),
        clip.opacity.fixed(),
    ) else {
        return false;
    };
    if !scale.is_one() {
        return false;
    }
    let rect = placement(
        clip.fit,
        scale.xy().map(|v| v as f32),
        position.map(|v| v as f32),
        canvas,
        canvas,
    );
    !media.still
        && !clip.is_sped()
        && media.picture == Some(canvas)
        && clip.crop.is_none()
        && clip.radius.fixed() == Some(0.0)
        && clip.plane.is_none()
        && clip.rotation.fixed() == Some(0.0)
        && clip.shake.is_none()
        && !clip.blurs_footage()
        && clip.mask.is_none()
        && clip.shadow.is_none()
        && clip.grade.is_neutral()
        && clip.effects.is_neutral()
        && clip.chroma_key.is_none()
        && clip.luma_key.is_none()
        && clip.matte.is_none()
        && clip.blend == BlendMode::Normal
        && opacity >= 1.0
        && rect == whole
}

/// For each track, the frames on which some clip on a track above it shows
/// or changes the picture: sorted, merged ranges.
fn covered_above(timeline: &Timeline) -> Vec<Vec<Range<i64>>> {
    let mut covered = vec![Vec::new(); timeline.tracks.len()];
    let mut above: Vec<Range<i64>> = Vec::new();
    for index in (1..timeline.tracks.len()).rev() {
        // A matte's track draws nothing by itself.
        let track = &timeline.tracks[index];
        above.extend(
            track
                .clips
                .iter()
                .filter(|clip| clip.changes_picture() && !track.matte)
                .map(Clip::shown)
                .filter(|range| range.start < range.end),
        );
        above = merged(std::mem::take(&mut above));
        covered[index - 1] = above.clone();
    }
    covered
}

/// Sorts ranges and joins those that overlap or touch.
fn merged(mut ranges: Vec<Range<i64>>) -> Vec<Range<i64>> {
    ranges.sort_unstable_by_key(|range| range.start);
    let mut out: Vec<Range<i64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

/// The parts of `range` outside every range of `covered` (sorted and
/// merged, see [`merged`]), in order and never empty.
fn uncovered(range: Range<i64>, covered: &[Range<i64>]) -> Vec<Range<i64>> {
    let mut parts = Vec::new();
    let mut from = range.start;
    let first = covered.partition_point(|cut| cut.end <= range.start);
    for cut in covered[first..]
        .iter()
        .take_while(|cut| cut.start < range.end)
    {
        if from < cut.start {
            parts.push(from..cut.start);
        }
        from = from.max(cut.end);
    }
    if from < range.end {
        parts.push(from..range.end);
    }
    parts
}

#[derive(Debug, PartialEq)]
struct Run {
    frames: Range<i64>,
    key: PacketInfo,
    reorder_delay: i64,
}

/// Finds the whole groups of pictures inside `frames`.
///
/// `packets` is a scan of the source in decode order (see
/// [`CopySource::scan`]); `ended` tells whether it reached the end of the
/// stream. `shown_at_start` is the source time on screen at `frames.start`.
///
/// With `exact`, for a clip that blends frames, each copied frame must
/// start where its output frame asks, within rounding: one slightly off
/// would be mixed with its neighbour rather than shown as it is.
fn copyable_runs(
    packets: &[PacketInfo],
    ended: bool,
    frames: Range<i64>,
    shown_at_start: Time,
    fps: FrameRate,
    exact: bool,
) -> Vec<Run> {
    // The source frame on screen at `frames.start` anchors the mapping from
    // source times to output frames.
    let Some(anchor) = packets
        .iter()
        .map(|packet| packet.time)
        .filter(|time| *time <= shown_at_start + TOLERANCE)
        .max()
    else {
        return Vec::new();
    };
    // Off by no more than a quarter of the rounding allowed each way, so
    // the two together stay within it.
    let slack = match exact {
        true if (shown_at_start - anchor).0.abs() > TOLERANCE.0 / 4 => return Vec::new(),
        true => TOLERANCE.0 / 4,
        false => fps.frame_time(1).0 / 8,
    };
    let frame_of = |packet: &PacketInfo| {
        let offset = packet.time - anchor;
        let steps = offset.round_to_frame(fps);
        // Off the frame grid means variable frame rate: not copyable.
        ((offset - fps.frame_time(steps)).0.abs() <= slack).then_some(frames.start + steps)
    };

    let keys: Vec<usize> = packets
        .iter()
        .enumerate()
        .filter(|(_, packet)| packet.key)
        .map(|(at, _)| at)
        .collect();
    let mut runs: Vec<Run> = Vec::new();
    for (n, &start) in keys.iter().enumerate() {
        let group = match keys.get(n + 1) {
            Some(&next) => &packets[start..next],
            // Without a following keyframe the group is only known to be
            // complete if the stream ended.
            None if ended => &packets[start..],
            None => break,
        };
        let Some(first) = frame_of(&group[0]) else {
            continue;
        };
        let last = first + group.len() as i64;
        if first < frames.start || last > frames.end {
            continue;
        }
        // Self-contained means its packets are exactly the frames that follow
        // the keyframe, one each with none missing. A group with frames shown
        // before its keyframe (an open GOP) fails this.
        let mut seen = vec![false; group.len()];
        let mut reorder_delay = 0;
        let complete = group.iter().enumerate().all(|(decode_position, packet)| {
            let Some(position) = frame_of(packet).map(|frame| frame - first) else {
                return false;
            };
            let fresh = (0..group.len() as i64).contains(&position)
                && !std::mem::replace(&mut seen[position as usize], true);
            reorder_delay = reorder_delay.max(decode_position as i64 - position);
            fresh
        });
        if !complete {
            continue;
        }
        match runs.last_mut() {
            Some(previous) if previous.frames.end == first => {
                previous.frames.end = last;
                previous.reorder_delay = previous.reorder_delay.max(reorder_delay);
            }
            _ => runs.push(Run {
                frames: first..last,
                key: group[0],
                reorder_delay,
            }),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: FrameRate = FrameRate { num: 30, den: 1 };

    fn packet(frame: i64, key: bool) -> PacketInfo {
        PacketInfo {
            time: FPS.frame_time(frame),
            pts: frame * 512,
            key,
        }
    }

    /// Source frames in decode order; `K` marks keyframes.
    fn packets(order: &[(i64, char)]) -> Vec<PacketInfo> {
        order
            .iter()
            .map(|&(frame, kind)| packet(frame, kind == 'K'))
            .collect()
    }

    fn frames(runs: &[Run]) -> Vec<Range<i64>> {
        runs.iter().map(|run| run.frames.clone()).collect()
    }

    /// Keyframes every 4 source frames from 0 to 16, no reordering.
    fn simple() -> Vec<PacketInfo> {
        packets(
            &(0..=16)
                .map(|frame| (frame, if frame % 4 == 0 { 'K' } else { 'P' }))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn copies_only_whole_groups_inside_the_range() {
        // Output frames 100..110 show source frames 2..12: groups 4..8 and 8..12 fit.
        let runs = copyable_runs(&simple(), false, 100..110, FPS.frame_time(2), FPS, false);
        assert_eq!(
            runs,
            [Run {
                frames: 102..110,
                key: packet(4, true),
                reorder_delay: 0
            }]
        );

        // One frame shorter and the second group no longer fits.
        assert_eq!(
            frames(&copyable_runs(
                &simple(),
                false,
                100..109,
                FPS.frame_time(2),
                FPS,
                false
            )),
            [102..106]
        );

        // Starting exactly on a keyframe copies from the first frame.
        assert_eq!(
            frames(&copyable_runs(
                &simple(),
                false,
                0..8,
                FPS.frame_time(4),
                FPS,
                false
            )),
            [0..8]
        );
    }

    #[test]
    fn the_last_group_counts_only_when_the_stream_ended() {
        let scan = &simple()[..16];
        assert_eq!(
            frames(&copyable_runs(scan, false, 0..16, Time::ZERO, FPS, false)),
            [0..12]
        );
        assert_eq!(
            frames(&copyable_runs(scan, true, 0..16, Time::ZERO, FPS, false)),
            [0..16]
        );
    }

    #[test]
    fn measures_how_far_packets_are_reordered() {
        // I P B B | I P B B: each B is decoded one position after its display slot.
        let scan = packets(&[
            (0, 'K'),
            (3, 'P'),
            (1, 'B'),
            (2, 'B'),
            (4, 'K'),
            (7, 'P'),
            (5, 'B'),
            (6, 'B'),
            (8, 'K'),
        ]);
        let runs = copyable_runs(&scan, false, 0..8, Time::ZERO, FPS, false);
        assert_eq!(
            runs,
            [Run {
                frames: 0..8,
                key: packet(0, true),
                reorder_delay: 1
            }]
        );
    }

    #[test]
    fn skips_groups_that_depend_on_their_neighbours_or_drop_frames() {
        // Open GOP: frames 2 and 3 are decoded after keyframe 4 but shown
        // before it. That group cannot be copied; the two frames before it
        // decode on their own, so they still can.
        let open = packets(&[
            (0, 'K'),
            (1, 'P'),
            (4, 'K'),
            (2, 'B'),
            (3, 'B'),
            (5, 'P'),
            (6, 'P'),
            (7, 'P'),
            (8, 'K'),
            (9, 'P'),
            (10, 'P'),
            (11, 'P'),
            (12, 'K'),
        ]);
        assert_eq!(
            frames(&copyable_runs(&open, false, 0..12, Time::ZERO, FPS, false)),
            [0..2, 8..12]
        );

        // Variable frame rate: source frame 5 is missing.
        let gap = packets(&[
            (0, 'K'),
            (1, 'P'),
            (2, 'P'),
            (3, 'P'),
            (4, 'K'),
            (6, 'P'),
            (7, 'P'),
            (8, 'K'),
        ]);
        assert_eq!(
            frames(&copyable_runs(&gap, false, 0..8, Time::ZERO, FPS, false)),
            [0..4]
        );

        // A frame off the grid by a third of a frame.
        let mut jitter = simple();
        jitter[5].time = jitter[5].time + Time(FPS.frame_time(1).0 / 3);
        assert_eq!(
            frames(&copyable_runs(
                &jitter,
                false,
                0..16,
                Time::ZERO,
                FPS,
                false
            )),
            [0..4, 8..16]
        );
    }

    #[test]
    fn subtracting_covered_stretches_leaves_what_is_around_them() {
        let parts = |range, cuts: &[Range<i64>]| uncovered(range, &merged(cuts.to_vec()));
        assert_eq!(parts(0..10, &[3..5]), [0..3, 5..10]);
        assert_eq!(parts(0..10, &[8..20]), [0..8]);
        assert_eq!(parts(0..10, &[-5..20]), []);
        assert_eq!(parts(0..10, &[20..30]), [0..10]);
        assert_eq!(parts(0..10, &[]), [0..10]);
        assert_eq!(parts(5..5, &[]), []);
        // Unsorted, overlapping and touching cuts.
        assert_eq!(
            parts(0..20, &[12..14, 2..4, 3..6, 6..7, 15..16, -3..1]),
            [1..2, 7..12, 14..15, 16..20]
        );
        assert_eq!(merged(vec![4..6, 0..2, 2..3, 5..9]), [0..3, 4..9]);
    }

    /// Subtracting each cut in turn, as a reference.
    fn one_by_one(range: Range<i64>, cuts: &[Range<i64>]) -> Vec<Range<i64>> {
        let mut open = vec![range];
        for cut in cuts {
            open = open
                .into_iter()
                .flat_map(|range| {
                    [
                        range.start..range.end.min(cut.start),
                        range.start.max(cut.end)..range.end,
                    ]
                })
                .filter(|part| part.start < part.end)
                .collect();
        }
        open
    }

    #[test]
    fn subtracting_merged_cuts_matches_subtracting_them_one_by_one() {
        // A small deterministic generator, so the cuts vary without a dependency.
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |below: i64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as i64
        };
        for _ in 0..500 {
            let cuts: Vec<Range<i64>> = (0..next(12))
                .map(|_| {
                    let start = next(120) - 10;
                    start..start + 1 + next(15)
                })
                .collect();
            let start = next(60);
            let range = start..start + next(80);
            assert_eq!(
                uncovered(range.clone(), &merged(cuts.clone())),
                one_by_one(range, &cuts),
                "{cuts:?}"
            );
        }
    }

    #[test]
    fn frames_that_would_be_blended_are_only_copied_on_the_output_frames_exactly() {
        // Source frames a tenth of a frame later than the output asks.
        let late: Vec<PacketInfo> = simple()
            .into_iter()
            .map(|packet| PacketInfo {
                time: packet.time + Time(FPS.frame_time(1).0 / 10),
                ..packet
            })
            .collect();
        let at = |frame: i64| FPS.frame_time(frame);
        // Shown as they are, close is close enough...
        assert_eq!(
            frames(&copyable_runs(
                &late,
                false,
                0..8,
                at(4) + Time(FPS.frame_time(1).0 / 10),
                FPS,
                false
            )),
            [0..8]
        );
        assert_eq!(
            frames(&copyable_runs(
                &late,
                false,
                0..8,
                at(4) + Time(FPS.frame_time(1).0 / 2),
                FPS,
                false
            )),
            [0..8]
        );
        // ...but blended, a moment between two frames is a mix of both.
        assert!(
            copyable_runs(
                &late,
                false,
                0..8,
                at(4) + Time(FPS.frame_time(1).0 / 2),
                FPS,
                true
            )
            .is_empty()
        );
        assert_eq!(
            frames(&copyable_runs(
                &late,
                false,
                0..8,
                at(4) + Time(FPS.frame_time(1).0 / 10),
                FPS,
                true
            )),
            [0..8],
            "on the frames exactly"
        );
        assert_eq!(
            frames(&copyable_runs(&simple(), false, 0..8, at(4), FPS, true)),
            [0..8]
        );
    }

    /// The stretches copied from a 10-second H.264 source under overlays
    /// on two tracks: overlapping, touching, an adjustment clip and a cut
    /// between two clips of the footage.
    #[test]
    fn copies_the_stretches_no_clip_above_covers() {
        let dir = std::env::temp_dir().join(format!("dukcut-copy-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let options = dukcut_media::EncodeOptions {
            preset: Some("ultrafast".into()),
            crf: Some(8),
            keyframe_interval: Some(30),
            ..Default::default()
        };
        let mut writer =
            dukcut_media::Writer::create(dir.join("a.mp4"), 320, 180, FPS, None, &options).unwrap();
        for n in 0..300 {
            writer
                .write_video(|[y, u, v], _| {
                    y.fill(20 + (n % 200) as u8);
                    u.fill(128);
                    v.fill(128);
                    Ok(())
                })
                .unwrap();
        }
        writer.finish().unwrap();
        std::fs::write(
            dir.join("project.json"),
            r##"{
                "version": 1,
                "output": {"width": 320, "height": 180, "fps": 30},
                "assets": {"a": {"path": "a.mp4"}},
                "tracks": [
                    {"id": "v1", "kind": "video", "clips": [
                        {"id": "c1", "asset": "a", "start": 0, "in": 0.5, "duration": 6},
                        {"id": "c2", "asset": "a", "start": 6, "in": 7, "duration": 3}]},
                    {"id": "v2", "kind": "video", "clips": [
                        {"id": "s1", "shape": {"size": [0.2, 0.2]}, "start": 1, "duration": 0.5},
                        {"id": "s2", "shape": {"size": [0.2, 0.2]}, "start": 1.5, "duration": 0.2},
                        {"id": "s3", "shape": {"size": [0.2, 0.2]}, "start": 6.5, "duration": 0.1}]},
                    {"id": "v3", "kind": "video", "clips": [
                        {"id": "s4", "shape": {"size": [0.2, 0.2]}, "start": 1.2, "duration": 1},
                        {"id": "adj", "adjustment": {}, "grade": {"saturation": 0}, "start": 4, "duration": 0.4},
                        {"id": "s5", "shape": {"size": [0.2, 0.2]}, "start": 8.7, "duration": 0.1}]}
                ]
            }"##,
        )
        .unwrap();
        let timeline = crate::load(&dir.join("project.json")).unwrap();
        let found = |frames: Range<i64>| {
            plan(&timeline, &frames)
                .segments
                .iter()
                .map(|segment| (segment.frames.clone(), segment.key.time))
                .collect::<Vec<_>>()
        };
        // c1 shows source frames 15..195 and c2 210..300, with keyframes
        // every 30 source frames. These are the stretches found when each
        // clip above was subtracted in turn, before the clips were merged.
        let key = |source: i64| FPS.frame_time(source);
        assert_eq!(
            found(0..270),
            [
                (75..105, key(90)),
                (135..165, key(150)),
                (210..240, key(240))
            ]
        );
        assert_eq!(found(40..200), [(75..105, key(90)), (135..165, key(150))]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
