//! `edit`, `undo` and `redo`, and applying edit operations for the commands
//! that make them.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::edit::Op;
use dukcut_core::{Issue, Project, diff, edit, sha256};
use dukcut_engine::edits::Media;
use dukcut_engine::history;
use serde_json::Value;

use crate::common::{Hinted, Invalid, compare_at, summary};
use crate::output::{self, Edited, Stepped, Summary, Yes};

/// `dukcut edit`.
pub fn edit_command(
    project: &Path,
    ops: &str,
    dry_run: bool,
    preview: Option<&Path>,
    as_json: bool,
    idempotency_key: Option<&str>,
    if_revision: Option<&str>,
) -> Result<()> {
    if idempotency_key.is_some_and(|key| key.trim().is_empty()) {
        return Err(Invalid::from(Issue::new(
            "invalid_argument",
            "",
            "--idempotency-key cannot be empty",
        ))
        .into());
    }
    let (ops, digest) = parse_ops(ops, idempotency_key.is_some()).map_err(|error| {
        Invalid::from(Issue {
            hint: Some("run `dukcut schema --ops` for the operations and their fields".into()),
            ..Issue::new("invalid_ops", "", error)
        })
    })?;
    let mut editing = Editing::open(project, dry_run)?;
    editing.receipt = idempotency_key.zip(digest.as_deref());
    if let Some((key, requested)) = editing.receipt
        && let Some(previous) = editing.transaction.receipt(key)
    {
        if previous != requested {
            return Err(Invalid::from(
                Issue::new(
                    "idempotency_conflict",
                    "",
                    "this idempotency key was already used for different operations",
                )
                .with_hint("use a new key for a new edit"),
            )
            .into());
        }
        // A retry may still carry the revision from before the first save.
        editing.replayed = true;
    } else if let Some(expected) = if_revision {
        let actual = sha256::hex(editing.transaction.text().as_bytes());
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(Invalid::from(
                Issue::new(
                    "revision_conflict",
                    "",
                    format!("expected revision {expected}, current revision is {actual}"),
                )
                .with_hint(
                    "describe the project again and review the edit against the new revision",
                ),
            )
            .into());
        }
    }
    editing.apply_ops(&ops, preview, &[], as_json)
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
fn parse_ops(text: &str, keyed: bool) -> Result<(Vec<Op>, Option<String>), String> {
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
    // Map keys are sorted. Whitespace, field order and a single operation
    // wrapped in an array do not change the request.
    let digest = keyed.then(|| sha256::hex(&serde_json::to_vec(&list).expect("JSON serializes")));
    let ops = list
        .into_iter()
        .enumerate()
        .map(|(index, op)| {
            serde_json::from_value(op).map_err(|error| format!("operation {index}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((ops, digest))
}

/// Hold the project lock while deriving operations as well as saving them.
pub struct Editing<'a> {
    path: &'a Path,
    transaction: history::Transaction,
    dry_run: bool,
    receipt: Option<(&'a str, &'a str)>,
    replayed: bool,
}

impl<'a> Editing<'a> {
    pub fn open(path: &'a Path, dry_run: bool) -> Result<Self> {
        let transaction = history::Transaction::open(path, dry_run)
            .with_context(|| format!("cannot open {} for editing", path.display()))?;
        Ok(Self {
            path,
            transaction,
            dry_run,
            receipt: None,
            replayed: false,
        })
    }

    pub fn project(&self) -> Result<Project> {
        Project::read_json(self.transaction.text()).map_err(|issue| Invalid::from(issue).into())
    }

    fn changed(&self, ops: &[Op], notes: &mut Vec<String>) -> Result<(Project, Project)> {
        let before = self.project()?;
        let mut after = before.clone();
        let context = Media::new(self.path);
        for (index, op) in ops.iter().enumerate() {
            edit::apply_in(&mut after, op, notes, &context).map_err(|error| {
                Invalid::from(Issue {
                    hint: error.hint,
                    ..Issue::new("edit_failed", format!("/{index}"), error.message)
                })
            })?;
        }
        Ok((before, after))
    }

    /// Save with undo history, even when other missing assets prevent
    /// validation. Used by fetch and relink to repair broken projects.
    pub fn save_ops(self, ops: &[Op]) -> Result<Vec<String>> {
        let (before, after) = self.changed(ops, &mut Vec::new())?;
        let changes = diff::diff(&before, &after);
        if !self.dry_run && !changes.is_empty() {
            self.transaction
                .save(&after.to_json(), None)
                .with_context(|| format!("cannot save {}", self.path.display()))?;
        }
        Ok(changes)
    }

    pub fn apply_ops(
        self,
        ops: &[Op],
        preview: Option<&Path>,
        notes: &[String],
        as_json: bool,
    ) -> Result<()> {
        self.apply_and_report(ops, preview, notes, as_json, || Ok(()))
    }

    /// A failed auxiliary write after commit must not invite a second edit.
    pub fn apply_and_report(
        self,
        ops: &[Op],
        preview: Option<&Path>,
        notes: &[String],
        as_json: bool,
        record: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let Self {
            path,
            dry_run,
            replayed,
            ..
        } = self;
        let mut notes = notes.to_vec();
        let (before, after) = self.changed(if replayed { &[] } else { ops }, &mut notes)?;
        let timeline = dukcut_engine::resolve(&after, path).map_err(Invalid)?;
        let changes = diff::diff(&before, &after);
        let saved = !dry_run && !changes.is_empty();
        let pictured = match preview {
            Some(output) if !replayed => {
                self.transaction.check_output(output)?;
                compare_at(&before, path, &timeline, output)?
            }
            _ => false,
        };
        let text = if saved {
            after.to_json()
        } else {
            self.transaction.text().to_owned()
        };
        let revision = sha256::hex(text.as_bytes());
        if saved || (!dry_run && !replayed && self.receipt.is_some()) {
            self.transaction
                .save(&text, self.receipt)
                .with_context(|| format!("cannot save {}", path.display()))?;
        }
        if !dry_run
            && !replayed
            && let Err(error) = record()
        {
            notes.push(format!("{error:#}"));
        }
        if as_json {
            output::print(&Edited {
                ok: Yes,
                revision,
                replayed,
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
            if replayed {
                println!("already applied");
            } else if changes.is_empty() {
                println!("no change");
            }
            notes.iter().for_each(|note| println!("note  {note}"));
            if let Some(output) = preview.filter(|_| !replayed) {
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
}
