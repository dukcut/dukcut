//! `watch`: render a project again each time it or a file it uses changes.
//!
//! The files are polled (their size and modification time, a few times a
//! second) rather than watched through the system, which needs no
//! dependency and works the same everywhere. A render starts once what
//! changed has held still for [`QUIET`], since editors and `dukcut edit`
//! write in more than one step. Each video is written under a name of its
//! own and renamed into place when it is complete, so whatever stops the
//! watch (Ctrl-C, a signal) never leaves a half-written output.

use std::collections::BTreeMap;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;
use dukcut_core::{Source, Timeline};
use dukcut_engine::{EncodeOptions, RenderOptions};

use crate::cli::WatchArgs;
use crate::commands::render::{PREVIEW, PREVIEW_PRESET, default_output, scale_of};
use crate::common::{Invalid, frames, load_variant, optional_range, report, round};
use crate::output::WatchEvent;

/// How long what changed must hold still before it is rendered.
pub const QUIET: Duration = Duration::from_millis(100);
/// How often the files are looked at.
const POLL: Duration = Duration::from_millis(100);
/// Seconds shown before and after a changed stretch with --changed.
const AROUND: f64 = 1.0;

/// Each watched file and what it looked like: its size and modification
/// time, or `None` while it is missing.
type States = BTreeMap<PathBuf, Option<String>>;

/// Decides when to render: once the files have held still for [`QUIET`]
/// in a state that was not rendered (or tried) yet. Given the time and
/// the files' states from outside, so it is tested without waiting.
#[derive(Default)]
pub struct Debounce {
    /// The states last seen, and since when they have held.
    seen: Option<(States, Instant)>,
    /// The states last rendered or tried.
    tried: Option<States>,
}

impl Debounce {
    /// Takes the files' `states` at `now`; true when it is time to render.
    pub fn observe(&mut self, now: Instant, states: States) -> bool {
        match &self.seen {
            Some((seen, _)) if *seen == states => {}
            _ => {
                self.seen = Some((states, now));
                return false;
            }
        }
        let (seen, since) = self.seen.as_ref().expect("set above");
        now.duration_since(*since) >= QUIET && self.tried.as_ref() != Some(seen)
    }

    /// The states seen are those being rendered now: not again until
    /// something changes.
    pub fn tried(&mut self) {
        self.tried = self.seen.as_ref().map(|(states, _)| states.clone());
    }

    /// After a render, the files it watches may be others (a clip added
    /// a file): `states` are theirs as rendered, not a change.
    pub fn settle(&mut self, states: States, now: Instant) {
        self.tried = Some(states.clone());
        self.seen = Some((states, now));
    }
}

/// The files a render of `project` reads: the project file, every file a
/// string of the project names (assets, transcripts, LUTs, font files,
/// images), and the files and fonts `timeline` plays, when it loaded.
pub fn watched(project: &Path, timeline: Option<&Timeline>) -> Vec<PathBuf> {
    let mut files = vec![project.to_path_buf()];
    let base = project.parent().unwrap_or(Path::new(""));
    if let Some(value) = std::fs::read_to_string(project)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    {
        named_files(&value, base, &mut files);
    }
    if let Some(timeline) = timeline {
        played_files(timeline, &mut files);
    }
    files.sort();
    files.dedup();
    files
}

fn named_files(value: &serde_json::Value, base: &Path, files: &mut Vec<PathBuf>) {
    match value {
        serde_json::Value::String(text) if !text.is_empty() && text.len() < 4096 => {
            let path = base.join(text);
            if path.is_file() {
                files.push(path);
            }
        }
        serde_json::Value::Array(values) => {
            values.iter().for_each(|v| named_files(v, base, files));
        }
        serde_json::Value::Object(map) => map.values().for_each(|v| named_files(v, base, files)),
        _ => {}
    }
}

