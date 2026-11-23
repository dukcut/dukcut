//! Compact summaries of a timeline, so an agent can look at just the part it
//! is working on.

use std::fmt::Write;
use std::ops::Range;

use crate::timeline::{Clip, Timeline, Track};
use crate::{Time, TrackKind};

fn seconds(timeline: &Timeline, frame: i64) -> f64 {
    timeline.fps.frame_time(frame).as_secs_f64()
}

fn kind(track: &Track) -> &'static str {
    match track.kind {
        TrackKind::Video => "video",
        TrackKind::Audio => "audio",
    }
}

/// Settings that differ from the defaults, e.g. ` scale 0.3 opacity 0.9`.
fn settings(clip: &Clip) -> String {
    let mut out = String::new();
    if clip.picture.is_some() {
        if clip.fit != crate::Fit::Contain {
            write!(out, " fit {}", format!("{:?}", clip.fit).to_lowercase()).unwrap();
        }
        if clip.scale != 1.0 {
            write!(out, " scale {}", clip.scale).unwrap();
        }
        if clip.position != [0.0, 0.0] {
            write!(out, " position {},{}", clip.position[0], clip.position[1]).unwrap();
        }
        if clip.opacity != 1.0 {
            write!(out, " opacity {}", clip.opacity).unwrap();
        }
    }
    if clip.audio && clip.gain != 1.0 {
        write!(out, " gain {:+.1}dB", 20.0 * clip.gain.log10()).unwrap();
    }
    if !clip.audio && clip.picture.is_some() {
        out.push_str(" silent");
    }
    out
}

/// Stretches of `frames` where no video clip shows a picture.
pub fn gaps(timeline: &Timeline, frames: Range<i64>) -> Vec<Range<i64>> {
    let mut covered: Vec<Range<i64>> = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.picture.is_some())
        .map(|clip| clip.start_frame..clip.end_frame)
        .collect();
    covered.sort_by_key(|range| range.start);
    let mut gaps = Vec::new();
    let mut at = frames.start;
    for range in covered {
        if range.start > at {
            gaps.push(at..range.start.min(frames.end));
        }
        at = at.max(range.end);
        if at >= frames.end {
            break;
        }
    }
    if at < frames.end {
        gaps.push(at..frames.end);
    }
    gaps.retain(|gap| gap.start < gap.end);
    gaps
}

/// The whole timeline, or only the clips that touch `frames`.
pub fn overview(timeline: &Timeline, frames: Option<Range<i64>>) -> String {
    let within = frames.clone().unwrap_or(0..timeline.frames);
    let mut out = format!(
        "{}x{} @ {} fps, {:.3}s ({} frames), {} tracks, {} clips\n",
        timeline.width,
        timeline.height,
        timeline.fps,
        seconds(timeline, timeline.frames),
        timeline.frames,
        timeline.tracks.len(),
        timeline.clip_count()
    );
    if frames.is_some() {
        writeln!(
            out,
            "showing {:.3}-{:.3}",
            seconds(timeline, within.start),
            seconds(timeline, within.end)
        )
        .unwrap();
    }
    for track in &timeline.tracks {
        writeln!(out, "{} {}", track.id, kind(track)).unwrap();
        for clip in track
            .clips
            .iter()
            .filter(|clip| clip.start_frame < within.end && clip.end_frame > within.start)
        {
            let length =
                timeline.fps.frame_time(clip.end_frame) - timeline.fps.frame_time(clip.start_frame);
            writeln!(
                out,
                "  {}  {:.3}-{:.3}  {} {:.3}-{:.3}{}",
                clip.id,
                seconds(timeline, clip.start_frame),
                seconds(timeline, clip.end_frame),
                clip.asset,
                clip.source_in.as_secs_f64(),
                (clip.source_in + length).as_secs_f64(),
                settings(clip)
            )
            .unwrap();
        }
    }
    if timeline
        .tracks
        .iter()
        .any(|track| track.kind == TrackKind::Video)
    {
        for gap in gaps(timeline, within) {
            writeln!(
                out,
                "gap  {:.3}-{:.3}  no picture",
                seconds(timeline, gap.start),
                seconds(timeline, gap.end)
            )
            .unwrap();
        }
    }
    out
}

/// What plays at one instant.
pub fn at(timeline: &Timeline, frame: i64) -> String {
    let time = timeline.fps.frame_time(frame);
    let mut out = format!(
        "at {:.3}s (frame {frame} of {})\n",
        time.as_secs_f64(),
        timeline.frames
    );
    let mut any = false;
    for track in &timeline.tracks {
        let Some((_, clip)) = track.clip_at(frame) else {
            continue;
        };
        let source = clip.source_in + (time - timeline.fps.frame_time(clip.start_frame));
        writeln!(
            out,
            "{}  {}  {} @ {:.3}s{}",
            track.id,
            clip.id,
            clip.asset,
            source.as_secs_f64(),
            settings(clip)
        )
        .unwrap();
        any = true;
    }
    if !any {
        out.push_str("nothing plays here\n");
    }
    out
}

/// Everything about one clip, including how far it could be extended.
pub fn clip(timeline: &Timeline, id: &str) -> Option<String> {
    let (track, clip) = timeline.tracks.iter().find_map(|track| {
        track
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .map(|clip| (track, clip))
    })?;
    let fps = timeline.fps;
    let length = fps.frame_time(clip.end_frame) - fps.frame_time(clip.start_frame);
    let source_out = clip.source_in + length;
    let after = Time((clip.source_duration - source_out).0.max(0));
    let neighbours =
        |found: Option<&Clip>| found.map_or("none".to_string(), |clip| clip.id.clone());
    let index = track.clips.iter().position(|other| other.id == id).unwrap();
    let mut out = String::new();
    writeln!(out, "{}  on {} ({})", clip.id, track.id, kind(track)).unwrap();
    writeln!(
        out,
        "timeline  {:.3}-{:.3}  ({:.3}s, frames {}-{})",
        seconds(timeline, clip.start_frame),
        seconds(timeline, clip.end_frame),
        length.as_secs_f64(),
        clip.start_frame,
        clip.end_frame
    )
    .unwrap();
    writeln!(
        out,
        "source    {} {:.3}-{:.3} of {:.3}s",
        clip.asset,
        clip.source_in.as_secs_f64(),
        source_out.as_secs_f64(),
        clip.source_duration.as_secs_f64()
    )
    .unwrap();
    writeln!(
        out,
        "handles   {:.3}s before, {:.3}s after",
        clip.source_in.as_secs_f64(),
        after.as_secs_f64()
    )
    .unwrap();
    if let Some((width, height)) = clip.picture {
        writeln!(out, "picture   {width}x{height}{}", settings(clip)).unwrap();
    } else {
        writeln!(out, "sound    {}", settings(clip)).unwrap();
    }
    writeln!(
        out,
        "previous  {}, next {}",
        neighbours(index.checked_sub(1).and_then(|i| track.clips.get(i))),
        neighbours(track.clips.get(index + 1))
    )
    .unwrap();
    Some(out)
}
