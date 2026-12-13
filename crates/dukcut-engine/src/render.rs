use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::{FrameRate, Timeline};
use dukcut_media::{
    AudioWriter, CopySource, EncodeOptions, EncoderChoice, GifWriter, Labels, OutputFormat,
    SoundPackets, VideoCodec, Writer,
};
use dukcut_render::cpu::Yuv420Mut;

use crate::compose::{ClipTime, Compositor, Mixer, Spent};
use crate::mix::{self, Master};
use crate::pieces::{self, Cache, Piece};
use crate::plan::{self, CopyPlan};
use crate::progress::{self, Plan, Stage, StopOnly, Unwatched, Watch};

#[derive(Clone, Debug)]
pub struct RenderOptions {
    /// The codec and its settings; the output's extension decides what
    /// `encode.codec` leaves open (see [`dukcut_media::output_format`]).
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
    /// Pieces to encode at once. Automatic for scenes, otherwise one per core.
    pub workers: Option<usize>,
    /// Software (the default) or a hardware video encoder. A hardware one
    /// writes the whole output in one pass, as other codecs are written.
    pub encoder: EncoderChoice,
    /// A preview: the timeline drawn at this fraction of its size, from 0
    /// (not included) to 1, the full size (see [`crate::preview`]). Its
    /// pieces are cached apart from those of the full size, its sound is
    /// the same, and nothing is copied from sources, whose pictures are
    /// full size.
    pub scale: f64,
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
            encoder: EncoderChoice::Software,
            scale: 1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderStats {
    pub frames: i64,
    /// How many of `frames` were copied from a source without re-encoding.
    pub copied: i64,
    /// How many of `frames` were taken from the cache of an earlier render.
    pub cached: i64,
    /// Scene layers restored while redrawing changed pieces.
    pub scene_cache_hits: u64,
    pub elapsed: Duration,
    /// Pieces encoded by this render and the workers that encoded them;
    /// both 0 when the output is written in one pass.
    pub pieces: usize,
    pub workers: usize,
    /// Of `elapsed`, the time spent encoding the pieces the cache lacked,
    /// and assembling the file from them (with the sound mixed). Both zero
    /// when the output is written in one pass.
    pub encoding: Duration,
    pub assembling: Duration,
    /// Where the time went, stage by stage and clip by clip.
    pub timings: Timings,
    /// The FFmpeg encoder of the video, e.g. `libx264` or `h264_nvenc`;
    /// `None` for a file of sound alone.
    pub encoder: Option<&'static str>,
    /// Why that encoder, when one was asked for with `encoder`.
    pub encoder_note: Option<String>,
}

/// Where a render's time went. Pieces are encoded side by side, so the
/// times add up to more than the render took.
#[derive(Clone, Debug, Default)]
pub struct Timings {
    /// Working out what to copy from the sources and what to encode.
    pub prepare: Duration,
    /// Opening, seeking and decoding sources, converting their pictures to
    /// the working space included.
    pub decode: Duration,
    /// Drawing the frames, apart from decoding their sources.
    pub compose: Duration,
    /// Encoding the pictures.
    pub encode: Duration,
    /// Mixing the sound, measuring its loudness and encoding it.
    pub audio: Duration,
    /// Putting the file together from the pieces and the stretches copied
    /// from sources.
    pub assemble: Duration,
    /// Drawing each clip of the timeline, its decoding included and the
    /// background under it not, by track and clip. The frames of a
    /// transition count for both its clips, and its time is shared
    /// between them.
    pub clips: Vec<Vec<ClipTime>>,
    /// Filling the canvas with the background, on the frames where no
    /// clip covered it first.
    pub background: ClipTime,
}

impl Timings {
    fn of(timeline: &Timeline) -> Self {
        Timings {
            clips: (timeline.tracks.iter())
                .map(|track| vec![ClipTime::default(); track.clips.len()])
                .collect(),
            ..Default::default()
        }
    }

