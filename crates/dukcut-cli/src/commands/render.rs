//! `render`: a project to a video, GIF or audio file.

use std::path::{Path, PathBuf};

use anyhow::Result;
use dukcut_core::Timeline;
use dukcut_engine::{EncodeOptions, RenderOptions};

use crate::cli::RenderArgs;
use crate::common::{Invalid, frames, load_variant, optional_range, round};
use crate::output::{self, Rendered, Yes};

/// Where a render goes when no file is named: `<project>.mp4` beside the
/// project file, `<project>.<variant>.mp4` for a variant, so a variant
/// never writes over the main render, and `.preview` before `.mp4` for a
/// preview, which never writes over the real one.
pub(crate) fn default_output(project: &Path, variant: Option<&str>, preview: bool) -> PathBuf {
    let stem = project
        .file_stem()
        .map_or("video".into(), |stem| stem.to_string_lossy().into_owned());
    let name = match variant {
        Some(variant) => format!("{stem}.{variant}"),
        None => stem,
    };
    let preview = if preview { ".preview" } else { "" };
    project.with_file_name(format!("{name}{preview}.mp4"))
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
    let output = match &args.output {
        Some(output) => output.clone(),
        None => default_output(&args.project, args.variant.as_deref(), scale < 1.0),
    };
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

/// `dukcut render`.
pub fn render_command(args: &RenderArgs, as_json: bool) -> Result<()> {
    let scale = scale_of(args, 1.0);
    // A format this build cannot write fails before the project is read.
    let (output, encode) = settings(args, scale)?;
    let output = &output;
    let (timeline, options) = load(args, &encode, scale)?;
    crate::progress::signals::catch();
    let stats = dukcut_engine::render_with(&timeline, output, &options, &crate::progress::Watcher);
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