fn played_files(timeline: &Timeline, files: &mut Vec<PathBuf>) {
    for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
        match &clip.source {
            Source::Media(media) => files.push(media.path.clone()),
            Source::Text {
                font, word_fonts, ..
            } => {
                for font in std::iter::once(font).chain(word_fonts) {
                    if let Some((path, _)) = font.as_ref().and_then(|font| font.face()) {
                        files.push(path.to_path_buf());
                    }
                }
            }
            Source::Composition(nested) => played_files(&nested.timeline, files),
            _ => {}
        }
    }
}

/// What each of `files` looks like now: its size and modification time,
/// and for a small file (a project, a transcript, a LUT) a digest of what
/// it holds, which tells apart two writes of the same size within the
/// same tick of a coarse clock.
pub fn states(files: &[PathBuf]) -> States {
    files
        .iter()
        .map(|path| {
            let state = dukcut_media::sequence_identity(path).or_else(|| {
                let metadata = std::fs::metadata(path).ok()?;
                let mut state = format!("{} {:?}", metadata.len(), metadata.modified().ok());
                if metadata.len() <= SMALL {
                    use std::hash::{Hash, Hasher};
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    std::fs::read(path).ok()?.hash(&mut hasher);
                    state.push_str(&format!(" {:016x}", hasher.finish()));
                }
                Some(state)
            });
            (path.clone(), state)
        })
        .collect()
}

/// Files up to this size are read whole each time they are looked at.
const SMALL: u64 = 1 << 20;

/// Prints one event: a line of JSON, or of text, flushed at once so a
/// program reading a pipe sees it. A reader that has gone away ends the
/// watch.
fn emit(event: &WatchEvent, as_json: bool) {
    let line = match (as_json, event) {
        (true, event) => serde_json::to_string(event).expect("events serialize"),
        (
            false,
            WatchEvent::Watching {
                project,
                output,
                scale,
                files,
            },
        ) => format!(
            "watching  {} ({files} files) -> {} at scale {scale}; Ctrl-C stops",
            project.display(),
            output.display()
        ),
        (
            false,
            WatchEvent::Rendered {
                output,
                width,
                height,
                frames,
                cached_frames,
                duration,
                changed,
                changed_output,
                seconds,
                ..
            },
        ) => {
            let cached = match cached_frames {
                0 => String::new(),
                n => format!(" ({n} from cache)"),
            };
            let changed = match (changed, changed_output) {
                (Some([from, to]), Some(file)) => {
                    format!(", changed {from:.3}s to {to:.3}s in {}", file.display())
                }
                (Some([from, to]), None) => format!(", changed {from:.3}s to {to:.3}s"),
                (None, _) => String::new(),
            };
            format!(
                "rendered  {}  {width}x{height}, {duration:.3}s, {frames} frames{cached} in {seconds:.2}s{changed}",
                output.display()
            )
        }
        (false, WatchEvent::Invalid { issues }) => {
            report(issues, false);
            "waiting for the next change".into()
        }
        (false, WatchEvent::Failed { error }) => {
            format!("failed  {error}\nwaiting for the next change")
        }
    };
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

/// `path` with `.part` before its extension and a dot before its name:
/// where a render is written before it is renamed into place.
fn partial(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or("video".into(), |name| name.to_string_lossy().into_owned());
    let name = match name.rsplit_once('.') {
        Some((stem, extension)) => format!(".{stem}.part.{extension}"),
        None => format!(".{name}.part"),
    };
    path.with_file_name(name)
}

/// `output` with `.changed` before its extension.
fn changed_output(output: &Path) -> PathBuf {
    let stem = output
        .file_stem()
        .map_or("video".into(), |stem| stem.to_string_lossy().into_owned());
    let name = match output.extension() {
        Some(extension) => format!("{stem}.changed.{}", extension.to_string_lossy()),
        None => format!("{stem}.changed"),
    };
    output.with_file_name(name)
}

/// What stays the same from one render to the next.
struct Settings<'a> {
    args: &'a WatchArgs,
    output: PathBuf,
    encode: EncodeOptions,
    scale: f64,
}