    /// Counts one picture that took `total` to draw and encode, `drawing`
    /// of it to draw.
    fn picture(&mut self, total: Duration, drawing: Duration) {
        self.compose += drawing;
        self.encode += total.saturating_sub(drawing);
    }

    /// Takes what a compositor that is done drawing spent: its decoding,
    /// out of the time counted as drawing, and its clips' times.
    fn drew(&mut self, spent: &Spent) {
        self.decode += spent.decoding;
        self.compose = self.compose.saturating_sub(spent.decoding);
        add_clips(&mut self.clips, &spent.clips);
        add_time(&mut self.background, &spent.background);
    }

    fn add(&mut self, other: &Timings) {
        self.prepare += other.prepare;
        self.decode += other.decode;
        self.compose += other.compose;
        self.encode += other.encode;
        self.audio += other.audio;
        self.assemble += other.assemble;
        add_clips(&mut self.clips, &other.clips);
        add_time(&mut self.background, &other.background);
    }
}

fn add_clips(to: &mut [Vec<ClipTime>], from: &[Vec<ClipTime>]) {
    for (to, from) in to.iter_mut().zip(from) {
        for (to, from) in to.iter_mut().zip(from) {
            add_time(to, from);
        }
    }
}

fn add_time(to: &mut ClipTime, from: &ClipTime) {
    to.time += from.time;
    to.frames += from.frames;
}

/// Draws output frame `frame` of `timeline` with `compositor` into the
/// next picture of `writer`, counting the time it takes to draw and to
/// encode.
fn write_frame(
    writer: &mut Writer,
    compositor: &mut Compositor,
    timeline: &Timeline,
    frame: i64,
    timings: &mut Timings,
) -> Result<()> {
    let (width, height) = (timeline.width, timeline.height);
    let started = Instant::now();
    let mut drawing = Duration::ZERO;
    writer.write_video(|planes, strides| {
        let mut canvas = Yuv420Mut {
            width,
            height,
            planes,
            strides: strides.map(|s| s as u32),
        };
        let drawn = Instant::now();
        let result = compositor.draw(frame, &mut canvas);
        drawing = drawn.elapsed();
        result
    })?;
    timings.picture(started.elapsed(), drawing);
    Ok(())
}

/// [`write_frame`] for an output that keeps transparency: the frame is
/// drawn over nothing, with its alpha.
fn write_transparent_frame(
    writer: &mut Writer,
    compositor: &mut Compositor,
    timeline: &Timeline,
    frame: i64,
    timings: &mut Timings,
) -> Result<()> {
    let (width, height) = (timeline.width, timeline.height);
    let started = Instant::now();
    let mut drawing = Duration::ZERO;
    writer.write_video_with_alpha(|planes, strides, alpha, alpha_stride| {
        let mut canvas = Yuv420Mut {
            width,
            height,
            planes,
            strides: strides.map(|s| s as u32),
        };
        let drawn = Instant::now();
        let result = compositor.draw_transparent(frame, &mut canvas, alpha, alpha_stride);
        drawing = drawn.elapsed();
        result
    })?;
    timings.picture(started.elapsed(), drawing);
    Ok(())
}

/// Threads each piece's encoder and decoders use. Pieces run side by side,
/// one per core, so each needs few; a fixed number also keeps a piece's
/// bytes the same from one machine and one render to the next.
const PIECE_THREADS: u32 = 2;

/// The chapters (from the markers with a `chapter` title) and the tags
/// (from the project's `metadata`) of a render of `frames`, in seconds
/// from its start. Only the file put together at the end holds them, so
/// they are in no piece or sound key: changing them re-encodes nothing.
pub fn labels(timeline: &Timeline, frames: &Range<i64>) -> Labels {
    let fps = timeline.fps;
    Labels {
        chapters: dukcut_core::marker::chapters(timeline, frames)
            .into_iter()
            .map(|chapter| dukcut_media::Chapter {
                start: fps.frame_time(chapter.start),
                end: fps.frame_time(chapter.end),
                title: chapter.title,
            })
            .collect(),
        tags: timeline
            .metadata
            .as_ref()
            .map(|metadata| metadata.tags())
            .unwrap_or_default()
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    }
}

/// Renders `timeline` to the media file at `output`.
pub fn render(timeline: &Timeline, output: &Path, options: &RenderOptions) -> Result<RenderStats> {
    render_with(timeline, output, options, &Unwatched)
}

/// [`render`], telling `watch` how it goes and stopping when it asks. The
/// file is written under a hidden name beside `output` and renamed to it
/// once complete, so a render that fails or is stopped leaves no part of
/// one there; the pieces it finished stay in the cache.
pub fn render_with(
    timeline: &Timeline,
    output: &Path,
    options: &RenderOptions,
    watch: &dyn Watch,
) -> Result<RenderStats> {
    let partial = progress::partial(output);
    let target = partial.as_deref().unwrap_or(output);
    let rendered = render_into(timeline, output, target, options, watch);
    if let Some(partial) = &partial {
        match &rendered {
            Ok(_) => std::fs::rename(partial, output)
                .with_context(|| format!("cannot write {}", output.display()))?,
            Err(_) => {
                let _ = std::fs::remove_file(partial);
            }
        }
    }
    rendered
}

/// [`render_with`], writing the file at `target`; `output` names it.
fn render_into(
    timeline: &Timeline,
    output: &Path,
    target: &Path,
    options: &RenderOptions,
    watch: &dyn Watch,
) -> Result<RenderStats> {
    let started = Instant::now();
    anyhow::ensure!(
        options.scale > 0.0 && options.scale <= 1.0,
        "the scale of a render must be more than 0 and at most 1, not {}",
        options.scale
    );
    // Sources are read at the scale the canvas was made at; 1 at full size.
    let scaled = (options.scale < 1.0).then(|| crate::preview::scaled(timeline, options.scale));
    let (timeline, shrink) = match &scaled {
        Some((scaled, actual)) => (scaled, *actual),
        None => (timeline, 1.0),
    };
    let frames = options.frames.clone().unwrap_or(0..timeline.frames);
    anyhow::ensure!(
        0 <= frames.start && frames.start < frames.end && frames.end <= timeline.frames,
        "range must lie within the timeline's {} frames",
        timeline.frames
    );
    // Settle what to write, and that this build can, before any work. A
    // transparent background is kept, so the output must hold it.
    let asked = EncodeOptions {
        alpha: timeline.transparent,
        ..options.encode.clone()
    };
    let codec = match dukcut_media::output_format(output, &asked)? {
        OutputFormat::Audio(_) => None,
        OutputFormat::Video { codec, .. } => Some(codec),
    };
    // Hardware encoding, when asked for, settles here; it only ever takes
    // the one-pass path below.
    let choice = match options.encode.hardware {
        Some(hardware) => EncoderChoice::Hardware(hardware),
        None => options.encoder,
    };
    // Transparency is only encoded in software.
    let choice = match (timeline.transparent, choice) {
        (true, EncoderChoice::Hardware(hardware)) => anyhow::bail!(
            "a transparent background is encoded in software, which --encoder {hardware} is not; \
             leave --encoder out"
        ),
        (true, _) => EncoderChoice::Software,
        (false, choice) => choice,
    };
    let chosen = match codec {
        Some(codec) => Some(dukcut_media::choose_encoder(
            choice,
            codec,
            timeline.width,
            timeline.height,
        )?),
        None => {
            if let EncoderChoice::Hardware(hardware) = choice {
                anyhow::bail!(
                    "{} holds only sound, which --encoder {hardware} does not encode",
                    output.display()
                );
            }
            None
        }
    };
    let hardware = chosen.as_ref().and_then(|chosen| chosen.hardware);
    let encoder = chosen.as_ref().map(|chosen| chosen.encoder);
    let encoder_note = chosen.and_then(|chosen| chosen.note);
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    if let Some(note) = &encoder_note {
        watch.note(note);
    }
    let encode = EncodeOptions {
        codec,
        alpha: timeline.transparent && codec.is_some(),
        hardware,
        ..options.encode.clone()
    };
    let done = |timings| RenderStats {
        frames: frames.end - frames.start,
        copied: 0,
        cached: 0,
        scene_cache_hits: 0,
        elapsed: started.elapsed(),
        pieces: 0,
        workers: 0,
        encoding: Duration::ZERO,
        assembling: Duration::ZERO,
        timings,
        encoder,
        encoder_note: encoder_note.clone(),
    };
    // Assembling a file from pieces relies on how MP4 stores H.264, HEVC
    // and AV1; other containers are written in one go (see
    // docs/rendering.md).
    let mp4 = output
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["mp4", "mov", "m4v"].contains(&e.to_lowercase().as_str()));
    // GIF holds neither chapters nor tags.
    let labels = labels(timeline, &frames);
    let length = frames.end - frames.start;
    let one_pass = |stage| {
        watch.plan(&Plan {
            frames: length,
            encode_frames: length,
            one_pass: true,
            sound_cached: Mixer::has_audio(timeline).then_some(false),
            ..Default::default()
        });
        watch.stage(stage);
    };
    match codec {
        None => {
            one_pass(Stage::Sound);
            let timings = encode_audio(timeline, &frames, target, &encode, &labels, watch)?;
            return Ok(done(timings));
        }
        Some(VideoCodec::Gif) => {
            one_pass(Stage::Encoding);
            return Ok(done(encode_gif(
                timeline, &frames, target, &encode, shrink, watch,
            )?));
        }
        // Pieces are H.264, HEVC or AV1 (from SVT-AV1), none of which keeps
        // transparency here, and hardware pieces could not share a stream
        // with copied packets or with each other (see docs/rendering.md).
        Some(codec) if pieceable(codec, encoder) && mp4 && !encode.alpha && hardware.is_none() => {}
        Some(_) => {
            one_pass(Stage::Encoding);
            let timings =
                encode_directly(timeline, &frames, target, &encode, &labels, shrink, watch)?;
            return Ok(done(timings));
        }
    }

