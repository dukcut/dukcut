//! `render`: a project to a video, GIF or audio file.

use std::path::{Path, PathBuf};

use anyhow::Result;
use dukcut_core::Timeline;
use dukcut_engine::{EncodeOptions, RenderOptions, VideoCodec};

use crate::cli::RenderArgs;
use crate::common::{Invalid, frames, load_variant, optional_range, round};
use crate::output::{self, Rendered, Yes};

/// Default container extension when no file name is given, from `--codec`.
fn default_extension(codec: Option<VideoCodec>) -> &'static str {
    match codec {
        Some(VideoCodec::ProRes) => "mov",
        Some(VideoCodec::Vp9) => "webm",
        Some(VideoCodec::Gif) => "gif",
        None | Some(VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Av1) => "mp4",
    }
}

/// The name of the folder holding `project`, for naming a `project.json`
/// rendered into a directory (e.g. `videos/main/project.json` -> `main`).
fn parent_dir_name(project: &Path) -> Option<String> {
    let parent = project.parent()?;
    if let Some(name) = parent.file_name() {
        return Some(name.to_string_lossy().into_owned());
    }
    let dir = if parent.as_os_str().is_empty() {
        std::env::current_dir().ok()?
    } else {
        std::fs::canonicalize(parent).ok()?
    };
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// The file name for a render when none is named: `<stem>.<ext>`,
/// `<stem>.<variant>.<ext>` for a variant so it never writes over the main
/// render, and `.preview` before `.<ext>` for a preview so it never writes
/// over the real one. When writing into a directory (`into_dir`), a project
/// named `project.json` takes its folder's name so videos in `videos/NAME/`
/// do not overwrite each other in a shared folder such as `renders/`.
fn default_filename(
    project: &Path,
    variant: Option<&str>,
    preview: bool,
    codec: Option<VideoCodec>,
    into_dir: bool,
) -> String {
    let raw_stem = project
        .file_stem()
        .map_or("video".into(), |stem| stem.to_string_lossy().into_owned());
    let stem = if into_dir && raw_stem == "project" {
        parent_dir_name(project).unwrap_or(raw_stem)
    } else {
        raw_stem
    };
    let name = match variant {
        Some(variant) => format!("{stem}.{variant}"),
        None => stem,
    };
    let preview = if preview { ".preview" } else { "" };
    let extension = default_extension(codec);
    format!("{name}{preview}.{extension}")
}

/// Whether `-o` names a directory rather than a file: an existing
/// directory, a path ending with a separator (`renders/`), or a path that
/// does not exist yet and has no file extension (`renders`).
fn is_output_dir(path: &Path) -> bool {
    if path.is_dir() {
        return true;
    }
    let raw = path.as_os_str().to_string_lossy();
    if raw.ends_with('/') || (cfg!(windows) && raw.ends_with('\\')) {
        return true;
    }
    std::fs::symlink_metadata(path).is_err() && path.extension().is_none()
}

/// Resolves the file to write from `args.output` (file path, directory path
/// or omitted).
pub(crate) fn resolve_output(args: &RenderArgs, scale: f64) -> Result<PathBuf> {
    let preview = scale < 1.0;
    match &args.output {
        None => Ok(args.project.with_file_name(default_filename(
            &args.project,
            args.variant.as_deref(),
            preview,
            args.codec,
            false,
        ))),
        Some(output) if output.as_os_str().is_empty() => {
            let mut issue =
                dukcut_core::Issue::new("invalid_argument", "", "output path cannot be empty");
            issue.hint =
                Some("pass a file path such as out.mp4 or a directory such as renders/".into());
            Err(Invalid::from(issue).into())
        }
        Some(output) if is_output_dir(output) => Ok(output.join(default_filename(
            &args.project,
            args.variant.as_deref(),
            preview,
            args.codec,
            true,
        ))),
        Some(output) => Ok(output.clone()),
    }
}

/// The scale `--scale` and `--preview` ask for, `default` when neither does.
pub(crate) fn scale_of(args: &RenderArgs, default: f64) -> f64 {
    match (args.scale, args.preview) {
        (Some(scale), _) => scale,
        (None, true) => PREVIEW,
        (None, false) => default,
    }
}

/// The scale of `--preview`, and of `watch` by default.
pub(crate) const PREVIEW: f64 = 0.5;

/// The x264 preset of a preview, unless --preset names one: it is looked
/// at while working, not delivered, so speed counts more than size.
pub(crate) const PREVIEW_PRESET: &str = "ultrafast";

/// What `render` and `watch` settle before reading the project: the file
/// to write, its encoder settings (explicit flags first, then `--for`'s,
/// then the encoder's defaults) and the scale. A format this build cannot
/// write, or a hardware family with no encoder for the codec at all, is
/// refused here; one that has but cannot start here fails in the render.
pub(crate) fn settings(args: &RenderArgs, scale: f64) -> Result<(PathBuf, EncodeOptions)> {
    let encode = EncodeOptions {
        codec: args.codec,
        preset: (args.preset.clone()).or_else(|| (scale < 1.0).then(|| PREVIEW_PRESET.into())),
        crf: args.crf,
        keyframe_interval: args.keyint,
        profile: args.profile,
        width: args.width,
        fps: args.fps,
        ..Default::default()
    };
    let output = resolve_output(args, scale)?;
    let encode = match args.preset_for {
        Some(preset) => preset.encode(&output, &encode).map_err(|message| {
            let mut issue = dukcut_core::Issue::new("invalid_argument", "", message);
            issue.hint = Some("name the output .mp4, or pass --codec to choose another".into());
            Invalid::from(issue)
        })?,
        None => encode,
    };
    let format = dukcut_engine::output_format(&output, &encode)?;
    if let Some(dukcut_engine::EncoderChoice::Hardware(hardware)) = args.encoder {
        let refused = match format {
            dukcut_engine::OutputFormat::Audio(_) => Some(format!(
                "{} holds only sound; --encoder {hardware} encodes video",
                output.display()
            )),
            dukcut_engine::OutputFormat::Video { codec, .. } => hardware
                .encoder(codec)
                .is_none()
                .then(|| format!("{hardware} has no {codec} encoder")),
        };
        if let Some(message) = refused {
            let mut issue = dukcut_core::Issue::new("invalid_argument", "", message);
            issue.hint = Some(
                "leave --encoder out, or pass --encoder auto, which falls back to software;                  dukcut encoders lists what each family writes"
                    .into(),
            );
            return Err(Invalid::from(issue).into());
        }
    }
    Ok((output, encode))
}

/// The project's timeline as `args` asks for it, and how to render it:
/// `--for`'s loudness unless the project sets its own, the frames of
/// `--range` (all when it is not given), and the cache beside the project.
pub(crate) fn load(
    args: &RenderArgs,
    encode: &EncodeOptions,
    scale: f64,
) -> Result<(Timeline, RenderOptions)> {
    let mut timeline = load_variant(&args.project, args.variant.as_deref())?;
    if let Some(preset) = args.preset_for {
        preset.apply(&mut timeline);
    }
    let range = optional_range(&timeline, &args.range)?;
    let cache = (args.project.parent())
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("cache");
    let options = RenderOptions {
        encode: encode.clone(),
        frames: range.map(|range| frames(&timeline, range)),
        reencode_all: args.reencode,
        cache: (!args.no_cache).then_some(cache),
        workers: args.workers,
        encoder: args.encoder.unwrap_or_default(),
        scale,
        ..Default::default()
    };
    Ok((timeline, options))
}

pub fn composite(recipe: &Path, out: &Path, python: &Path, json: bool) -> Result<()> {
    use anyhow::Context;
    let result = std::process::Command::new(python)
        .arg("-c")
        .arg(include_str!("../../../../scripts/composite.py"))
        .arg(recipe)
        .arg(out)
        .output()
        .with_context(|| format!("start {}", python.display()))?;
    anyhow::ensure!(
        result.status.success(),
        "EXR composition failed: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    let report: output::Composited =
        serde_json::from_slice(&result.stdout).context("Invalid compositor report")?;
    if json {
        output::print(&report);
    } else {
        println!(
            "composited  {}  {} frames, {}x{}, {}",
            report.output.display(),
            report.frames,
            report.width,
            report.height,
            report.view
        );
    }
    Ok(())
}

/// Start the same baker shipped in scripts without requiring a source checkout.
pub fn cycles(
    source: &Path,
    out: &Path,
    python: &Path,
    options: &[String],
    json: bool,
) -> Result<()> {
    use anyhow::Context;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut child = Command::new(python)
        .arg("-c")
        .arg(include_str!("../../../../scripts/bake-cycles.py"))
        .arg(source)
        .arg(out)
        .args(options)
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("start {} with bpy", python.display()))?;
    let mut report = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line?;
        if let Ok(data) = serde_json::from_str::<output::Baked>(&line) {
            report = Some(data);
        } else if !json {
            eprintln!("{line}");
        }
    }
    anyhow::ensure!(child.wait()?.success(), "Cycles bake failed");
    let report = report.context("Cycles did not return a project")?;
    if json {
        output::print(&report);
    } else {
        println!(
            "baked  {}  {} frames ({} reused)",
            out.display(),
            report.frames,
            report.reused
        );
    }
    Ok(())
}

