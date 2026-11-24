use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::Timeline;
use dukcut_media::{CopySource, EncodeOptions, Writer};
use dukcut_render::cpu::Yuv420Mut;

use crate::compose::{Compositor, Mixer};
use crate::mix::{self, Master};
use crate::pieces::{self, Cache, Piece};
use crate::plan::{self, CopyPlan};

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub encode: EncodeOptions,
    /// Output frames to render; the whole timeline when `None`.
    pub frames: Option<Range<i64>>,
    /// Encode every frame, even those that could be copied from their source.
    pub reencode_all: bool,
    /// Where encoded pieces are kept between renders, so that a later render
    /// only encodes what changed. Nothing is kept when `None`.
    pub cache: Option<PathBuf>,
    /// Most bytes the cache may hold after a render.
    pub cache_limit: u64,
    /// Pieces to encode at once; one per core when `None`.
    pub workers: Option<usize>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            encode: EncodeOptions::default(),
            frames: None,
            reencode_all: false,
            cache: None,
            cache_limit: 2 << 30,
            workers: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderStats {
    pub frames: i64,
    /// How many of `frames` were copied from a source without re-encoding.
    pub copied: i64,
    /// How many of `frames` were taken from the cache of an earlier render.
    pub cached: i64,
    pub elapsed: Duration,
}

/// Threads each piece's encoder and decoders use. Pieces run side by side,
/// one per core, so each needs few; a fixed number also keeps a piece's
/// bytes the same from one machine and one render to the next.
const PIECE_THREADS: u32 = 2;