    let mut timings = Timings::of(timeline);
    watch.stage(Stage::Preparing);
    let preparing = Instant::now();
    // Only H.264 is copied from sources (see `CopySource::open`): an
    // HEVC or AV1 output encodes every frame, in pieces.
    // A source's packets are of its full size: a preview encodes them all.
    let plan = if options.reencode_all || codec != Some(VideoCodec::H264) || shrink < 1.0 {
        CopyPlan::default()
    } else {
        plan::plan(timeline, &frames)
    };
    let parameter_set_id = Writer::parameter_set_id(&plan.sets)?;
    let encode = EncodeOptions {
        threads: encode.threads.or(Some(PIECE_THREADS)),
        ..encode
    };
    // Every encoder setting, the codec first among them, shapes the pieces.
    let mut settings = format!("{encode:?} {parameter_set_id:?}");
    // H.264 keys stay as they were; AV1 has more than one encoder.
    if let (Some(codec), Some(encoder)) = (codec, encoder)
        && codec != VideoCodec::H264
    {
        settings.push_str(&format!(" {encoder}"));
    }
    // Only written for a preview, so the keys of full-size pieces stay. The
    // canvas size alone does not tell it: a smaller project drawn whole
    // reads its sources larger.
    if shrink < 1.0 {
        settings.push_str(&format!(" sources at {shrink:.6}"));
    }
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
    let has_scenes = contains_scenes(timeline);
    let layers = options
        .cache
        .as_ref()
        .filter(|_| has_scenes && options.cache_limit > 0)
        .map(|dir| crate::compose::LayerCache::new(dir, options.cache_limit));
    let workers = options
        .workers
        .unwrap_or_else(|| {
            if has_scenes {
                scene_workers(timeline, cores)
            } else {
                cores
            }
        })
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
    // The sound the visualizers of the pieces to draw show, measured once
    // for all the workers.
    if let (Some(first), Some(last)) = (missing.first(), missing.last()) {
        crate::listen::prepare(timeline, &(first.0.start..last.0.end))?;
    }
    timings.prepare = preparing.elapsed();
    let work = |run: Vec<(&Range<i64>, &str)>| -> Result<Timings> {
        let (width, height) = (timeline.width, timeline.height);
        let mut compositor = Compositor::new(timeline)
            .with_layers(layers.clone())
            .with_decoder_threads(PIECE_THREADS as usize)
            .with_source_scale(shrink);
        let mut timings = Timings::of(timeline);
        for (frames, key) in run {
            let opening = Instant::now();
            let mut writer = Writer::create_piece(
                cache.draft(key),
                width,
                height,
                timeline.fps,
                &encode,
                parameter_set_id,
            )?;
            timings.encode += opening.elapsed();
            let written = (frames.clone()).try_for_each(|frame| {
                progress::check(watch)?;
                write_frame(&mut writer, &mut compositor, timeline, frame, &mut timings)?;
                watch.frames(1, true);
                Ok::<_, anyhow::Error>(())
            });
            if let Err(error) = written {
                drop(writer);
                let _ = std::fs::remove_file(cache.draft(key));
                return Err(error);
            }
            let finishing = Instant::now();
            writer.finish()?;
            cache.publish(key)?;
            timings.encode += finishing.elapsed();
        }
        timings.drew(compositor.spent());
        Ok(timings)
    };
    let work = &work;
    let has_audio = Mixer::has_audio(timeline);
    // The sound is encoded once into a file of its own in the cache, under
    // a key of everything that is heard and how it is encoded, and copied
    // into the output from there; a render that changes nothing audible
    // finds it there.
    let sound_key = match has_audio {
        true => {
            let settings = format!("aac {}", encode.audio_bitrate);
            let key = pieces::hash(&format!(
                "{} {settings}",
                mix::sound_key(timeline, &frames)?
            ));
            Some(key)
        }
        false => None,
    };
    let length = timeline.fps.frame_time(frames.end) - timeline.fps.frame_time(frames.start);
    let missing_sound = sound_key
        .as_ref()
        .filter(|key| !cache.has_sound(key, length));
    progress::check(watch)?;
    let copied_frames: i64 = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Copy(segment) => Some(segment.frames.end - segment.frames.start),
            Piece::Encode { .. } => None,
        })
        .sum();
    let cached_pieces = (pieces.iter())
        .filter_map(|piece| match piece {
            Piece::Encode { key, .. } if !seen.contains(key.as_str()) => Some(key.as_str()),
            _ => None,
        })
        .collect::<HashSet<_>>()
        .len();
    watch.plan(&Plan {
        frames: frames.end - frames.start,
        encode_frames: total,
        cached_frames: cached,
        copied_frames,
        pieces: missing.len(),
        cached_pieces,
        workers: if missing.is_empty() { 0 } else { workers },
        one_pass: false,
        sound_cached: sound_key.as_ref().map(|_| missing_sound.is_none()),
    });
    watch.frames(cached, false);
    watch.stage(Stage::Pieces);
    let encoding = Instant::now();
    let (outcomes, sounded) = std::thread::scope(|scope| {
        // Mixed (measured first for a loudness target) and encoded while
        // the pictures are.
        let sounding = missing_sound.map(|key| {
            scope.spawn(|| {
                let draft = cache.sound_draft(key);
                // Only how the sound is encoded, which its key holds.
                let alone = EncodeOptions {
                    audio_bitrate: encode.audio_bitrate,
                    ..Default::default()
                };
                let timings = encode_audio(
                    timeline,
                    &frames,
                    &draft,
                    &alone,
                    &Labels::default(),
                    &StopOnly(watch),
                );
                let timings = timings.inspect_err(|_| {
                    let _ = std::fs::remove_file(&draft);
                })?;
                cache.publish_sound(key)?;
                Ok::<_, anyhow::Error>(timings.audio)
            })
        });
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
        let outcomes: Vec<Result<Timings>> = handles
            .into_iter()
            .map(|handle| handle.join().expect("a render worker panicked"))
            .collect();
        let sounded = sounding.map(|handle| handle.join().expect("encoding the sound panicked"));
        (outcomes, sounded)
    });
    for outcome in outcomes {
        timings.add(&outcome?);
    }
    if let Some(took) = sounded.transpose()? {
        timings.audio += took;
    }
    let encoding = encoding.elapsed();

    // Assemble: every picture is now a packet somewhere, in a source file or
    // a cached piece. Audio is mixed and encoded along the way.
    progress::check(watch)?;
    watch.stage(Stage::Assembling);
    // Pieces that show the same as one encoded above are done with it.
    watch.frames(
        frames.end - frames.start - copied_frames - cached - total,
        false,
    );
    let assembling = Instant::now();
    let (width, height, fps) = (timeline.width, timeline.height, timeline.fps);
    let mut sound = sound_key
        .as_ref()
        .map(|key| SoundPackets::open(cache.sound(key)))
        .transpose()?;
    // x264 states its reorder delay, which the writer reads from its own
    // encoder; x265 (as FFmpeg 6 runs it) does not, so the pieces tell:
    // the deepest of them sets the decode times of all.
    let mut reorder_delay = plan.reorder_delay;
    if codec != Some(VideoCodec::H264) {
        let mut asked = HashSet::new();
        for piece in &pieces {
            if let Piece::Encode { key, .. } = piece
                && asked.insert(key.as_str())
            {
                let lead = CopySource::open_piece(cache.path(key))?.lead(fps)?;
                reorder_delay = reorder_delay.max(lead);
            }
        }
    }
    let mut writer = match &sound {
        Some(sound) => Writer::create_for_copy_with_sound(
            target,
            width,
            height,
            fps,
            sound,
            &encode,
            &plan.sets,
            reorder_delay,
            &labels,
        )?,
        None => Writer::create_for_copy(
            target,
            width,
            height,
            fps,
            None,
            &encode,
            &plan.sets,
            reorder_delay,
            &labels,
        )?,
    };
    let mut frame = frames.start;
    let mut copied = 0;
    for piece in &pieces {
        let (range, mut source, first) = match piece {
            Piece::Copy(segment) => {
                let mut source = CopySource::open(&segment.path)?
                    .context("copy source is no longer readable")?;
                let first = source.seek_to_key(segment.key.pts, segment.key.time)?;
                copied += segment.frames.end - segment.frames.start;
                progress::check(watch)?;
                (&segment.frames, source, Some(first))
            }
            Piece::Encode { frames, key } => {
                let source = CopySource::open_piece(cache.path(key))?;
                writer.check_piece(&source)?;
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
            frame += 1;
            if let Piece::Copy(_) = piece {
                watch.frames(1, false);
            }
            // Keep the sound flowing so the two streams stay interleaved.
            if let Some(sound) = &mut sound {
                let until = fps.frame_time(frame - frames.start);
                while let Some(packet) = sound.next_before(until)? {
                    writer.copy_audio(packet)?;
                }
            }
        }
    }
    if let Some(sound) = &mut sound {
        while let Some(packet) = sound.rest()? {
            writer.copy_audio(packet)?;
        }
    }
    writer.finish()?;
    let assembling = assembling.elapsed();
    timings.assemble = assembling;

    let used: Vec<&str> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Encode { key, .. } => Some(key.as_str()),
            Piece::Copy(_) => None,
        })
        .collect();
    if let Some(key) = &sound_key {
        cache.touch_sound(key);
    }
    cache.prune(&used, options.cache_limit);
    Ok(RenderStats {
        frames: frames.end - frames.start,
        copied,
        cached,
        scene_cache_hits: layers.as_ref().map_or(0, crate::compose::LayerCache::hits),
        elapsed: started.elapsed(),
        pieces: missing.len(),
        workers: if missing.is_empty() { 0 } else { workers },
        encoding,
        assembling,
        timings,
        encoder,
        encoder_note,
    })
}

