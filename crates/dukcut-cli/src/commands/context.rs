//! A compact handoff, including when the project cannot yet render.

use std::path::Path;

use anyhow::Result;
use dukcut_core::{Issue, project::Clip};

use crate::common::{Invalid, report};
use crate::output::{self, ContextAnswer, ContextClip, Yes};

const CLIPS: usize = 50;
const PROBLEMS: usize = 10;
const DECISIONS: usize = 20;

fn shorten(value: &mut String, truncated: &mut bool) {
    if let Some((end, _)) = value.char_indices().nth(240) {
        value.truncate(end);
        value.push('…');
        *truncated = true;
    }
}

fn source(clip: &Clip) -> (&'static str, Option<&str>) {
    if let Some(asset) = &clip.asset {
        ("asset", Some(asset))
    } else if let Some(composition) = &clip.composition {
        ("composition", Some(composition))
    } else if let Some(text) = &clip.text {
        ("text", Some(&text.content))
    } else if clip.shape.is_some() {
        ("shape", None)
    } else if clip.scene.is_some() {
        ("scene", None)
    } else if clip.visualizer.is_some() {
        ("visualizer", None)
    } else if clip.adjustment.is_some() {
        ("adjustment", None)
    } else {
        ("unknown", None)
    }
}

// The shared reporter prints these fields verbatim, including project paths.
fn escape_diagnostics(issues: &mut [Issue]) {
    for issue in issues {
        issue.path = issue.path.escape_debug().to_string();
        issue.message = issue.message.escape_debug().to_string();
        if let Some(hint) = &mut issue.hint {
            *hint = hint.escape_debug().to_string();
        }
    }
}

pub fn context_command(path: &Path, as_json: bool) -> Result<()> {
    let (project, revision) = dukcut_engine::read_with_revision(path).map_err(|mut issues| {
        if !as_json {
            escape_diagnostics(&mut issues);
        }
        Invalid(issues)
    })?;
    let (duration, mut problems) = match dukcut_engine::resolve(&project, path) {
        Ok(timeline) => (Some(timeline.duration()), Vec::new()),
        Err(issues) => (None, issues),
    };
    let mut truncated = problems.len() > PROBLEMS;
    problems.truncate(PROBLEMS);
    for issue in &mut problems {
        shorten(&mut issue.path, &mut truncated);
        shorten(&mut issue.message, &mut truncated);
        if let Some(hint) = &mut issue.hint {
            shorten(hint, &mut truncated);
        }
    }

    let mut decisions = Vec::new();
    let mut note = |kind: &str, id: &str, value: &Option<String>| {
        if let Some(text) = value.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if decisions.len() == DECISIONS {
                truncated = true;
                return;
            }
            let mut line = format!("{kind}{id}: {text}");
            shorten(&mut line, &mut truncated);
            decisions.push(line);
        }
    };
    note("project", "", &project.note);
    for marker in &project.markers {
        note("@", &marker.id, &marker.note);
    }
    for track in &project.tracks {
        note("track ", &track.id, &track.note);
        for clip in &track.clips {
            note("clip ", &clip.id, &clip.note);
            for marker in &clip.markers {
                note("@", &marker.id, &marker.note);
            }
        }
    }

    let clip_count = project.tracks.iter().map(|track| track.clips.len()).sum();
    truncated |= clip_count > CLIPS;
    let clips = project
        .tracks
        .iter()
        .flat_map(|track| track.clips.iter().map(move |clip| (&track.id, clip)))
        .take(CLIPS)
        .map(|(track, clip)| {
            let (kind, source) = source(clip);
            let mut short = |s: &str| {
                let mut text = s.to_owned();
                shorten(&mut text, &mut truncated);
                text
            };
            ContextClip {
                track: short(track),
                id: short(&clip.id),
                kind,
                source: source.map(short),
                start: clip.start,
                source_in: clip.source_in,
                duration: clip.duration,
            }
        })
        .collect();

    let answer = ContextAnswer {
        ok: Yes,
        revision,
        width: project.output.width,
        height: project.output.height,
        fps: project.output.fps,
        duration,
        tracks: project.tracks.len(),
        clip_count,
        clips,
        problems,
        decisions,
        truncated,
    };
    if as_json {
        output::print(&answer);
    } else {
        print_context(answer);
    }
    Ok(())
}

fn print_context(mut answer: ContextAnswer) {
    println!("revision {}", answer.revision);
    println!(
        "{}x{} at {} fps, {} tracks, {} clips",
        answer.width, answer.height, answer.fps, answer.tracks, answer.clip_count
    );
    if let Some(duration) = answer.duration {
        println!("duration {duration}");
    }
    for clip in &answer.clips {
        println!(
            "  {} / {}  {}s +{}s (in {}s)  {} {}",
            clip.track.escape_debug(),
            clip.id.escape_debug(),
            clip.start,
            clip.duration,
            clip.source_in,
            clip.kind,
            clip.source.as_deref().unwrap_or_default().escape_debug()
        );
    }
    println!("Problems");
    if answer.problems.is_empty() {
        println!("  none");
    } else {
        escape_diagnostics(&mut answer.problems);
        report(&answer.problems, false);
    }
    println!("Decisions");
    if answer.decisions.is_empty() {
        println!("  none recorded");
    }
    for decision in &answer.decisions {
        println!("  {decision:?}");
    }
    if answer.truncated {
        println!(
            "Some entries were omitted or shortened. See the project file and run dukcut validate for all problems."
        );
    }
}