/// Renders `timeline` to the media file at `output`.
pub fn render(timeline: &Timeline, output: &Path, options: &RenderOptions) -> Result<RenderStats> {
    let started = Instant::now();
    let frames = options.frames.clone().unwrap_or(0..timeline.frames);
    anyhow::ensure!(
        0 <= frames.start && frames.start < frames.end && frames.end <= timeline.frames,
        "range must lie within the timeline's {} frames",
        timeline.frames
    );
    // Assembling a file from pieces relies on how MP4 stores H.264.
    let mp4 = output
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["mp4", "mov", "m4v"].contains(&e.to_lowercase().as_str()));
    if !mp4 {
        encode_directly(timeline, &frames, output, &options.encode)?;
        return Ok(RenderStats {
            frames: frames.end - frames.start,
            copied: 0,
            cached: 0,
            elapsed: started.elapsed(),
        });
    }

    let plan = if options.reencode_all {
        CopyPlan::default()
    } else {
        plan::plan(timeline, &frames)
    };
    let parameter_set_id = Writer::parameter_set_id(&plan.sets)?;
    let encode = EncodeOptions {
        threads: options.encode.threads.or(Some(PIECE_THREADS)),
        ..options.encode.clone()
    };
    let settings = format!(
        "{} {} {:?} {:?} {parameter_set_id:?}",
        encode.preset, encode.crf, encode.keyframe_interval, encode.threads
    );
    let pieces = pieces::split(timeline, &frames, &plan.segments, &settings)?;
    let cache = match &options.cache {
        Some(directory) => Cache::persistent(directory)?,
        None => Cache::temporary(output)?,
    };

    // Encode what the cache lacks. The same picture content can appear more
    // than once on a timeline; it is encoded once.
    let mut seen = HashSet::new();
    let missing: Vec<(&Range<i64>, &str)> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Encode { frames, key } if !cache.has(key) && seen.insert(key.as_str()) => {
                Some((frames, key.as_str()))
            }
            _ => None,
        })
        .collect();
    let cached: i64 = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Encode { frames, key } if !seen.contains(key.as_str()) => {
                Some(frames.end - frames.start)
            }
            _ => None,
        })
        .sum();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = options
        .workers
        .unwrap_or(cores)
        .clamp(1, missing.len().max(1));
    // Each worker takes a run of neighbouring pieces and keeps its decoders
    // open across them, so only the first piece of a run pays for a seek.
    let total: i64 = missing
        .iter()
        .map(|(frames, _)| frames.end - frames.start)
        .sum();
    let mut runs: Vec<Vec<(&Range<i64>, &str)>> = vec![Vec::new(); workers];
    let mut done = 0;
    for job in &missing {
        runs[((done * workers as i64) / total.max(1)) as usize].push(*job);
        done += job.0.end - job.0.start;
    }
    let work = |run: Vec<(&Range<i64>, &str)>| -> Result<()> {
        let (width, height) = (timeline.width, timeline.height);
        let mut compositor = Compositor::new(timeline).with_decoder_threads(PIECE_THREADS as usize);
        for (frames, key) in run {
            let mut writer = Writer::create_piece(
                cache.draft(key),
                width,
                height,
                timeline.fps,
                &encode,
                parameter_set_id,
            )?;
            for frame in frames.clone() {
                writer.write_video(|planes, strides| {
                    let mut canvas = Yuv420Mut {
                        width,
                        height,
                        planes,
                        strides: strides.map(|s| s as u32),
                    };
                    compositor.draw(frame, &mut canvas)
                })?;
            }
            writer.finish()?;
            cache.publish(key)?;
        }
        Ok(())
    };
    let work = &work;
    let has_audio = Mixer::has_audio(timeline);
    let (outcomes, measured) = std::thread::scope(|scope| {
        // A loudness target needs the whole mix measured before any of it is
        // written; that happens while the pictures are encoded.
        let measuring = (has_audio && timeline.loudness.is_some())
            .then(|| scope.spawn(|| mix::measure(timeline)));
        // The compositor spreads each frame over a thread pool of its own.
        // With a worker per core already, that only adds contention, so
        // each worker composites on a single thread.
        let alone = |run| match rayon::ThreadPoolBuilder::new().num_threads(1).build() {
            Ok(pool) => pool.install(|| work(run)),
            Err(_) => work(run),
        };
        let handles: Vec<_> = runs
            .into_iter()
            .map(|run| scope.spawn(move || alone(run)))
            .collect();
        let outcomes: Vec<Result<()>> = handles
            .into_iter()
            .map(|handle| handle.join().expect("a render worker panicked"))
            .collect();
        let measured = measuring.map(|handle| handle.join().expect("measuring loudness panicked"));
        (outcomes, measured)
    });
    outcomes.into_iter().collect::<Result<()>>()?;
    let measured = measured.transpose()?.flatten();

    // Assemble: every picture is now a packet somewhere, in a source file or
    // a cached piece. Audio is mixed and encoded along the way.
    let audio_rate = has_audio.then_some(timeline.sample_rate);
    let (width, height, fps) = (timeline.width, timeline.height, timeline.fps);
    let mut writer = Writer::create_for_copy(
        output,
        width,
        height,
        fps,
        audio_rate,
        &encode,
        &plan.sets,
        plan.reorder_delay,
    )?;
    let mut mixer = Master::measured(timeline, measured);
    let mut frame = frames.start;
    let mut copied = 0;
    for piece in &pieces {
        let (range, mut source, first) = match piece {
            Piece::Copy(segment) => {
                let mut source = CopySource::open(&segment.path)?
                    .context("copy source is no longer readable")?;
                let first = source.seek_to_key(segment.key.pts, segment.key.time)?;
                copied += segment.frames.end - segment.frames.start;
                (&segment.frames, source, Some(first))
            }
            Piece::Encode { frames, key } => {
                let source =
                    CopySource::open(cache.path(key))?.context("an encoded piece is unreadable")?;
                (frames, source, None)
            }
        };
        let mut first = first;
        // The first packet of a piece is shown at the piece's first frame.
        let mut origin = None;
        for _ in range.clone() {
            let packet = first
                .take()
                .map_or_else(|| source.next_packet(), |first| Ok(Some(first)))?;
            let packet = packet.context("a piece of the render ended early")?;
            let time = source.info(&packet)?.time;
            let shown = range.start + (time - *origin.get_or_insert(time)).round_to_frame(fps);
            anyhow::ensure!(
                range.contains(&shown),
                "a piece of the render does not hold the frames it should"
            );
            writer.copy_video(packet, shown - frames.start)?;
            // Keep audio flowing so the two streams stay interleaved.
            if has_audio {
                writer.write_audio(mixer.mix(frame)?)?;
            }
            frame += 1;
        }
    }
    writer.finish()?;

    let used: Vec<&str> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Encode { key, .. } => Some(key.as_str()),
            Piece::Copy(_) => None,
        })
        .collect();
    cache.prune(&used, options.cache_limit);
    Ok(RenderStats {
        frames: frames.end - frames.start,
        copied,
        cached,
        elapsed: started.elapsed(),
    })
}

/// Composites and encodes frame by frame into one encoder: the path for
/// containers that cannot be assembled from pieces.
fn encode_directly(
    timeline: &Timeline,
    frames: &Range<i64>,
    output: &Path,
    encode: &EncodeOptions,
) -> Result<()> {
    let (width, height) = (timeline.width, timeline.height);
    let has_audio = Mixer::has_audio(timeline);
    let mut writer = Writer::create(
        output,
        width,
        height,
        timeline.fps,
        has_audio.then_some(timeline.sample_rate),
        encode,
    )?;
    let mut compositor = Compositor::new(timeline);
    let mut mixer = Master::new(timeline)?;
    for frame in frames.clone() {
        writer.write_video(|planes, strides| {
            let mut canvas = Yuv420Mut {
                width,
                height,
                planes,
                strides: strides.map(|s| s as u32),
            };
            compositor.draw(frame, &mut canvas)
        })?;
        if has_audio {
            writer.write_audio(mixer.mix(frame)?)?;
        }
    }
    writer.finish()
}
