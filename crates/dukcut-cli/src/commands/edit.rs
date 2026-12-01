//! `edit`, `undo` and `redo`, and applying edit operations for the commands
//! that make them.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::edit::Op;
use dukcut_core::{Issue, Project, diff, edit};
use dukcut_engine::edits::Media;
use dukcut_engine::history;
use serde_json::Value;

use crate::common::{Invalid, compare_at, summary};
use crate::output::{self, Edited, Stepped, Summary, Yes};

/// `dukcut edit`.
pub fn edit_command(
    project: &Path,
    ops: &str,
    dry_run: bool,
    preview: Option<&Path>,
    as_json: bool,
) -> Result<()> {
    let ops = parse_ops(ops).map_err(|error| {
        Invalid::from(Issue {
            hint: Some("run `dukcut schema --ops` for the operations and their fields".into()),
            ..Issue::new("invalid_ops", "", error)
        })
    })?;
    apply_ops(project, &ops, dry_run, preview, &[], as_json)
}

/// `dukcut undo` (`steps` -1) and `dukcut redo` (1).
pub fn history_command(project: &Path, steps: isize, name: &str, as_json: bool) -> Result<()> {
    let moved = history::step(project, steps)
        .with_context(|| format!("cannot {name} {}", project.display()))?;
    let changes =
        moved.as_ref().map(
            |(from, to)| match (Project::parse(from), Project::parse(to)) {
                (Ok(from), Ok(to)) => diff::diff(&from, &to),
                _ => vec!["~ project text changed".to_string()],
            },
        );
    if as_json {
        output::print(&Stepped {
            ok: Yes,
            moved: moved.is_some(),
            changes: changes.unwrap_or_default(),
        });
    } else {
        match changes {
            Some(changes) => {
                changes.iter().for_each(|line| println!("{line}"));
                println!("ok  {name} applied");
            }
            None => println!("nothing to {name}"),
        }
    }
    Ok(())
}

/// Reads edit operations: one JSON object or an array of them, or `-` for stdin.
fn parse_ops(text: &str) -> Result<Vec<Op>, String> {
    let mut input = String::new();
    let text = match text {
        "-" => {
            std::io::stdin()
                .read_to_string(&mut input)
                .map_err(|error| error.to_string())?;
            input.as_str()
        }
        text => text,
    };
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("operations are not valid JSON: {error}"))?;
    let list = match value {
        Value::Array(list) => list,
        single => vec![single],
    };
    // Some operations analyse footage (stabilize, follow, sync…) for a
    // while: the stage of the progress names the operations.
    let mut names: Vec<&str> = Vec::new();
    for name in list.iter().filter_map(|op| op["op"].as_str()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    crate::progress::stage(&names.join(","));
    list.into_iter()
        .enumerate()
        .map(|(index, op)| {
            serde_json::from_value(op).map_err(|error| format!("operation {index}: {error}"))
        })
        .collect()
}

/// Applies edit operations to the project at `path`: all of them, or none
/// if any fails or leaves the project invalid.
pub fn apply_ops(
    path: &Path,
    ops: &[Op],
    dry_run: bool,
    preview: Option<&Path>,
    notes: &[String],
    as_json: bool,
) -> Result<()> {
    let before_text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let before = Project::parse(&before_text)
        .map_err(|error| Invalid::from(Issue::new("invalid_json", "", error.to_string())))?;
    let mut after = before.clone();
    let mut notes = notes.to_vec();
    let context = Media::new(path);
    for (index, op) in ops.iter().enumerate() {
        edit::apply_in(&mut after, op, &mut notes, &context).map_err(|error| {
            Invalid::from(Issue {
                hint: error.hint,
                ..Issue::new("edit_failed", format!("/{index}"), error.message)
            })
        })?;
    }
    let timeline = dukcut_engine::resolve(&after, path).map_err(Invalid)?;
    let changes = diff::diff(&before, &after);
    let saved = !dry_run && !changes.is_empty();
    if saved {
        let after_text = after.to_json();
        std::fs::write(path, &after_text)
            .with_context(|| format!("cannot write {}", path.display()))?;
        history::record(path, &before_text, &after_text).context("cannot record undo history")?;
    }
    let pictured = match preview {
        Some(output) => compare_at(&before, path, &timeline, output)?,
        None => false,
    };
    if as_json {
        output::print(&Edited {
            ok: Yes,
            saved,
            changes,
            preview: preview.filter(|_| pictured).map(Path::to_path_buf),
            summary: Summary::of(&timeline),
            notes,
        });
    } else {
        // A long batch (subtitles, for instance) is summarized past its first lines.
        changes.iter().take(20).for_each(|line| println!("{line}"));
        if changes.len() > 20 {
            println!("... and {} more changes", changes.len() - 20);
        }
        if changes.is_empty() {
            println!("no change");
        }
        notes.iter().for_each(|note| println!("note  {note}"));
        if let Some(output) = preview {
            match pictured {
                true => println!(
                    "preview  {}  (top: before, bottom: after)",
                    output.display()
                ),
                false => println!("preview  nothing to show: no frame changed"),
            }
        }
        println!(
            "{}  {}",
            if dry_run { "would be" } else { "ok" },
            summary(&timeline)
        );
    }
    Ok(())
}

/// Applies `ops` to the project at `path` and saves it with its undo
/// history, without asking the result to validate: `fetch` and `relink`
/// repair one part of a project that may still have other files missing.
/// Returns the changes, as `dukcut diff` lists them.
pub fn save_ops(path: &Path, ops: &[Op], dry_run: bool) -> Result<Vec<String>> {
    let before_text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let before = Project::parse(&before_text)
        .map_err(|error| Invalid::from(Issue::new("invalid_json", "", error.to_string())))?;
    let mut after = before.clone();
    let mut notes = Vec::new();
    let context = Media::new(path);
    for (index, op) in ops.iter().enumerate() {
        edit::apply_in(&mut after, op, &mut notes, &context).map_err(|error| {
            Invalid::from(Issue {
                hint: error.hint,
                ..Issue::new("edit_failed", format!("/{index}"), error.message)
            })
        })?;
    }
    let changes = diff::diff(&before, &after);
    if !dry_run && !changes.is_empty() {
        let after_text = after.to_json();
        std::fs::write(path, &after_text)
            .with_context(|| format!("cannot write {}", path.display()))?;
        history::record(path, &before_text, &after_text).context("cannot record undo history")?;
    }
    Ok(changes)
}
