//! `probe`, `validate`, `describe`, `markers` and `schema`: what a file or
//! a project holds.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use clap::CommandFactory;
use dukcut_core::edit::Op;
use dukcut_core::transcript::Transcript;
use dukcut_core::{FrameRate, Project, Time, Timeline, describe};
use serde_json::{Map, Value};

use crate::cli::SchemaArgs;
use crate::common::{
    Hinted, Invalid, frame_at, frames, load_variant, optional_range, summary, time_arg,
};
use crate::output::{
    self, ChapterEntry, ChaptersAnswer, Described, FileChapter, MarkerEntry, Markers, Playing,
    Probed, Summary, Validated, Yes,
};

/// `dukcut measure`.
pub fn measure_command(path: &Path, as_json: bool) -> Result<()> {
    use crate::common::load;
    let timeline = if path == Path::new("-") {
        let json = std::io::read_to_string(std::io::stdin().lock())?;
        let project = Project::read_json(&json).map_err(Invalid::from)?;
        dukcut_engine::resolve(&project, Path::new("./project.json")).map_err(Invalid)?
    } else {
        load(path)?
    };
    let texts = dukcut_engine::measure_text(&timeline)?;
    if as_json {
        output::print(&output::Measured {
            ok: Yes,
            texts: texts
                .into_iter()
                .map(|(id, width, height)| output::TextSize {
                    id: id.to_owned(),
                    width,
                    height,
                })
                .collect(),
        });
    } else {
        for (id, width, height) in texts {
            println!("{id}  {width}x{height}");
        }
    }
    Ok(())
}

/// `dukcut probe`.
pub fn probe_command(file: &Path, fps: FrameRate, as_json: bool) -> Result<()> {
    let info = dukcut_media::probe(file)
        .with_context(|| format!("cannot read {}", file.display()))?
        .at_rate(fps);
    // A sequence is many files, none of which holds chapters or tags.
    let labels = match info.sequence {
        Some(_) => Default::default(),
        None => {
            dukcut_media::labels(file).with_context(|| format!("cannot read {}", file.display()))?
        }
    };
    if as_json {
        let probed = Probed {
            info,
            chapters: (labels.chapters.iter())
                .map(|chapter| FileChapter {
                    start: micro(chapter.start.as_secs_f64()),
                    end: micro(chapter.end.as_secs_f64()),
                    title: chapter.title.clone(),
                })
                .collect(),
            tags: labels.tags.into_iter().collect(),
        };
        match crate::progress::json() {
            true => crate::progress::done(serde_json::to_value(&probed)?),
            false => println!("{}", serde_json::to_string(&probed)?),
        }
    } else {
        println!("duration  {}", info.duration);
        if let Some(sequence) = &info.sequence {
            println!(
                "sequence  {} files from number {}, played at {} fps (--fps, or the asset's fps)",
                sequence.frames, sequence.first, fps
            );
        }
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
            if video.variable_frame_rate {
                println!(
                    "rate      variable: frames at irregular times, {} fps on average; each is shown from its own time (dukcut check reports it)",
                    video.fps
                );
            }
            if video.alpha {
                println!(
                    "alpha     transparent where the picture is clear: the tracks beneath show through"
                );
            }
            if video.alpha_undecodable {
                println!(
                    "alpha     the file has transparency this dukcut cannot decode (VP8/VP9 alpha needs libvpx): drawn opaque (dukcut check reports it)"
                );
            }
            if video.rotation_ignored {
                println!(
                    "rotation  asked for, but not a quarter turn: drawn as stored (dukcut check reports it)"
                );
            } else if video.rotation != 0 || video.mirrored {
                let mirrored = if video.mirrored {
                    "mirrored, then "
                } else {
                    ""
                };
                println!(
                    "rotation  {mirrored}turned {}° clockwise to be shown upright, as the file asks",
                    video.rotation
                );
            }
        }
        // Every stream, by the number a clip's audio.stream names it by,
        // when there are several; the main one is marked.
        let several = info.audio_streams.len() > 1;
        let main = info.audio.as_ref().map(|audio| audio.stream);
        let streams = match several {
            true => info.audio_streams.iter().collect(),
            false => info.audio.iter().collect::<Vec<_>>(),
        };
        for audio in streams {
            // Mono and stereo say nothing more than their channel count.
            let layout = match &audio.layout {
                _ if audio.channels <= 2 => String::new(),
                Some(layout) => format!(" {layout} ({})", audio.channel_names.join(" ")),
                None => " (channels not named)".into(),
            };
            let number = match several {
                true => format!(
                    " stream {}{}",
                    audio.stream,
                    if main == Some(audio.stream) {
                        " (main)"
                    } else {
                        ""
                    }
                ),
                false => String::new(),
            };
            println!(
                "audio    {number} {} {} Hz {} ch{layout}",
                audio.codec, audio.sample_rate, audio.channels
            );
        }
        for chapter in &labels.chapters {
            println!(
                "chapter   {:.3}-{:.3} {:?}",
                chapter.start.as_secs_f64(),
                chapter.end.as_secs_f64(),
                chapter.title
            );
        }
        for (name, value) in &labels.tags {
            println!("tag       {name} {value:?}");
        }
    }
    Ok(())
}