/// The frames that look or sound different between `before` and `after`,
/// as one stretch of `after`, inside `within`.
fn changed_stretch(before: &Timeline, after: &Timeline, within: &Range<i64>) -> Option<Range<i64>> {
    let changed = dukcut_core::diff::changed_frames(before, after);
    let start = changed.first()?.start.max(within.start);
    let end = changed.last()?.end.min(within.end);
    (start < end).then_some(start..end)
}

/// Renders `timeline` to `output` by way of a partial file.
fn render_to(
    timeline: &Timeline,
    output: &Path,
    options: &RenderOptions,
) -> Result<dukcut_engine::RenderStats> {
    let part = partial(output);
    let rendered = dukcut_engine::render(timeline, &part, options);
    match rendered {
        Ok(stats) => {
            std::fs::rename(&part, output)?;
            Ok(stats)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&part);
            Err(error)
        }
    }
}

/// Loads and renders the project once: the timeline rendered and its
/// event.
fn render_once(settings: &Settings, before: Option<&Timeline>) -> Result<(Timeline, WatchEvent)> {
    let started = Instant::now();
    let render = &settings.args.render;
    let mut timeline = load_variant(&render.project, render.variant.as_deref())?;
    if let Some(preset) = render.preset_for {
        preset.apply(&mut timeline);
    }
    let range = optional_range(&timeline, &render.range)?;
    let within = range.map_or(0..timeline.frames, |range| frames(&timeline, range));
    let cache = render
        .project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("cache");
    let options = RenderOptions {
        encode: settings.encode.clone(),
        frames: range.is_some().then(|| within.clone()),
        reencode_all: render.reencode,
        cache: (!render.no_cache).then_some(cache),
        workers: render.workers,
        encoder: render.encoder.unwrap_or_default(),
        scale: settings.scale,
        ..Default::default()
    };
    let stretch = before.and_then(|before| changed_stretch(before, &timeline, &within));
    // The stretch that changed first, so it can be looked at soonest.
    let mut changed_file = None;
    if let (Some(stretch), true) = (&stretch, settings.args.changed) {
        let around = (AROUND * timeline.fps.as_f64()).round() as i64;
        let frames =
            (stretch.start - around).max(within.start)..(stretch.end + around).min(within.end);
        let file = changed_output(&settings.output);
        render_to(
            &timeline,
            &file,
            &RenderOptions {
                frames: Some(frames),
                ..options.clone()
            },
        )?;
        changed_file = Some(file);
    }
    let stats = render_to(&timeline, &settings.output, &options)?;
    let seconds = |frame: i64| round(timeline.fps.frame_time(frame).as_secs_f64());
    let (width, height) = match settings.scale < 1.0 {
        true => dukcut_engine::preview::size(timeline.width, timeline.height, settings.scale),
        false => (timeline.width, timeline.height),
    };
    let event = WatchEvent::Rendered {
        output: settings.output.clone(),
        width,
        height,
        frames: stats.frames,
        encoded_frames: stats.frames - stats.copied - stats.cached,
        cached_frames: stats.cached,
        duration: round(timeline.fps.frame_time(stats.frames).as_secs_f64()),
        changed: stretch.map(|stretch| [seconds(stretch.start), seconds(stretch.end)]),
        changed_output: changed_file,
        seconds: round(started.elapsed().as_secs_f64()),
    };
    Ok((timeline, event))
}