/// Whether `codec`, from `encoder`, can be encoded in pieces and joined:
/// each piece starts on a keyframe, ends with nothing pending, and has the
/// same header as every other piece encoded with the same settings, its
/// bytes fixed by a set number of threads. libaom is left out: it is the
/// fallback when SVT-AV1 is missing and its join was never verified.
fn pieceable(codec: VideoCodec, encoder: Option<&str>) -> bool {
    match codec {
        VideoCodec::H264 | VideoCodec::Hevc => true,
        VideoCodec::Av1 => encoder == Some("libsvtav1"),
        _ => false,
    }
}

/// Composites and encodes frame by frame into one encoder: the path for
/// containers that cannot be assembled from pieces.
fn encode_directly(
    timeline: &Timeline,
    frames: &Range<i64>,
    output: &Path,
    encode: &EncodeOptions,
    labels: &Labels,
    shrink: f64,
    watch: &dyn Watch,
) -> Result<Timings> {
    let mut timings = Timings::of(timeline);
    let has_audio = Mixer::has_audio(timeline);
    let opening = Instant::now();
    let mut writer = Writer::create_labelled(
        output,
        timeline.width,
        timeline.height,
        timeline.fps,
        has_audio.then_some(timeline.sample_rate),
        &delivered(timeline, encode),
        labels,
    )?;
    timings.encode += opening.elapsed();
    crate::listen::prepare(timeline, frames)?;
    let mut compositor = Compositor::new(timeline).with_source_scale(shrink);
    let opening = Instant::now();
    let mut mixer = Master::new(timeline)?;
    timings.audio += opening.elapsed();
    for frame in frames.clone() {
        progress::check(watch)?;
        match encode.alpha {
            true => write_transparent_frame(
                &mut writer,
                &mut compositor,
                timeline,
                frame,
                &mut timings,
            )?,
            false => write_frame(&mut writer, &mut compositor, timeline, frame, &mut timings)?,
        }
        if has_audio {
            let started = Instant::now();
            writer.write_audio(mixer.mix(frame)?)?;
            timings.audio += started.elapsed();
        }
        watch.frames(1, true);
    }
    let finishing = Instant::now();
    writer.finish()?;
    timings.encode += finishing.elapsed();
    timings.drew(compositor.spent());
    Ok(timings)
}