fn drafts(timeline: &Timeline, output: &Path, options: &RenderOptions) -> Result<()> {
    anyhow::ensure!(
        matches!(
            dukcut_engine::output_format(output, &options.encode)?,
            dukcut_engine::OutputFormat::Video { .. }
        ),
        "progressive rendering needs a video"
    );
    let side = timeline.width.min(timeline.height);
    for target in [360, 540, 720] {
        if target >= side {
            break;
        }
        let scale = f64::from(target) / f64::from(side);
        let (w, h) = dukcut_engine::preview::size(timeline.width, timeline.height, scale);
        if w.min(h) >= side {
            continue;
        }
        let mut name = output.file_stem().unwrap_or_default().to_os_string();
        name.push(format!(".draft-{target}."));
        name.push(output.extension().unwrap_or_default());
        let draft = output.with_file_name(name);
        let mut settings = options.clone();
        settings.scale = scale;
        if settings.encode.preset.is_none() {
            settings.encode.preset = Some(PREVIEW_PRESET.into());
        }
        let mut scene = timeline.clone();
        dukcut_engine::preview::draft(&mut scene, target);
        dukcut_engine::render_with(&scene, &draft, &settings, &crate::progress::Watcher)?;
        eprintln!("draft  {}  {w}x{h}", draft.display());
    }
    Ok(())
}

