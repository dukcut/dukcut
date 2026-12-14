//! What several commands share: loading a project, reporting its problems,
//! reading times and ranges, and summing a timeline up.

use std::fmt;
use std::ops::Range;
use std::path::Path;

use anyhow::Result;
use dukcut_core::{Issue, Project, Time, Timeline, marker};
use dukcut_engine::stills;

use crate::output::{self, InvalidAnswer, No};

/// The project, an argument or an edit is at fault. A command returns it
/// as its error, and `main` reports the issues and exits with `INVALID`
/// rather than printing an error.
#[derive(Debug)]
pub struct Invalid(pub Vec<Issue>);

impl From<Issue> for Invalid {
    fn from(issue: Issue) -> Self {
        Invalid(vec![issue])
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let messages: Vec<&str> = self.0.iter().map(|issue| issue.message.as_str()).collect();
        write!(f, "{}", messages.join("; "))
    }
}

impl std::error::Error for Invalid {}

/// Prints a project's problems.
pub fn report(issues: &[Issue], as_json: bool) {
    if as_json {
        output::print(&InvalidAnswer { ok: No, issues });
    } else {
        for Issue {
            code,
            path,
            message,
            hint,
        } in issues
        {
            let location = if path.is_empty() {
                String::new()
            } else {
                format!("{path}  ")
            };
            println!("error  {code}  {location}{message}");
            if let Some(hint) = hint {
                println!("       fix: {hint}");
            }
        }
    }
}

/// Loads a project, failing with its problems when it has any.
pub fn load(project: &Path) -> Result<Timeline, Invalid> {
    dukcut_engine::load(project).map_err(Invalid)
}

/// Loads a project, or its variant `variant` when one is named.
pub fn load_variant(project: &Path, variant: Option<&str>) -> Result<Timeline, Invalid> {
    dukcut_engine::load_variant(project, variant).map_err(Invalid)
}

/// The seconds a `--at` stands for: a number, or a marker on the timeline.
pub fn time_arg(timeline: &Timeline, flag: &str, text: &str) -> Result<f64, Invalid> {
    marker::seconds(text, &timeline.markers)
        .map_err(|error| argument_issue(flag, text, error).into())
}

/// The seconds a `--range` stands for: `START:END`, each a number or a
/// marker, or `@id` for a marker that spans a stretch.
fn range_arg(timeline: &Timeline, text: &str) -> Result<(f64, f64), Invalid> {
    marker::range(text, &timeline.markers)
        .map_err(|error| argument_issue("--range", text, error).into())
}

pub fn argument_issue(flag: &str, text: &str, error: marker::RefError) -> Issue {
    let mut issue = Issue::new(
        "invalid_argument",
        "",
        format!("{flag} {text}: {}", error.message),
    );
    issue.hint = error.hint;
    issue
}

/// `range` read with [`range_arg`], when there is one.
pub fn optional_range(
    timeline: &Timeline,
    range: &Option<String>,
) -> Result<Option<(f64, f64)>, Invalid> {
    range
        .as_deref()
        .map(|text| range_arg(timeline, text))
        .transpose()
}

pub fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// The output frame on screen at `seconds`, kept inside the timeline.
pub fn frame_at(timeline: &Timeline, seconds: f64) -> i64 {
    Time::from_secs_f64(seconds)
        .frame_index(timeline.fps)
        .clamp(0, timeline.frames - 1)
}

pub fn frames(timeline: &Timeline, (start, end): (f64, f64)) -> Range<i64> {
    let frame = |seconds| {
        Time::from_secs_f64(seconds)
            .round_to_frame(timeline.fps)
            .min(timeline.frames)
    };
    frame(start)..frame(end)
}

/// Writes a before/after picture of what differs between a project and its
/// edited timeline. Returns whether there was anything to show.
pub fn compare_at(
    before: &Project,
    before_path: &Path,
    after: &Timeline,
    output: &Path,
    check_output: impl FnOnce() -> std::io::Result<()>,
) -> Result<bool> {
    // A project that was invalid before the edit has no "before" to show.
    let Ok(before) = dukcut_engine::resolve(before, before_path) else {
        return Ok(false);
    };
    match stills::compare(&before, after, 4, 480)? {
        Some(image) => {
            check_output()?;
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)?;
            }
            // Replace the directory entry, never truncate a hard-linked snapshot.
            publish(output, |file| image.write_png(file))?;
            Ok(true)
        }
        None => Ok(false),
    }
}

pub fn summary(timeline: &Timeline) -> String {
    format!(
        "{} tracks, {} clips, {}, {} frames, {}x{} @ {} fps",
        timeline.tracks.len(),
        timeline.clip_count(),
        timeline.duration(),
        timeline.frames,
        timeline.width,
        timeline.height,
        timeline.fps
    )
}

/// An issue with what to do about it.
pub trait Hinted {
    fn with_hint(self, hint: impl Into<String>) -> Self;
}

impl Hinted for Issue {
    fn with_hint(self, hint: impl Into<String>) -> Self {
        Issue {
            hint: Some(hint.into()),
            ..self
        }
    }
}

/// Publish a complete auxiliary file without truncating the previous copy.
pub fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    publish(&dir.join(name), |mut file| Ok(file.write_all(bytes)?))
}

fn publish(path: &Path, write: impl FnOnce(std::fs::File) -> Result<()>) -> Result<()> {
    use anyhow::Context;
    use std::{fs, io};
    let result = (|| -> Result<()> {
        let name = path
            .file_name()
            .context("missing output filename")?
            .to_string_lossy();
        let permissions = match fs::metadata(path) {
            Ok(meta) if meta.is_file() => {
                // Permission to rename in the directory alone cannot authorize a write.
                if meta.permissions().readonly() {
                    anyhow::bail!("destination is read-only");
                }
                fs::File::options().write(true).open(path)?;
                Some(meta.permissions())
            }
            Ok(_) => anyhow::bail!("destination is not a regular file"),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        for attempt in 0.. {
            let temp = path.with_file_name(format!(".{name}.{}.{attempt}.tmp", std::process::id()));
            let file = match fs::File::create_new(&temp) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            };
            let replaced = (|| -> Result<()> {
                if let Some(permissions) = permissions {
                    file.set_permissions(permissions)?;
                }
                write(file)?;
                fs::rename(&temp, path)?;
                Ok(())
            })();
            if replaced.is_err() {
                let _ = fs::remove_file(&temp);
            }
            return replaced;
        }
        unreachable!("temporary file attempts exhausted")
    })();
    result.with_context(|| format!("cannot write {}", path.display()))
}