/// `encode` with the sound in as many channels as `timeline` delivers.
fn delivered(timeline: &Timeline, encode: &EncodeOptions) -> EncodeOptions {
    EncodeOptions {
        mono: timeline.channels == dukcut_core::project::AudioLayout::Mono,
        ..encode.clone()
    }
}

/// Writes only the mix: exactly the sound a video render of `frames` holds.
fn encode_audio(
    timeline: &Timeline,
    frames: &Range<i64>,
    output: &Path,
    encode: &EncodeOptions,
    labels: &Labels,
    watch: &dyn Watch,
) -> Result<Timings> {
    anyhow::ensure!(
        Mixer::has_audio(timeline),
        "the project has no sound to write"
    );
    let started = Instant::now();
    let mut mixer = Master::new(timeline)?;
    let encode = delivered(timeline, encode);
    let mut writer = AudioWriter::create_labelled(output, timeline.sample_rate, &encode, labels)?;
    for frame in frames.clone() {
        progress::check(watch)?;
        writer.write(mixer.mix(frame)?)?;
        watch.frames(1, true);
    }
    writer.finish()?;
    Ok(Timings {
        audio: started.elapsed(),
        ..Timings::of(timeline)
    })
}

/// GIF pictures per second when `--fps` is not given, at most.
const GIF_FPS: u32 = 15;
/// GIF width when `--width` is not given, at most.
const GIF_WIDTH: u32 = 480;