/// Seconds to the microsecond.
fn micro(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

/// `dukcut markers --chapters`: the chapters a render writes, as lines for
/// a video description.
pub fn chapters_command(
    project: &Path,
    variant: Option<&str>,
    range: &Option<String>,
    as_json: bool,
) -> Result<()> {
    let timeline = load_variant(project, variant)?;
    let range = optional_range(&timeline, range)?
        .map_or(0..timeline.frames, |range| frames(&timeline, range));
    let chapters = dukcut_core::marker::chapters(&timeline, &range);
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let entries: Vec<ChapterEntry> = chapters
        .into_iter()
        .map(|chapter| ChapterEntry {
            start: micro(seconds(chapter.start)),
            end: micro(seconds(chapter.end)),
            frames: [chapter.start, chapter.end],
            timestamp: timestamp(seconds(chapter.start)),
            title: chapter.title,
            marker: chapter.marker,
        })
        .collect();
    if as_json {
        output::print(&ChaptersAnswer {
            ok: Yes,
            chapters: entries,
        });
    } else if entries.is_empty() {
        println!("no chapters: give a marker a \"chapter\" title");
    } else {
        for entry in &entries {
            println!("{} {}", entry.timestamp, entry.title);
        }
    }
    Ok(())
}

/// Whole seconds as a video description writes a chapter's start: `M:SS`,
/// `H:MM:SS` from an hour on. Rounded down, so it never points past the
/// chapter's first frame.
fn timestamp(seconds: f64) -> String {
    let whole = (seconds + 1e-6).floor() as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole / 60 % 60, whole % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// `dukcut validate`.
pub fn validate_command(project: &Path, variant: Option<&str>, as_json: bool) -> Result<()> {
    let timeline = load_variant(project, variant)?;
    if as_json {
        output::print(&Validated {
            ok: Yes,
            summary: Summary::of(&timeline),
        });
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
    variant: Option<&str>,
    as_json: bool,
) -> Result<()> {
    let (timeline, revision) =
        dukcut_engine::load_with_revision(project, variant).map_err(crate::common::Invalid)?;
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
        output::print(&Described {
            ok: Yes,
            revision,
            text,
        });
    } else {
        print!("{text}");
    }
    Ok(())
}

/// `dukcut markers`.
pub fn markers_command(project: &Path, variant: Option<&str>, as_json: bool) -> Result<()> {
    let timeline = load_variant(project, variant)?;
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
        entries.push(MarkerEntry {
            marker: placed.clone(),
            frame: first,
            frames: span.as_ref().map(|range| [range.start, range.end]),
            visible: times.is_some() && !past_end,
            past_end,
            playing: here
                .iter()
                .map(|(track, clip)| Playing {
                    track: track.clone(),
                    clip: clip.clone(),
                })
                .collect(),
        });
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
        output::print(&Markers {
            ok: Yes,
            markers: entries,
        });
    } else if lines.is_empty() {
        println!("no markers");
    } else {
        lines.iter().for_each(|line| println!("{line}"));
    }
}

/// `dukcut presets`.
pub fn presets_command(as_json: bool) -> Result<()> {
    let presets = dukcut_engine::preset::PRESETS;
    if as_json {
        output::print(&output::PresetsAnswer { ok: Yes, presets });
        return Ok(());
    }
    for preset in presets {
        let mut limits = Vec::new();
        if let Some([w, h]) = preset.aspect {
            limits.push(format!("{w}:{h}"));
        }
        if let Some(seconds) = preset.max_duration {
            limits.push(format!("at most {seconds}s"));
        }
        if let Some(fps) = preset.max_fps {
            limits.push(format!("{fps} fps"));
        }
        if let Some([w, h]) = preset.max_size {
            limits.push(format!("up to {w}x{h}"));
        }
        println!("{:<8}  {}", preset.name, preset.description);
        println!(
            "          {} crf {}, AAC {} kb/s, {} LUFS, .{}; {}",
            preset.codec.name(),
            preset.crf,
            preset.audio_bitrate / 1000,
            preset.loudness,
            preset.extensions.join("/."),
            limits.join(", ")
        );
    }
    Ok(())
}

/// `dukcut encoders`.
pub fn encoders_command(as_json: bool) -> Result<()> {
    let mut entries: Vec<output::EncoderEntry> = dukcut_engine::VIDEO_CODECS
        .into_iter()
        .map(|codec| {
            let encoder = codec.encoder();
            output::EncoderEntry {
                codec: codec.name().into(),
                kind: "software".into(),
                encoder: encoder.map_or_else(|| codec.software_encoders().join(" or "), Into::into),
                available: encoder.is_some(),
                reason: encoder
                    .is_none()
                    .then(|| "not in this dukcut's FFmpeg".to_string()),
            }
        })
        .collect();
    entries.extend(
        dukcut_engine::hardware_encoders(1920, 1080)
            .into_iter()
            .map(|status| output::EncoderEntry {
                codec: status.codec.name().into(),
                kind: status.hardware.name().into(),
                encoder: status.encoder.into(),
                available: status.available,
                reason: status.reason,
            }),
    );
    if as_json {
        output::print(&output::EncodersAnswer {
            ok: Yes,
            encoders: entries,
        });
        return Ok(());
    }
    for entry in &entries {
        let state = match &entry.reason {
            None => "available".to_string(),
            Some(reason) => format!("no: {reason}"),
        };
        println!(
            "{:<7} {:<13} {:<20} {state}",
            entry.codec, entry.kind, entry.encoder
        );
    }
    Ok(())
}

/// `dukcut fonts`.
pub fn fonts_command(query: Option<&str>, project: Option<&Path>, as_json: bool) -> Result<()> {
    use dukcut_engine::fonts::{self, Lookup};
    let dirs = match project {
        Some(path) => {
            let read = dukcut_engine::read(path).map_err(crate::common::Invalid)?;
            dukcut_core::font_dirs(&read, path.parent().unwrap_or(Path::new("")))
        }
        None => Vec::new(),
    };
    let Some(query) = query else {
        let faces: Vec<output::FontFace> = fonts::list(&dirs).into_iter().map(Into::into).collect();
        if as_json {
            output::print(&output::FontsAnswer {
                ok: Yes,
                fonts: faces,
                query: None,
            });
            return Ok(());
        }
        let mut family = None;
        for face in &faces {
            if family.as_ref() != Some(&face.family) {
                let place = if face.project { "  (project)" } else { "" };
                println!("{}{place}", face.family);
                family = Some(face.family.clone());
            }
            let stretch = face
                .stretch
                .as_ref()
                .map_or_else(String::new, |s| format!(" {s}"));
            let index = match face.index {
                0 => String::new(),
                index => format!(" #{index}"),
            };
            let variable = if face.variable { "  variable" } else { "" };
            println!(
                "  {:<24} {:>3}  {}{index}{variable}",
                format!("{}{stretch}", face.style),
                face.weight,
                face.path
            );
        }
        return Ok(());
    };
    let answer = match fonts::find(query, &dirs) {
        Lookup::Found(found) => output::FontQuery {
            query: query.to_string(),
            found: Some(found.face.into()),
            missing: found.missing,
            similar: Vec::new(),
        },
        Lookup::NotFound { similar } => output::FontQuery {
            query: query.to_string(),
            found: None,
            missing: Vec::new(),
            similar,
        },
    };
    if as_json {
        output::print(&output::FontsAnswer {
            ok: Yes,
            fonts: Vec::new(),
            query: Some(answer),
        });
        return Ok(());
    }
    match &answer.found {
        Some(face) => {
            let place = if face.project { "project" } else { "installed" };
            println!("{}: {} {} ({place})", answer.query, face.family, face.style);
            println!(
                "  {}{}",
                face.path,
                match face.index {
                    0 => String::new(),
                    index => format!(" #{index}"),
                }
            );
            if !answer.missing.is_empty() {
                println!(
                    "  not exact: it has no {}; the nearest face is drawn",
                    answer.missing.join(" or ")
                );
            }
            if face.variable {
                println!("  variable font: drawn at its default instance");
            }
        }
        None => {
            println!("{}: no such font; the default font is drawn", answer.query);
            if !answer.similar.is_empty() {
                println!("  close names: {}", answer.similar.join(", "));
            }
        }
    }
    Ok(())
}

/// Walk the unbuilt clap tree, before it adds help and copies global flags.
fn command_options(cmd: &clap::Command, path: &str, options: &mut BTreeMap<String, Vec<String>>) {
    if path.is_empty() || !cmd.has_subcommands() {
        let mut flags: Vec<_> = cmd
            .get_arguments()
            .filter(|arg| !arg.is_hide_set())
            .filter_map(|arg| arg.get_long())
            .map(|flag| format!("--{flag}"))
            .collect();
        flags.sort();
        let key = if path.is_empty() { "global" } else { path };
        options.insert(key.to_owned(), flags);
    }
    for sub in cmd.get_subcommands().filter(|sub| !sub.is_hide_set()) {
        let name = format!("{path} {}", sub.get_name());
        command_options(sub, name.trim_start(), options);
    }
}

fn operation_schemas(root: &Value) -> Result<&[Value]> {
    root["$defs"]["Op"]["oneOf"]
        .as_array()
        .map(Vec::as_slice)
        .context("missing operation schemas")
}

/// `dukcut capabilities`.
pub fn capabilities_command(as_json: bool) -> Result<()> {
    let mut options = BTreeMap::new();
    command_options(&crate::cli::Cli::command(), "", &mut options);
    let mut ops = operation_schemas(schemars::schema_for!(Vec<Op>).as_value())?
        .iter()
        .map(|op| {
            op["properties"]["op"]["const"]
                .as_str()
                .map(str::to_owned)
                .context("missing operation name")
        })
        .collect::<Result<Vec<_>>>()?;
    ops.sort();
    let answer = output::CapabilitiesAnswer {
        ok: Yes,
        version: env!("CARGO_PKG_VERSION"),
        features: vec![
            #[cfg(feature = "static-ffmpeg")]
            "static-ffmpeg",
            #[cfg(feature = "whisper")]
            "whisper",
        ],
        commands: options
            .keys()
            .filter(|name| *name != "global")
            .cloned()
            .collect(),
        options,
        ops,
    };
    if as_json {
        output::print(&answer);
    } else {
        println!("dukcut {}", answer.version);
        println!(
            "features  {}",
            if answer.features.is_empty() {
                "none".to_owned()
            } else {
                answer.features.join(", ")
            }
        );
        for (name, flags) in answer.options {
            println!("{name}  {}", flags.join(" "));
        }
        println!("edit operations  {}", answer.ops.join(", "));
    }
    Ok(())
}

/// `dukcut schema`.
pub fn schema_command(args: &SchemaArgs) -> Result<()> {
    let schema = if args.answers || args.command.is_some() {
        output::schema()
    } else if args.ops || args.op.is_some() {
        schemars::schema_for!(Vec<Op>)
    } else if args.transcript {
        schemars::schema_for!(Transcript)
    } else {
        schemars::schema_for!(Project)
    };
    let unknown = |kind: &str, name: &str, command: &str| {
        Invalid::from(
            dukcut_core::Issue::new("invalid_argument", "", format!("unknown {kind} {name:?}"))
                .with_hint(format!(
                    "run `dukcut schema{command}` to see available names"
                )),
        )
    };
    let root = schema.as_value();
    let schema = if let Some(name) = &args.op {
        let op = operation_schemas(root)?
            .iter()
            .find(|op| op["properties"]["op"]["const"] == *name)
            .ok_or_else(|| unknown("operation", name, " --ops"))?;
        scoped_schema(root, op, name)?
    } else if let Some(name) = &args.command {
        let answer = root["properties"]
            .get(name)
            .ok_or_else(|| unknown("command answer", name, " --answers"))?;
        scoped_schema(root, answer, name)?
    } else if let Some(name) = &args.section {
        let (key, section) = ["$defs", "properties"]
            .into_iter()
            .filter_map(|key| root[key].as_object())
            .flatten()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            // The nullable field `metadata` differs from its type `Metadata`.
            .min_by_key(|(key, _)| *key != name)
            .ok_or_else(|| unknown("project section", name, ""))?;
        scoped_schema(root, section, key)?
    } else {
        schema
    };
    if args.compact || crate::progress::json() {
        output::print(&schema);
    } else {
        println!("{}", serde_json::to_string_pretty(&schema)?);
    }
    Ok(())
}

/// Lift a single schema to the root, carrying only definitions it uses.
fn scoped_schema(root: &Value, node: &Value, title: &str) -> Result<schemars::Schema> {
    let mut selected = node.clone();
    if let Some(reference) = node["$ref"]
        .as_str()
        .filter(|_| node.as_object().is_some_and(|o| o.len() == 1))
    {
        selected = root
            .pointer(reference.trim_start_matches('#'))
            .context("missing schema definition")?
            .clone();
    }
    let mut defs = Map::new();
    collect_defs(root, &selected, &mut defs)?;
    selected["$schema"] = root["$schema"].clone();
    selected["title"] = title.into();
    if !defs.is_empty() {
        selected["$defs"] = Value::Object(defs);
    }
    Ok(schemars::Schema::try_from(selected)?)
}

fn collect_defs(root: &Value, node: &Value, defs: &mut Map<String, Value>) -> Result<()> {
    match node {
        Value::Object(fields) => {
            if let Some(name) = node["$ref"]
                .as_str()
                .and_then(|r| r.strip_prefix("#/$defs/"))
                && !defs.contains_key(name)
            {
                let definition = root["$defs"]
                    .get(name)
                    .with_context(|| format!("missing schema definition {name}"))?;
                // Insert before descending so recursive types terminate.
                defs.insert(name.to_owned(), definition.clone());
                collect_defs(root, definition, defs)?;
            }
            for child in fields.values() {
                collect_defs(root, child, defs)?;
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_defs(root, child, defs)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamps_read_as_a_video_description_writes_them() {
        let cases = [
            (0.0, "0:00"),
            (9.99, "0:09"),
            (61.0, "1:01"),
            (3599.5, "59:59"),
            (3600.0, "1:00:00"),
            (3725.0, "1:02:05"),
        ];
        for (seconds, expected) in cases {
            assert_eq!(super::timestamp(seconds), expected);
        }
    }
}
