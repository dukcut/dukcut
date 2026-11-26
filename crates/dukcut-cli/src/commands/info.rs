//! `probe`, `validate`, `describe`, `markers` and `schema`: what a file or
//! a project holds.

use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::edit::Op;
use dukcut_core::transcript::Transcript;
use dukcut_core::{Project, Time, Timeline, describe};
use serde_json::json;

use crate::common::{frame_at, frames, load, optional_range, summary, summary_json, time_arg};

/// `dukcut probe`.
pub fn probe_command(file: &Path, as_json: bool) -> Result<()> {
    let info =
        dukcut_media::probe(file).with_context(|| format!("cannot read {}", file.display()))?;
    if as_json {
        println!("{}", serde_json::to_string(&info)?);
    } else {
        println!("duration  {}", info.duration);
        if let Some(video) = &info.video {
            println!(
                "video     {} {}x{} {} fps {}",
                video.codec, video.width, video.height, video.fps, video.pixel_format
            );
            let color = &video.color;
            let mut line = format!(
                "color     {} {}, {} primaries, {} transfer, {}-bit",
                color.matrix, color.range, color.primaries, color.transfer, color.bit_depth
            );
            if !color.assumed.is_empty() {
                line += &format!(" (assumed: {})", color.assumed.join(", "));
            }
            if let Some(hdr) = &color.hdr {
                line += &format!("; HDR ({}), tone mapped to SDR", hdr.to_uppercase());
            }
            println!("{line}");
        }
        if let Some(audio) = &info.audio {
            println!(
                "audio     {} {} Hz {} ch",
                audio.codec, audio.sample_rate, audio.channels
            );
        }
    }
    Ok(())
}

/// `dukcut validate`.
pub fn validate_command(project: &Path, as_json: bool) -> Result<()> {
    let timeline = load(project)?;
    if as_json {
        println!(
            "{}",
            json!({"ok": true, "summary": summary_json(&timeline)})
        );
    } else {
        println!("ok  {}", summary(&timeline));
    }
    Ok(())
}

/// `dukcut describe`.
pub fn describe_command(
    project: &Path,
    at: &Option<String>,
    clip: &Option<String>,
    range: &Option<String>,
    as_json: bool,
) -> Result<()> {
    let timeline = load(project)?;
    let at = at
        .as_deref()
        .map(|at| time_arg(&timeline, "--at", at))
        .transpose()?;
    let range = optional_range(&timeline, range)?;
    let text = if let Some(at) = at {
        describe::at(&timeline, frame_at(&timeline, at))
    } else if let Some(id) = clip {
        let known: Vec<&str> = std::iter::once(&timeline)
            .chain(timeline.compositions.values())
            .flat_map(|timeline| &timeline.tracks)
            .flat_map(|track| &track.clips)
            .map(|clip| clip.id.as_str())
            .collect();
        describe::clip(&timeline, id)
            .with_context(|| format!("no clip named {id:?}; clips: {}", known.join(", ")))?
    } else {
        describe::overview(&timeline, range.map(|range| frames(&timeline, range)))
    };
    if as_json {
        println!("{}", json!({"ok": true, "text": text}));
    } else {
        print!("{text}");
    }
    Ok(())
}

/// `dukcut markers`.
pub fn markers_command(project: &Path, as_json: bool) -> Result<()> {
    let timeline = load(project)?;
    print_markers(as_json, &timeline);
    Ok(())
}

/// Prints `dukcut markers`: every marker, where it is and what plays there.
fn print_markers(as_json: bool, timeline: &Timeline) {
    let end = timeline.duration().as_secs_f64();
    let frame = |seconds: f64| Time::from_secs_f64(seconds).frame_index(timeline.fps);
    // What plays at a frame, top track first, as (track, clip).
    let playing = |at: i64| -> Vec<(String, String)> {
        timeline
            .tracks
            .iter()
            .rev()
            .flat_map(|track| {
                let clips = track.playing(at).map(|now| now.clips()).unwrap_or_default();
                clips
                    .into_iter()
                    .map(|(_, clip)| (track.id.clone(), clip.id.clone()))
            })
            .collect()
    };
    let mut entries = Vec::new();
    let mut lines = Vec::new();
    for placed in &timeline.markers {
        let times = placed.times();
        let past_end = times.is_some_and(|(start, _)| start > end + 1e-9);
        let first = times.map(|(start, _)| frame(start).min(timeline.frames - 1));
        let span = times
            .filter(|_| placed.span)
            .map(|range| frames(timeline, range));
        let here = first
            .filter(|_| !past_end)
            .map(&playing)
            .unwrap_or_default();
        entries.push(json!({
            "id": placed.id,
            "start": times.map(|(start, _)| start),
            "end": times.map(|(_, end)| end),
            "span": placed.span,
            "frame": first,
            "frames": span.as_ref().map(|range| [range.start, range.end]),
            "note": placed.note,
            "clip": placed.clip,
            "source": placed.source,
            "composition": placed.composition,
            "via": placed.via,
            "visible": times.is_some() && !past_end,
            "hidden": placed.hidden,
            "past_end": past_end,
            "playing": here.iter().map(|(track, clip)| json!({"track": track, "clip": clip})).collect::<Vec<_>>(),
        }));
        let place = match (span, first) {
            (Some(range), _) => format!("frames {}-{}", range.start, range.end),
            (None, Some(first)) => format!("frame {first}"),
            (None, None) => String::new(),
        };
        let extra = match (place.is_empty(), past_end, here.is_empty()) {
            (true, ..) => String::new(),
            (false, true, _) => format!("  {place}, past the end ({end:.3})"),
            (false, false, true) => format!("  {place}, nothing plays"),
            (false, false, false) => format!(
                "  {place}, plays {}",
                here.iter()
                    .map(|(_, clip)| clip.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        let line = describe::marker_line_with(placed, &extra);
        lines.push(line);
    }
    if as_json {
        println!("{}", json!({"ok": true, "markers": entries}));
    } else if lines.is_empty() {
        println!("no markers");
    } else {
        lines.iter().for_each(|line| println!("{line}"));
    }
}

/// `dukcut schema`.
pub fn schema_command(ops: bool, transcript: bool) -> Result<()> {
    let schema = if ops {
        schemars::schema_for!(Vec<Op>)
    } else if transcript {
        schemars::schema_for!(Transcript)
    } else {
        schemars::schema_for!(Project)
    };
    println!("{}", serde_json::to_string_pretty(&schema)?);
    Ok(())
}