/// Writes an animated GIF, usually smaller and at a lower rate than the
/// project: each GIF picture shows the timeline frame on screen at its time.
fn encode_gif(
    timeline: &Timeline,
    frames: &Range<i64>,
    output: &Path,
    encode: &EncodeOptions,
    shrink: f64,
    watch: &dyn Watch,
) -> Result<Timings> {
    let project = timeline.fps;
    let fps = encode
        .fps
        .unwrap_or(match project.as_f64() > GIF_FPS as f64 {
            true => FrameRate::new(GIF_FPS, 1),
            false => project,
        });
    anyhow::ensure!(
        fps.num as u64 * project.den as u64 <= project.num as u64 * fps.den as u64,
        "--fps {fps} is more than the project's {project}"
    );
    anyhow::ensure!(
        fps.as_f64() <= 50.0,
        "GIF cannot play faster than 50 frames per second"
    );
    let width = encode.width.unwrap_or(timeline.width.min(GIF_WIDTH));
    anyhow::ensure!(
        (1..=timeline.width).contains(&width),
        "--width must be from 1 to the project's width, {}",
        timeline.width
    );
    let height = ((width as u64 * timeline.height as u64 + timeline.width as u64 / 2)
        / timeline.width as u64)
        .max(1) as u32;

    // GIF picture k is at k / fps seconds into the range.
    let (tn, td) = (project.num as i128, project.den as i128);
    let (gn, gd) = (fps.num as i128, fps.den as i128);
    let length = (frames.end - frames.start) as i128;
    let count = ((length * td * gn + tn * gd - 1) / (tn * gd)) as i64;
    let shown = |k: i64| frames.start + (k as i128 * gd * tn / (gn * td)) as i64;

    let started = Instant::now();
    let mut timings = Timings::of(timeline);
    let source = (timeline.width, timeline.height);
    crate::listen::prepare(timeline, frames)?;
    let mut writer = GifWriter::create(output, source, (width, height), fps)?;
    let mut compositor = Compositor::new(timeline).with_source_scale(shrink);
    let mut drawing = Duration::ZERO;
    let mut draw = |frame: i64, planes: [&mut [u8]; 3], strides: [usize; 3]| {
        let mut canvas = Yuv420Mut {
            width: source.0,
            height: source.1,
            planes,
            strides: strides.map(|s| s as u32),
        };
        let started = Instant::now();
        let drawn = compositor.draw(frame, &mut canvas);
        drawing += started.elapsed();
        drawn
    };
    // One palette for the whole animation, from pictures spread over it.
    let samples = count.min(32);
    for n in 0..samples {
        let frame = shown(n * count / samples);
        writer.sample(|planes, strides| draw(frame, planes, strides))?;
    }
    for k in 0..count {
        progress::check(watch)?;
        let frame = shown(k);
        writer.write_video(|planes, strides| draw(frame, planes, strides))?;
        // Each picture stands for the timeline frames up to the next one.
        let until = if k + 1 < count {
            shown(k + 1)
        } else {
            frames.end
        };
        watch.frames(until - frame.max(frames.start), true);
    }
    writer.finish()?;
    timings.picture(started.elapsed(), drawing);
    timings.drew(compositor.spent());
    Ok(timings)
}

fn contains_scenes(timeline: &Timeline) -> bool {
    timeline
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .any(|clip| match &clip.source {
            dukcut_core::Source::Scene(_) => true,
            dukcut_core::Source::Composition(nested) => contains_scenes(&nested.timeline),
            _ => false,
        })
}

fn scene_workers(timeline: &Timeline, cores: usize) -> usize {
    // Scene bands already use Rayon. Reserve space for decoders and the OS.
    let available = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|info| {
            info.lines()
                .find_map(|l| l.strip_prefix("MemAvailable:"))?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .map_or(2 << 30, |kb| kb.saturating_mul(1024));
    let per_worker = 128 * u64::from(timeline.width) * u64::from(timeline.height) + (128 << 20);
    ((available / 2 / per_worker) as usize).clamp(1, cores.div_ceil(2))
}
