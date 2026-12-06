//! `bench`: how fast a project renders on this machine, and where the
//! time goes.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_engine::{EncodeOptions, OutputFormat, RenderOptions, VideoCodec, bench};

use crate::cli::BenchArgs;
use crate::common::{frames, load, optional_range, round};
use crate::output::{self, Benched, BenchedBackground, BenchedClip, Stages, Yes};

/// Clips, and the background, listed without `--json`, the costliest
/// first.
const CLIPS_SHOWN: usize = 5;

/// `dukcut bench`.
pub fn bench_command(args: &BenchArgs, as_json: bool) -> Result<()> {
    let BenchArgs {
        project,
        range,
        codec,
        preset,
        crf,
        reencode,
        workers,
        encoder,
    } = args;
    let encode = EncodeOptions {
        codec: *codec,
        preset: preset.clone(),
        crf: *crf,
        ..Default::default()
    };
    let scratch = Scratch::new()?;
    let output = scratch.0.join(format!("bench.{}", extension(*codec)));
    // A codec this build cannot write fails before anything is made.
    let OutputFormat::Video { codec, .. } = dukcut_engine::output_format(&output, &encode)? else {
        unreachable!("the extension is a video's");
    };
    let (path, generated) = match project {
        Some(project) => (project.clone(), None),
        None => {
            let started = Instant::now();
            let path = bench::standard_project(&scratch.0, 1920, 1080)
                .context("cannot make the standard project")?;
            (path, Some(started.elapsed()))
        }
    };
    let timeline = load(&path)?;
    let range = optional_range(&timeline, range)?;
    let options = RenderOptions {
        encode,
        frames: range.map(|range| frames(&timeline, range)),
        reencode_all: *reencode,
        cache: None,
        workers: *workers,
        encoder: encoder.unwrap_or_default(),
        ..Default::default()
    };
    crate::progress::signals::catch();
    let stats = dukcut_engine::render_with(&timeline, &output, &options, &crate::progress::Watcher);
    crate::progress::signals::release();
    let stats = stats?;
    crate::progress::clear();
    if let Some(note) = &stats.encoder_note
        && !crate::progress::json()
    {
        eprintln!("note: {note}");
    }

    let seconds = timeline.fps.frame_time(stats.frames).as_secs_f64();
    let elapsed = stats.elapsed.as_secs_f64();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let timings = &stats.timings;
    let drawing = (timings.decode + timings.compose).as_secs_f64();
    let share = |time: Duration| round(time.as_secs_f64() / drawing.max(f64::MIN_POSITIVE));
    let mut clips: Vec<BenchedClip> = (timeline.tracks.iter().zip(&timings.clips))
        .flat_map(|(track, times)| track.clips.iter().zip(times).map(move |pair| (track, pair)))
        // Sound alone is not drawn, only passed by.
        .filter(|(_, (clip, time))| clip.changes_picture() && time.frames > 0)
        .map(|(track, (clip, time))| BenchedClip {
            id: clip.id.clone(),
            track: track.id.clone(),
            frames: time.frames,
            seconds: round(time.time.as_secs_f64()),
            share: share(time.time),
        })
        .collect();
    clips.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    let background = (timings.background.frames > 0).then(|| BenchedBackground {
        frames: timings.background.frames,
        seconds: round(timings.background.time.as_secs_f64()),
        share: share(timings.background.time),
    });
    let answer = Benched {
        ok: Yes,
        project: project.clone(),
        width: timeline.width,
        height: timeline.height,
        fps: timeline.fps,
        codec: codec.name().to_string(),
        encoder: stats.encoder.unwrap_or_default().to_string(),
        encoder_note: stats.encoder_note.clone(),
        frames: stats.frames,
        encoded_frames: stats.frames - stats.copied,
        copied_frames: stats.copied,
        duration: seconds,
        elapsed: round(elapsed),
        frames_per_second: round(stats.frames as f64 / elapsed),
        realtime: round(seconds / elapsed),
        workers: stats.workers,
        cores,
        generated: generated.map(|took| round(took.as_secs_f64())),
        stages: Stages {
            prepare: round(timings.prepare.as_secs_f64()),
            decode: round(timings.decode.as_secs_f64()),
            compose: round(timings.compose.as_secs_f64()),
            encode: round(timings.encode.as_secs_f64()),
            audio: round(timings.audio.as_secs_f64()),
            assemble: round(timings.assemble.as_secs_f64()),
        },
        clips,
        background,
    };
    if as_json {
        output::print(&answer);
        return Ok(());
    }

    let name = match (project, generated) {
        (Some(project), _) => project.display().to_string(),
        (None, Some(took)) => format!(
            "standard project (footage made in {:.2}s)",
            took.as_secs_f64()
        ),
        (None, None) => unreachable!("the standard project is generated"),
    };
    let settings = match codec {
        // A hardware encoder is named, as it has no preset of x264's.
        _ if stats.encoder != codec.encoder() => answer.encoder.clone(),
        VideoCodec::ProRes | VideoCodec::Gif => codec.name().to_string(),
        _ => format!(
            "{} {}",
            codec.name(),
            preset.as_deref().unwrap_or("veryfast")
        ),
    };
    println!(
        "bench  {name}\n  {}x{} @ {} fps, {seconds:.3}s, {} frames, {settings}",
        timeline.width, timeline.height, timeline.fps, stats.frames
    );
    let copied = match stats.copied {
        0 => String::new(),
        copied => format!(", {copied} frames copied from source"),
    };
    let workers = match stats.workers {
        0 => "in one pass".to_string(),
        1 => "1 worker".to_string(),
        n => format!("{n} workers"),
    };
    println!(
        "  rendered in {elapsed:.2}s: {:.1} frames/s, {:.2}x realtime ({workers} on {cores} cores{copied})",
        stats.frames as f64 / elapsed,
        seconds / elapsed,
    );
    let per_frame = |time: Duration| 1000.0 * time.as_secs_f64() / stats.frames.max(1) as f64;
    let stages = [
        ("prepare", timings.prepare),
        ("decode", timings.decode),
        ("compose", timings.compose),
        ("encode", timings.encode),
        ("audio", timings.audio),
        ("assemble", timings.assemble),
    ];
    let total: Duration = stages.iter().map(|(_, time)| *time).sum();
    println!("  {:<10}{:>9}{:>7}", "stage", "ms/frame", "share");
    // A stage this kind of render does not have is left out.
    for (stage, time) in stages.into_iter().filter(|(_, time)| !time.is_zero()) {
        println!(
            "  {stage:<10}{:>9.2}{:>6.0}%",
            per_frame(time),
            100.0 * time.as_secs_f64() / total.as_secs_f64().max(f64::MIN_POSITIVE)
        );
    }
    // The background among the clips, where its time puts it.
    let mut rows: Vec<(String, f64, i64, f64)> = (answer.clips.iter())
        .map(|clip| {
            let name = format!("{} ({})", clip.id, clip.track);
            (name, clip.seconds, clip.frames, clip.share)
        })
        .chain(
            answer
                .background
                .as_ref()
                .map(|it| ("background".to_string(), it.seconds, it.frames, it.share)),
        )
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let width = (rows.iter().take(CLIPS_SHOWN))
        .map(|row| row.0.len())
        .max()
        .unwrap_or(0)
        .max(5);
    println!(
        "  {:<width$}{:>9}{:>8}{:>7}",
        "clip", "ms/frame", "frames", "share"
    );
    for (name, seconds, frames, share) in rows.iter().take(CLIPS_SHOWN) {
        println!(
            "  {name:<width$}{:>9.2}{frames:>8}{:>6.0}%",
            1000.0 * seconds / *frames as f64,
            100.0 * share
        );
    }
    if rows.len() > CLIPS_SHOWN {
        println!("  … and {} more", rows.len() - CLIPS_SHOWN);
    }
    Ok(())
}

/// The kind of file to render with `codec`: MP4 unless the codec needs
/// another container.
fn extension(codec: Option<VideoCodec>) -> &'static str {
    match codec {
        Some(VideoCodec::ProRes) => "mov",
        Some(VideoCodec::Vp9) => "webm",
        Some(VideoCodec::Gif) => "gif",
        _ => "mp4",
    }
}

/// A directory of its own for what the benchmark makes, removed with all
/// it holds when the benchmark is done or fails.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("dukcut-bench-{}", std::process::id()));
        std::fs::create_dir_all(&path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
