use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use dukcut_core::{Issue, Time, Timeline};
use dukcut_engine::{EncodeOptions, RenderOptions};
use serde_json::json;

#[derive(Parser)]
#[command(
    name = "dukcut",
    version,
    about = "AI-native programmatic video engine"
)]
struct Cli {
    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show a media file's duration and stream properties.
    Probe { file: PathBuf },
    /// Check a project without rendering it.
    Validate { project: PathBuf },
    /// Render a project to a video file.
    Render {
        project: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Render only START:END, in seconds.
        #[arg(long, value_parser = parse_range)]
        range: Option<(f64, f64)>,
        /// x264 preset, ultrafast … veryslow.
        #[arg(long, default_value = "veryfast")]
        preset: String,
        /// Quality, lower is better (18–28 is the useful range).
        #[arg(long, default_value_t = 23)]
        crf: u8,
        /// Maximum frames between keyframes.
        #[arg(long)]
        keyint: Option<u32>,
        /// Encode every frame, even those that could be copied from their source.
        #[arg(long)]
        reencode: bool,
    },
}

fn parse_range(text: &str) -> Result<(f64, f64), String> {
    let parsed = text
        .split_once(':')
        .and_then(|(start, end)| Some((start.parse().ok()?, end.parse().ok()?)));
    parsed
        .filter(|(start, end)| 0.0 <= *start && start < end)
        .ok_or_else(|| "expected START:END in seconds, e.g. 2.5:10".into())
}

/// Exit status when the project itself is at fault, so callers can tell
/// "fix the project" from "something else went wrong".
const INVALID_PROJECT: u8 = 2;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            if cli.json {
                println!("{}", json!({"ok": false, "error": format!("{error:#}")}));
            } else {
                eprintln!("error: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<ExitCode> {
    match &cli.command {
        Command::Probe { file } => {
            let info = dukcut_media::probe(file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            if cli.json {
                println!("{}", serde_json::to_string(&info)?);
            } else {
                println!("duration  {}", info.duration);
                if let Some(video) = &info.video {
                    println!(
                        "video     {} {}x{} {} fps {}",
                        video.codec, video.width, video.height, video.fps, video.pixel_format
                    );
                }
                if let Some(audio) = &info.audio {
                    println!(
                        "audio     {} {} Hz {} ch",
                        audio.codec, audio.sample_rate, audio.channels
                    );
                }
            }
        }
        Command::Validate { project } => {
            let Some(timeline) = load(project, cli.json) else {
                return Ok(ExitCode::from(INVALID_PROJECT));
            };
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "summary": summary_json(&timeline)})
                );
            } else {
                println!("ok  {}", summary(&timeline));
            }
        }
        Command::Render {
            project,
            output,
            range,
            preset,
            crf,
            keyint,
            reencode,
        } => {
            let Some(timeline) = load(project, cli.json) else {
                return Ok(ExitCode::from(INVALID_PROJECT));
            };
            let frames = range.map(|(start, end)| {
                let frame = |seconds| Time::from_secs_f64(seconds).round_to_frame(timeline.fps);
                frame(start)..frame(end).min(timeline.frames)
            });
            let options = RenderOptions {
                encode: EncodeOptions {
                    preset: preset.clone(),
                    crf: *crf,
                    keyframe_interval: *keyint,
                    ..Default::default()
                },
                frames,
                reencode_all: *reencode,
            };
            let stats = dukcut_engine::render(&timeline, output, &options)?;
            let seconds = timeline.fps.frame_time(stats.frames).as_secs_f64();
            let elapsed = stats.elapsed.as_secs_f64();
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "output": output, "frames": stats.frames, "copied_frames": stats.copied, "duration": seconds, "elapsed": (elapsed * 1000.0).round() / 1000.0})
                );
            } else {
                let copied = match stats.copied {
                    0 => String::new(),
                    copied => format!(" ({copied} copied without re-encoding)"),
                };
                println!(
                    "rendered  {}  {seconds:.3}s, {} frames{copied} in {elapsed:.2}s ({:.1}x realtime)",
                    output.display(),
                    stats.frames,
                    seconds / elapsed
                );
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Loads a project, printing its problems when it has any.
fn load(project: &Path, as_json: bool) -> Option<Timeline> {
    match dukcut_engine::load(project) {
        Ok(timeline) => Some(timeline),
        Err(issues) => {
            if as_json {
                println!("{}", json!({"ok": false, "issues": issues}));
            } else {
                for Issue {
                    code,
                    path,
                    message,
                    hint,
                } in &issues
                {
                    println!("error  {code}  {path}  {message}");
                    if let Some(hint) = hint {
                        println!("       fix: {hint}");
                    }
                }
            }
            None
        }
    }
}

fn summary(timeline: &Timeline) -> String {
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

fn summary_json(timeline: &Timeline) -> serde_json::Value {
    json!({
        "tracks": timeline.tracks.len(),
        "clips": timeline.clip_count(),
        "duration": timeline.duration(),
        "frames": timeline.frames,
        "width": timeline.width,
        "height": timeline.height,
        "fps": timeline.fps,
    })
}
