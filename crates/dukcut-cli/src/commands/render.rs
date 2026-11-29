//! `render`: a project to a video, GIF or audio file.

use std::path::Path;

use anyhow::Result;
use dukcut_engine::{EncodeOptions, RenderOptions};

use crate::cli::RenderArgs;
use crate::common::{frames, load, optional_range, round};
use crate::output::{self, Rendered, Yes};

/// `dukcut render`.
pub fn render_command(args: &RenderArgs, as_json: bool) -> Result<()> {
    let RenderArgs {
        project,
        output,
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
    } = args;
    let encode = EncodeOptions {
        codec: *codec,
        preset: preset.clone(),
        crf: *crf,
        keyframe_interval: *keyint,
        profile: *profile,
        width: *width,
        fps: *fps,
        ..Default::default()
    };
    // A format this build cannot write fails before the project is read.
    dukcut_engine::output_format(output, &encode)?;
    let timeline = load(project)?;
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
        ..Default::default()
    };
    let stats = dukcut_engine::render(&timeline, output, &options)?;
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