/// `dukcut render`.
pub fn render_command(args: &RenderArgs, as_json: bool, progressive: bool) -> Result<()> {
    let scale = scale_of(args, 1.0);
    // A format this build cannot write fails before the project is read.
    let (output, encode) = settings(args, scale)?;
    let output = &output;
    let (timeline, options) = load(args, &encode, scale)?;
    crate::progress::signals::catch();
    let stats = (|| {
        if progressive {
            drafts(&timeline, output, &options)?;
        }
        dukcut_engine::render_with(&timeline, output, &options, &crate::progress::Watcher)
    })();
    crate::progress::signals::release();
    let stats = stats?;
    crate::progress::clear();
    // With progress as JSON lines, the note went out as it was known.
    if let Some(note) = &stats.encoder_note
        && !crate::progress::json()
    {
        eprintln!("note: {note}");
    }
    let seconds = timeline.fps.frame_time(stats.frames).as_secs_f64();
    let elapsed = stats.elapsed.as_secs_f64();
    let encoded = stats.frames - stats.copied - stats.cached;
    crate::runlog::metrics(serde_json::json!({
        "output": output,
        "bytes": std::fs::metadata(output).map(|meta| meta.len()).ok(),
        "frames": stats.frames,
        "encoded_frames": encoded,
        "copied_frames": stats.copied,
        "cached_frames": stats.cached,
        "scene_cache_hits": stats.scene_cache_hits,
        "duration": round(seconds),
        "elapsed": round(elapsed),
        "realtime": round(seconds / elapsed),
        "pieces": stats.pieces,
        "workers": stats.workers,
        "encoding": round(stats.encoding.as_secs_f64()),
        "assembling": round(stats.assembling.as_secs_f64()),
        "encoder": stats.encoder,
    }));
    if as_json {
        output::print(&Rendered {
            ok: Yes,
            output: output.clone(),
            frames: stats.frames,
            encoded_frames: encoded,
            copied_frames: stats.copied,
            cached_frames: stats.cached,
            scene_cache_hits: stats.scene_cache_hits,
            duration: seconds,
            elapsed: round(elapsed),
            encoder: stats.encoder.map(str::to_string),
            encoder_note: stats.encoder_note.clone(),
        });
    } else {
        // Say where the frames came from only when it is not the obvious answer.
        let mut origin = vec![format!("{encoded} encoded")];
        if stats.copied > 0 {
            origin.push(format!("{} copied from source", stats.copied));
        }
        if stats.cached > 0 {
            origin.push(format!("{} from cache", stats.cached));
        }
        let origin = if origin.len() > 1 {
            format!(" ({})", origin.join(", "))
        } else {
            String::new()
        };
        println!(
            "rendered  {}  {seconds:.3}s, {} frames{origin} in {elapsed:.2}s ({:.1}x realtime)",
            output.display(),
            stats.frames,
            seconds / elapsed
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(project: &str, output: Option<&str>) -> RenderArgs {
        RenderArgs {
            project: PathBuf::from(project),
            output: output.map(PathBuf::from),
            variant: None,
            preset_for: None,
            range: None,
            codec: None,
            preset: None,
            crf: None,
            keyint: None,
            profile: None,
            width: None,
            fps: None,
            reencode: false,
            no_cache: false,
            workers: None,
            encoder: None,
            scale: None,
            preview: false,
        }
    }

    #[test]
    fn default_output_stays_beside_project() {
        let a = args("videos/main/project.json", None);
        assert_eq!(
            resolve_output(&a, 1.0).unwrap(),
            PathBuf::from("videos/main/project.mp4")
        );
        assert_eq!(
            resolve_output(&a, 0.5).unwrap(),
            PathBuf::from("videos/main/project.preview.mp4")
        );
        let mut v = args("videos/main/project.json", None);
        v.variant = Some("vertical".into());
        assert_eq!(
            resolve_output(&v, 1.0).unwrap(),
            PathBuf::from("videos/main/project.vertical.mp4")
        );
    }

    #[test]
    fn directory_output_names_project_json_after_its_video_folder() {
        let trailing = args("videos/episode-2/project.json", Some("renders/"));
        assert_eq!(
            resolve_output(&trailing, 1.0).unwrap(),
            PathBuf::from("renders/episode-2.mp4")
        );
        let no_ext = args("videos/episode-2/project.json", Some("../../renders"));
        assert_eq!(
            resolve_output(&no_ext, 1.0).unwrap(),
            PathBuf::from("../../renders/episode-2.mp4")
        );
        let mut variant_preview = args("videos/episode-2/project.json", Some("renders/"));
        variant_preview.variant = Some("vertical".into());
        assert_eq!(
            resolve_output(&variant_preview, 0.5).unwrap(),
            PathBuf::from("renders/episode-2.vertical.preview.mp4")
        );
        let mut prores = args("videos/episode-2/project.json", Some("renders/"));
        prores.codec = Some(VideoCodec::ProRes);
        assert_eq!(
            resolve_output(&prores, 1.0).unwrap(),
            PathBuf::from("renders/episode-2.mov")
        );
        let named = args("clips/trailer.json", Some("renders/"));
        assert_eq!(
            resolve_output(&named, 1.0).unwrap(),
            PathBuf::from("renders/trailer.mp4")
        );
    }

    #[test]
    fn explicit_file_path_is_kept_verbatim() {
        let a = args("videos/main/project.json", Some("renders/final/cut.mp4"));
        assert_eq!(
            resolve_output(&a, 1.0).unwrap(),
            PathBuf::from("renders/final/cut.mp4")
        );
    }

    #[test]
    fn empty_output_path_is_rejected() {
        let a = args("videos/main/project.json", Some(""));
        assert!(resolve_output(&a, 1.0).is_err());
    }
}