/// `dukcut watch`.
pub fn watch_command(args: &WatchArgs, as_json: bool) -> Result<()> {
    let render = &args.render;
    let scale = scale_of(render, PREVIEW);
    let encode = EncodeOptions {
        codec: render.codec,
        preset: render
            .preset
            .clone()
            .or_else(|| (scale < 1.0).then(|| PREVIEW_PRESET.into())),
        crf: render.crf,
        keyframe_interval: render.keyint,
        profile: render.profile,
        width: render.width,
        fps: render.fps,
        ..Default::default()
    };
    let output = match &render.output {
        Some(output) => output.clone(),
        None => default_output(&render.project, render.variant.as_deref(), scale < 1.0),
    };
    let encode = match render.preset_for {
        Some(preset) => preset.encode(&output, &encode).map_err(|message| {
            let mut issue = dukcut_core::Issue::new("invalid_argument", "", message);
            issue.hint = Some("name the output .mp4, or pass --codec to choose another".into());
            Invalid::from(issue)
        })?,
        None => encode,
    };
    // A format this build cannot write fails before anything is watched.
    dukcut_engine::output_format(&output, &encode)?;
    anyhow::ensure!(
        render.project.is_file(),
        "{} is not a file",
        render.project.display()
    );
    let settings = Settings {
        args,
        output: output.clone(),
        encode,
        scale,
    };
    let mut files = watched(&render.project, None);
    emit(
        &WatchEvent::Watching {
            project: render.project.clone(),
            output,
            scale,
            files: files.len(),
        },
        as_json,
    );
    let mut debounce = Debounce::default();
    let mut last: Option<Timeline> = None;
    loop {
        if debounce.observe(Instant::now(), states(&files)) {
            debounce.tried();
            match render_once(&settings, last.as_ref()) {
                Ok((timeline, event)) => {
                    files = watched(&render.project, Some(&timeline));
                    debounce.settle(states(&files), Instant::now());
                    last = Some(timeline);
                    emit(&event, as_json);
                }
                Err(error) => {
                    let event = match error.downcast::<Invalid>() {
                        Ok(Invalid(issues)) => WatchEvent::Invalid { issues },
                        Err(error) => WatchEvent::Failed {
                            error: format!("{error:#}"),
                        },
                    };
                    // A file the project now names is watched too.
                    files = watched(&render.project, last.as_ref());
                    emit(&event, as_json);
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(states: &[(&str, &str)]) -> States {
        states
            .iter()
            .map(|(path, state)| (PathBuf::from(path), Some(state.to_string())))
            .collect()
    }

    #[test]
    fn renders_once_files_hold_still_and_again_after_each_change() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut debounce = Debounce::default();
        let first = at(&[("p.json", "1")]);
        // At the start: once still for QUIET.
        assert!(!debounce.observe(after(0), first.clone()));
        assert!(!debounce.observe(after(50), first.clone()));
        assert!(debounce.observe(after(100), first.clone()));
        debounce.tried();
        assert!(!debounce.observe(after(200), first.clone()));
        // The render found a file more to watch: not a change.
        let more = at(&[("a.mp4", "9"), ("p.json", "1")]);
        debounce.settle(more.clone(), after(300));
        assert!(!debounce.observe(after(1000), more.clone()));
        // Written in two steps 60 ms apart: one render, after the second.
        let half = at(&[("a.mp4", "9"), ("p.json", "2")]);
        let whole = at(&[("a.mp4", "9"), ("p.json", "3")]);
        assert!(!debounce.observe(after(2000), half.clone()));
        assert!(!debounce.observe(after(2060), whole.clone()));
        assert!(!debounce.observe(after(2100), whole.clone()));
        assert!(debounce.observe(after(2160), whole.clone()));
        debounce.tried();
        // A media file it uses changed.
        let media = at(&[("a.mp4", "10"), ("p.json", "3")]);
        assert!(!debounce.observe(after(3000), media.clone()));
        assert!(debounce.observe(after(3100), media));
    }

    #[test]
    fn partial_and_changed_names_keep_the_extension() {
        assert_eq!(
            partial(Path::new("out/v.preview.mp4")),
            PathBuf::from("out/.v.preview.part.mp4")
        );
        assert_eq!(
            changed_output(Path::new("out/v.preview.mp4")),
            PathBuf::from("out/v.preview.changed.mp4")
        );
    }
}
