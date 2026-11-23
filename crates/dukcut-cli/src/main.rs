use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use dukcut_media::{EncodeOptions, VideoFrame, VideoReader, VideoWriter};
use dukcut_render::cpu::{self, Yuv420Mut};
use dukcut_render::{Compositor, Placement, Yuv420};

#[derive(Parser)]
#[command(
    name = "dukcut",
    version,
    about = "AI-native programmatic video engine"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Backend {
    /// Planar YUV compositing on all CPU cores.
    Cpu,
    /// wgpu (Vulkan/GL), hardware or software.
    Gpu,
}

#[derive(Subcommand)]
enum Command {
    /// Phase 0 benchmark: decode → GPU composite → encode one clip, with per-stage timings.
    Spike {
        input: PathBuf,
        output: PathBuf,
        /// Output width (defaults to the source width).
        #[arg(long)]
        width: Option<u32>,
        /// Output height (defaults to the source height).
        #[arg(long)]
        height: Option<u32>,
        /// Size of the clip on the canvas, 1.0 = fill.
        #[arg(long, default_value_t = 0.8)]
        scale: f32,
        /// Stop after this many frames.
        #[arg(long)]
        frames: Option<u64>,
        #[arg(long, default_value = "veryfast")]
        preset: String,
        #[arg(long, default_value_t = 23)]
        crf: u8,
        #[arg(long, value_enum, default_value = "cpu")]
        backend: Backend,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Spike {
            input,
            output,
            width,
            height,
            scale,
            frames,
            preset,
            crf,
            backend,
        } => spike(
            input,
            output,
            width,
            height,
            scale,
            frames,
            EncodeOptions { preset, crf },
            backend,
        ),
    }
}

fn spike(
    input: PathBuf,
    output: PathBuf,
    width: Option<u32>,
    height: Option<u32>,
    scale: f32,
    limit: Option<u64>,
    options: EncodeOptions,
    backend: Backend,
) -> Result<()> {
    let started = Instant::now();
    let mut reader = VideoReader::open(&input)?;
    let info = reader.info();
    let (width, height) = (width.unwrap_or(info.width), height.unwrap_or(info.height));
    let background = [0.05f32, 0.05, 0.08];
    let mut compositor = match backend {
        Backend::Gpu => {
            let mut compositor = Compositor::new(width, height)?;
            compositor.background = [
                background[0] as f64,
                background[1] as f64,
                background[2] as f64,
                1.0,
            ];
            Some(compositor)
        }
        Backend::Cpu => None,
    };
    let background = cpu::rgb_to_yuv709(background);
    let mut writer = VideoWriter::create(&output, width, height, info.frame_rate, &options)?;
    let setup = started.elapsed();

    let placement = Placement {
        scale: [scale, scale],
        ..Default::default()
    };
    let mut frame = VideoFrame::empty();
    let mut canvas = vec![0u8; (width * height * 4) as usize];
    let (mut decode, mut composite, mut encode) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut count = 0u64;
    let work = Instant::now();
    while limit.is_none_or(|limit| count < limit) {
        let t = Instant::now();
        if !reader.read(&mut frame)? {
            break;
        }
        decode += t.elapsed();

        let t = Instant::now();
        let picture = Yuv420 {
            width: frame.width(),
            height: frame.height(),
            planes: [frame.data(0), frame.data(1), frame.data(2)],
            strides: [
                frame.stride(0) as u32,
                frame.stride(1) as u32,
                frame.stride(2) as u32,
            ],
        };
        if let Some(compositor) = &mut compositor {
            compositor.render(&picture, placement, &mut canvas)?;
            composite += t.elapsed();

            let t = Instant::now();
            writer.write_rgba(&canvas)?;
            encode += t.elapsed();
        } else {
            // Compositing happens inside the encoder's own frame, so the two
            // stages are timed separately through this cell.
            let mut drawn = Duration::ZERO;
            writer.write_yuv420(|planes, strides| {
                let mut target = Yuv420Mut {
                    width,
                    height,
                    planes,
                    strides: strides.map(|s| s as u32),
                };
                cpu::composite(&mut target, background, &picture, placement);
                drawn = t.elapsed();
            })?;
            composite += drawn;
            encode += t.elapsed() - drawn;
        }
        count += 1;
    }
    let t = Instant::now();
    writer.finish()?;
    encode += t.elapsed();
    let total = work.elapsed();

    let per_frame = |d: Duration| d.as_secs_f64() * 1000.0 / count.max(1) as f64;
    let fps = count as f64 / total.as_secs_f64();
    let device = match &compositor {
        Some(compositor) => compositor.adapter(),
        None => format!(
            "CPU, {} threads",
            std::thread::available_parallelism().map_or(1, |n| n.get())
        ),
    };
    println!("device     {device}");
    println!(
        "source     {}x{} @ {:.3} fps",
        info.width,
        info.height,
        info.frame_rate.as_f64()
    );
    println!("output     {width}x{height}, {count} frames");
    println!("setup      {:.0} ms", setup.as_secs_f64() * 1000.0);
    println!("decode     {:.2} ms/frame", per_frame(decode));
    println!("composite  {:.2} ms/frame", per_frame(composite));
    println!("encode     {:.2} ms/frame", per_frame(encode));
    println!(
        "total      {:.2} s → {fps:.1} fps ({:.2}x realtime)",
        total.as_secs_f64(),
        fps / info.frame_rate.as_f64()
    );
    Ok(())
}
