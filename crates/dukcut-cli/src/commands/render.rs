//! `render`: a project to a video, GIF or audio file.

use std::path::{Path, PathBuf};

use anyhow::Result;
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

/// `dukcut render`.
pub fn render_command(args: &RenderArgs, as_json: bool) -> Result<()> {
    let RenderArgs {
        project,
        output,
        variant,
        preset_for,
        range,
        codec,
        preset,
        crf,
        keyint,
        profile,
        width,
        fps,
        reencode,
        no_cache,
        workers,
        encoder,
        scale: _,
        preview: _,
    } = args;
    let scale = scale_of(args, 1.0);
    let encode = EncodeOptions {
        codec: *codec,
        preset: preset
            .clone()
            .or_else(|| (scale < 1.0).then(|| PREVIEW_PRESET.into())),
        crf: *crf,
        keyframe_interval: *keyint,
        profile: *profile,
        width: *width,
        fps: *fps,
        ..Default::default()
    };
    let output = &match output {
        Some(output) => output.clone(),
        None => default_output(project, variant.as_deref(), scale < 1.0),
    };
    // Explicit flags first, then the preset, then the encoder's defaults.
    let encode = match preset_for {
        Some(preset) => preset.encode(output, &encode).map_err(|message| {
            let mut issue = dukcut_core::Issue::new("invalid_argument", "", message);
            issue.hint = Some("name the output .mp4, or pass --codec to choose another".into());
            Invalid::from(issue)
        })?,
        None => encode,
    };
    // A format this build cannot write fails before the project is read.
    let format = dukcut_engine::output_format(output, &encode)?;
    // So does a hardware family that has no encoder for the codec at all;
    // one that has but cannot start here fails in the render (exit 1).
    if let Some(dukcut_engine::EncoderChoice::Hardware(hardware)) = encoder {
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
    let mut timeline = load_variant(project, variant.as_deref())?;
    // The project's own loudness wins over the preset's.
    if let Some(preset) = preset_for {
        preset.apply(&mut timeline);
    }
    let range = optional_range(&timeline, range)?;
    let cache = project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("cache");
    let options = RenderOptions {
        encode,
        frames: range.map(|range| frames(&timeline, range)),
        reencode_all: *reencode,
        cache: (!no_cache).then_some(cache),
        workers: *workers,
        encoder: encoder.unwrap_or_default(),
        scale,
        ..Default::default()
    };
    let stats = dukcut_engine::render(&timeline, output, &options)?;
    if let Some(note) = &stats.encoder_note {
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
