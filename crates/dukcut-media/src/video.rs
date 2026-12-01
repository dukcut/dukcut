use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::{FrameRate, Time};
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling;
use ffmpeg_next as ffmpeg;

use crate::Clock;
use crate::alpha::{self, StreamAlpha};
use crate::color::{Colour, Fixup, Matrix, Tags, ToneMap, sws_table};
use crate::orient::{Display, Orientation};

/// Decoding forward this far is cheaper than seeking to a keyframe.
const SEEK_AHEAD: Time = Time(3 * dukcut_core::time::FLICKS_PER_SECOND);
/// A forward read that would decode at least this far past the frame on
/// screen to reach a keyframe seeks to it instead: frames read one after the
/// other never come near it, frames read a second or so apart skip what
/// lies between the keyframe and the frame before it.
const SKIP_TO_KEYFRAME: Time = Time(dukcut_core::time::FLICKS_PER_SECOND / 4);
/// Absorbs timestamp rounding when comparing frame times (about 1.4 µs).
const TOLERANCE: Time = Time(1000);
/// The most the frames kept for reading backwards may take: 80 frames of
/// 1080p, 20 of 4K.
const WINDOW_BYTES: usize = 256 << 20;

/// Random-access video decoding: the frame shown at any given time, as 8-bit
/// YUV 4:2:0 (with an alpha plane when the source has transparency) in the
/// working colour space: BT.709, limited range, SDR (see [`crate::color`]),
/// turned upright as the stream's display matrix asks (see
/// [`crate::orient`]).
/// Asking for increasing times decodes sequentially; asking for decreasing
/// ones with [`frame_at_backward`](Self::frame_at_backward) decodes a window
/// of frames at a time.
pub struct VideoReader {
    /// Where the decoded pictures come from.
    feed: Feed,
    clock: Clock,
    /// Whether the source has transparency this reader decodes; each
    /// picture keeps it when its own format has an alpha channel.
    transparent: bool,
    /// Threads for tone mapping.
    threads: usize,
    /// How decoded frames are converted; rebuilt when their format changes.
    conversion: Option<Conversion>,
    raw: ffmpeg::frame::Video,
    /// Between the two steps of a conversion.
    stage: ffmpeg::frame::Video,
    /// Between subsampling the chroma of a picture with transparency and
    /// converting its colour.
    subsampled: ffmpeg::frame::Video,
    /// How pictures are turned upright.
    orientation: Orientation,
    /// A converted picture before it is turned.
    unturned: ffmpeg::frame::Video,
    /// The frame at `current_time`, valid once that is set.
    current: ffmpeg::frame::Video,
    current_time: Option<Time>,
    /// The frame after `current`, decoded ahead to know when `current` ends.
    next: ffmpeg::frame::Video,
    next_time: Option<Time>,
    draining: bool,
    ended: bool,
    /// Frames decoded ahead for reading backwards.
    window: Window,
    /// Reading backwards moved the input: the next forward read seeks.
    lost: bool,
    /// How long one frame lasts, about.
    frame_step: Time,
    /// When the keyframes are, as the container's index tells (by their
    /// decoding times, never later than they are shown); empty when it
    /// does not.
    keyframes: Vec<Time>,
    /// The most memory the window may take.
    window_bytes: usize,
    /// Frames decoded so far.
    decoded: u64,
    /// Time spent opening, seeking and decoding since
    /// [`take_busy`](Self::take_busy) last took it.
    busy: Duration,
    /// Pictures are handed out at this fraction of their size, for a
    /// render at a smaller canvas (see [`shrink`](Self::shrink)).
    shrink: Option<f64>,
    shrinker: Option<Shrinker>,
    shrunk: ffmpeg::frame::Video,
}

/// Scales converted pictures down by area averaging: the size and format
/// it is for, the size it makes, and its context.
struct Shrinker {
    from: (Pixel, u32, u32),
    to: (u32, u32),
    context: scaling::Context,
}

enum Feed {
    /// A demuxer and the decoder of its video stream `stream`.
    Demuxer {
        input: ffmpeg::format::context::Input,
        decoder: ffmpeg::decoder::Video,
        stream: usize,
    },
    /// The frames of an animated WebP, which FFmpeg cannot decode.
    Webp(Box<crate::webp::Frames>),
}

/// A moment of a source between two of its frames: the frame on screen
/// then and the one after it.
pub struct Around<'a> {
    /// When `frame` starts.
    pub at: Time,
    pub frame: &'a ffmpeg::frame::Video,
    /// The frame after it and when that starts; `None` when `frame` is the
    /// last one of the stream.
    pub next: Option<(Time, &'a ffmpeg::frame::Video)>,
}

/// Consecutive frames of the stream in display order, with their times,
/// for reading backwards.
#[derive(Default)]
struct Window {
    frames: VecDeque<(Time, ffmpeg::frame::Video)>,
    /// Whether the first one is the first frame of the stream.
    from_start: bool,
    /// The time of the last frame, which is only kept as the one after the
    /// others and never found on its own; `None` when the last one ends
    /// the stream.
    after: Option<Time>,
}

impl Window {
    /// Index of the frame on screen at `time`, when the window holds it.
    fn find(&self, time: Time) -> Option<usize> {
        let first = self.frames.front()?.0;
        let reach = time + TOLERANCE;
        if reach < first {
            return self.from_start.then_some(0);
        }
        if self.after.is_some_and(|after| reach >= after) {
            return None;
        }
        Some(self.frames.partition_point(|(at, _)| *at <= reach) - 1)
    }
}

impl VideoReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_threads(path, 0)
    }

    /// Like [`open`](Self::open), limiting the decoder to `threads` threads
    /// (0 lets it use every core). Lower counts suit many readers at once.
    pub fn open_with_threads(path: impl AsRef<Path>, threads: usize) -> Result<Self> {
        Self::open_at_rate(path, None, threads)
    }

    /// Like [`open_with_threads`](Self::open_with_threads); a numbered
    /// image sequence (`frames/shot_%04d.png`) plays at `rate` frames per
    /// second (30 when `None`).
    pub fn open_at_rate(
        path: impl AsRef<Path>,
        rate: Option<FrameRate>,
        threads: usize,
    ) -> Result<Self> {
        let started = Instant::now();
        crate::init();
        let path = path.as_ref();
        let sequence = match crate::sequence::pattern(path) {
            Some(_) => {
                let first = crate::sequence::find(path)?.first;
                Some((first, rate.unwrap_or(FrameRate::new(30, 1))))
            }
            None => None,
        };
        let threads = match threads {
            0 => std::thread::available_parallelism().map_or(1, |n| n.get()),
            n => n,
        };
        if sequence.is_none() && crate::webp::is_animated(path) {
            let frames = crate::webp::Frames::open(path)?;
            let transparent = frames.transparent();
            let reader = Self::with_feed(Feed::Webp(Box::new(frames)), transparent, threads);
            return Ok(VideoReader {
                clock: Clock {
                    time_base: ffmpeg::Rational::new(1, 1000),
                    start: 0,
                },
                frame_step: Time(dukcut_core::time::FLICKS_PER_SECOND / 10),
                busy: started.elapsed(),
                ..reader
            });
        }
        let input = crate::open_input(path, sequence)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .with_context(|| format!("{} has no video stream", path.display()))?;
        let index = stream.index();
        let clock = Clock::of(&stream);
        let rate = stream.avg_frame_rate();
        let frame_step = match (rate.numerator(), rate.denominator()) {
            (num, den) if num > 0 && den > 0 => Time::from_timebase(1, den, num),
            _ => Time(dukcut_core::time::FLICKS_PER_SECOND / 30),
        };

        let keyframes = keyframes(&stream, &clock);
        let orientation = Display::of_stream(&stream).orientation;
        let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        context.set_threading(ffmpeg::threading::Config {
            kind: ffmpeg::threading::Type::Frame,
            count: threads,
        });
        // Sources with transparency (PNG logos, ProRes 4444, for instance)
        // keep it; VP8 and VP9 keep theirs only through libvpx's decoders.
        let alpha = StreamAlpha::of(&stream);
        let decoder = match alpha {
            StreamAlpha::Side(Some(name)) => {
                let codec = ffmpeg::decoder::find_by_name(name).context("no libvpx decoder")?;
                context.decoder().open_as(codec)?.video()?
            }
            _ => context.decoder().video()?,
        };
        let transparent = alpha.present() && !alpha.lost();
        let feed = Feed::Demuxer {
            input,
            decoder,
            stream: index,
        };
        Ok(VideoReader {
            clock,
            orientation,
            frame_step,
            keyframes,
            busy: started.elapsed(),
            ..Self::with_feed(feed, transparent, threads)
        })
    }

    /// A reader of `feed` that has decoded nothing yet.
    fn with_feed(feed: Feed, transparent: bool, threads: usize) -> Self {
        VideoReader {
            feed,
            clock: Clock {
                time_base: ffmpeg::Rational::new(1, 1),
                start: 0,
            },
            transparent,
            threads,
            conversion: None,
            raw: ffmpeg::frame::Video::empty(),
            stage: ffmpeg::frame::Video::empty(),
            subsampled: ffmpeg::frame::Video::empty(),
            orientation: Orientation::default(),
            unturned: ffmpeg::frame::Video::empty(),
            current: ffmpeg::frame::Video::empty(),
            current_time: None,
            next: ffmpeg::frame::Video::empty(),
            next_time: None,
            draining: false,
            ended: false,
            window: Window::default(),
            lost: false,
            frame_step: Time(dukcut_core::time::FLICKS_PER_SECOND / 30),
            keyframes: Vec::new(),
            window_bytes: WINDOW_BYTES,
            decoded: 0,
            busy: Duration::ZERO,
            shrink: None,
            shrinker: None,
            shrunk: ffmpeg::frame::Video::empty(),
        }
    }

    /// Hands out every picture decoded from now on at `factor` of its size
    /// (each side rounded to an even number of pixels, at least 2), the
    /// pixels averaged by area: what a render at `factor` of its canvas
    /// reads, so a source keeps as many pixels per canvas pixel as it has
    /// at full size, and is not decoded large only to be shrunk while it
    /// is drawn. `factor` 1 or more keeps the source's own size.
    pub fn shrink(&mut self, factor: f64) {
        self.shrink = (factor > 0.0 && factor < 1.0).then_some(factor);
    }

    /// The time this reader has spent opening its file, seeking and
    /// decoding (converting to the working space included) since this was
    /// last called, which starts the count again.
    pub fn take_busy(&mut self) -> Duration {
        std::mem::take(&mut self.busy)
    }

    /// The frame on screen at `time` (measured from the start of the stream).
    /// Past the end of the stream this is the last frame.
    pub fn frame_at(&mut self, time: Time) -> Result<&ffmpeg::frame::Video> {
        let position = self.current_time.unwrap_or(Time::ZERO);
        if self.lost
            || time + TOLERANCE < position
            || time > position + SEEK_AHEAD
            || self.keyframe_at_or_before(time) > Some(position + SKIP_TO_KEYFRAME)
        {
            self.seek(time)?;
        }
        // Reading forwards again, the frames kept for reading backwards go.
        if !self.window.frames.is_empty() {
            self.window.frames.clear();
        }
        loop {
            if self.next_time.is_none() && !self.ended {
                self.next_time = self.decode_next()?;
                self.ended = self.next_time.is_none();
            }
            match self.next_time {
                Some(next) if next <= time + TOLERANCE || self.current_time.is_none() => {
                    std::mem::swap(&mut self.current, &mut self.next);
                    self.current_time = self.next_time.take();
                }
                _ => break,
            }
        }
        anyhow::ensure!(
            self.current_time.is_some(),
            "no video frame could be decoded at {time}"
        );
        Ok(&self.current)
    }

    /// The frame on screen at `time`, as [`frame_at`](Self::frame_at) gives
    /// it, for times that go down: the frames before `time` are decoded
    /// forward from the keyframe before them, as many as fit in 256 MB, and
    /// handed out from memory until a time before the first of them is
    /// asked for. A source with keyframes further apart than that is
    /// decoded again from its keyframe for each window.
    pub fn frame_at_backward(&mut self, time: Time) -> Result<&ffmpeg::frame::Video> {
        let index = self.backward_index(time)?;
        Ok(&self.window.frames[index].1)
    }

    /// The frame on screen at `time` and the one after it, as
    /// [`frame_at`](Self::frame_at) reads them: for times that go up.
    pub fn frames_around(&mut self, time: Time) -> Result<Around<'_>> {
        self.frame_at(time)?;
        Ok(Around {
            at: self.current_time.expect("frame_at found a frame"),
            frame: &self.current,
            // `frame_at` decodes one frame ahead to know where `current` ends.
            next: self.next_time.map(|next| (next, &self.next)),
        })
    }

    /// The frame on screen at `time` and the one after it, as
    /// [`frame_at_backward`](Self::frame_at_backward) reads them: for
    /// times that go down.
    pub fn frames_around_backward(&mut self, time: Time) -> Result<Around<'_>> {
        let index = self.backward_index(time)?;
        let (at, frame) = &self.window.frames[index];
        Ok(Around {
            at: *at,
            frame,
            next: self
                .window
                .frames
                .get(index + 1)
                .map(|(next, frame)| (*next, frame)),
        })
    }

    /// When the keyframes are, as far as the container's index tells: by
    /// their decoding times, which are never later than they are shown.
    /// Empty when the container keeps no index.
    pub fn keyframes(&self) -> &[Time] {
        &self.keyframes
    }

    /// The last keyframe at or before `time`, when the index knows one.
    fn keyframe_at_or_before(&self, time: Time) -> Option<Time> {
        let after = self.keyframes.partition_point(|&at| at <= time + TOLERANCE);
        after.checked_sub(1).map(|index| self.keyframes[index])
    }

    /// How long one frame of the source lasts, from its average frame
    /// rate; 1/30 s when the file does not say.
    pub fn frame_duration(&self) -> Time {
        self.frame_step
    }

    /// Where in the window the frame on screen at `time` is, filling the
    /// window when it is not there.
    fn backward_index(&mut self, time: Time) -> Result<usize> {
        if let Some(index) = self.window.find(time) {
            return Ok(index);
        }
        self.fill_window(time)?;
        self.window
            .find(time)
            .with_context(|| format!("no video frame could be decoded at {time}"))
    }

    /// Decodes the frames up to the one on screen at `time` into the
    /// window, as many as it holds.
    fn fill_window(&mut self, time: Time) -> Result<()> {
        let reach = time + TOLERANCE;
        let (width, height) = match &self.feed {
            Feed::Webp(frames) => frames.size(),
            Feed::Demuxer { decoder, .. } => (decoder.width(), decoder.height()),
        };
        let mut bytes = width as usize * height as usize * 3 / 2;
        if self.transparent {
            bytes += width as usize * height as usize;
        }
        let most = (self.window_bytes / bytes.max(1)).max(2);
        let mut back = Time(self.frame_step.0 * (most as i64 - 1));
        loop {
            let target = time - back;
            self.seek(target.max(Time::ZERO))?;
            self.lost = true;
            // Pictures of the last window are written over.
            let mut spare: Vec<_> = self
                .window
                .frames
                .drain(..)
                .map(|(_, frame)| frame)
                .collect();
            self.window.from_start = target <= Time::ZERO;
            self.window.after = None;
            loop {
                if let Some(frame) = spare.pop() {
                    self.next = frame;
                }
                let Some(at) = self.decode_next()? else {
                    break;
                };
                if at > reach && !self.window.frames.is_empty() {
                    // Kept too, as the frame after the last one handed
                    // out: the other side of the moments before it.
                    let picture = std::mem::replace(&mut self.next, ffmpeg::frame::Video::empty());
                    self.window.frames.push_back((at, picture));
                    self.window.after = Some(at);
                    break;
                }
                let picture = std::mem::replace(&mut self.next, ffmpeg::frame::Video::empty());
                if self.window.frames.len() == most {
                    let (_, old) = self.window.frames.pop_front().unwrap();
                    spare.push(old);
                    self.window.from_start = false;
                }
                self.window.frames.push_back((at, picture));
            }
            if self.window.from_start || self.window.find(time).is_some() {
                return Ok(());
            }
            // The keyframe found comes after `time`: look further back.
            back = Time(back.0.max(self.frame_step.0) * 2);
        }
    }

    /// Moves to the keyframe at or before `time`, for decoding from there.
    fn seek(&mut self, time: Time) -> Result<()> {
        let started = Instant::now();
        match &mut self.feed {
            // An animation is decoded from its start.
            Feed::Webp(frames) => frames.rewind(),
            Feed::Demuxer { input, decoder, .. } => {
                crate::seek(input, time)?;
                decoder.flush();
            }
        }
        self.busy += started.elapsed();
        (self.current_time, self.next_time) = (None, None);
        (self.draining, self.ended) = (false, false);
        self.lost = false;
        Ok(())
    }

    /// The next frame in display order with its time, or `None` at the end of
    /// the stream. Continues from wherever the reader is.
    pub fn next_frame(&mut self) -> Result<Option<(Time, &ffmpeg::frame::Video)>> {
        if self.next_time.is_none() && !self.ended {
            self.next_time = self.decode_next()?;
            self.ended = self.next_time.is_none();
        }
        let Some(time) = self.next_time.take() else {
            return Ok(None);
        };
        std::mem::swap(&mut self.current, &mut self.next);
        self.current_time = Some(time);
        Ok(Some((time, &self.current)))
    }

    /// Decodes one frame into `self.next` and returns its time, or `None` at
    /// the end of the stream.
    fn decode_next(&mut self) -> Result<Option<Time>> {
        let started = Instant::now();
        let decoded = self.decode_one();
        self.busy += started.elapsed();
        decoded
    }

    fn decode_one(&mut self) -> Result<Option<Time>> {
        if let Feed::Webp(frames) = &mut self.feed {
            let Some(time) = frames.next(&mut self.raw)? else {
                return Ok(None);
            };
            self.decoded += 1;
            self.convert()?;
            return Ok(Some(time));
        }
        loop {
            let Feed::Demuxer { decoder, .. } = &mut self.feed else {
                unreachable!("an animated WebP is decoded above")
            };
            match decoder.receive_frame(&mut self.raw) {
                Ok(()) => {
                    self.decoded += 1;
                    let time = self
                        .clock
                        .time(self.raw.timestamp())
                        .context("video frame has no timestamp")?;
                    self.convert()?;
                    return Ok(Some(time));
                }
                Err(ffmpeg::Error::Eof) => return Ok(None),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {}
                Err(error) => return Err(error.into()),
            }
            let Feed::Demuxer {
                input,
                decoder,
                stream: index,
            } = &mut self.feed
            else {
                unreachable!("an animated WebP is decoded above")
            };
            let index = *index;
            if self.draining {
                return Ok(None);
            }
            // Feed packets until the decoder has something to give back.
            let mut fed = false;
            for (stream, packet) in input.packets() {
                if stream.index() == index {
                    decoder.send_packet(&packet)?;
                    fed = true;
                    break;
                }
            }
            if !fed {
                decoder.send_eof()?;
                self.draining = true;
            }
        }
    }
}

/// When the keyframes of `stream` are, in order, from the index its
/// demuxer keeps (MP4 and MOV have one up front; for other formats it may
/// be empty or partial, which only means fewer seeks).
fn keyframes(stream: &ffmpeg::Stream, clock: &Clock) -> Vec<Time> {
    let pointer = unsafe { stream.as_ptr() } as *mut ffmpeg::ffi::AVStream;
    let count = unsafe { ffmpeg::ffi::avformat_index_get_entries_count(pointer) };
    let mut found: Vec<Time> = (0..count)
        .filter_map(|index| {
            let entry = unsafe { ffmpeg::ffi::avformat_index_get_entry(pointer, index).as_ref()? };
            (entry.flags() & ffmpeg::ffi::AVINDEX_KEYFRAME != 0)
                .then(|| clock.time(Some(entry.timestamp)))
                .flatten()
        })
        .collect();
    found.sort_unstable();
    found
}

/// Turns a decoded frame into the working space, in up to two steps: swscale
/// for pixel format (and RGB to Y'CbCr), then a colour conversion of our own.
struct Conversion {
    /// Format, size and colour of the frames it is for.
    source: (Pixel, u32, u32, Colour),
    scale: Option<scaling::Context>,
    step: Step,
    /// The output format.
    target: Pixel,
    /// What `scale` writes: `target`, or 4:4:4 with alpha for a picture
    /// with transparency whose chroma is then subsampled by
    /// [`alpha::subsample`] before `step`.
    scaled: Pixel,
    /// Whether the alpha of the decoded picture is copied over after a
    /// tone map, which has none.
    copy_alpha: bool,
}

enum Step {
    None,
    Fixup(Box<Fixup>),
    ToneMap(ToneMap),
}

impl Conversion {
    fn new(
        format: Pixel,
        width: u32,
        height: u32,
        colour: Colour,
        transparent: bool,
    ) -> Result<Self> {
        let target = match transparent {
            true => Pixel::YUVA420P,
            false => Pixel::YUV420P,
        };
        // Subsampled here rather than by swscale, which would let the
        // colour of transparent pixels into their neighbours.
        let subsample =
            transparent && !colour.needs_linear_light() && !matches!(format, Pixel::YUVA420P);
        let scaled = match subsample {
            true => Pixel::YUVA444P,
            false => target,
        };
        let scaler = |to: Pixel, from_matrix, from_full, to_matrix, to_full| -> Result<_> {
            if to == format {
                return Ok(None);
            }
            let mut context = scaling::Context::get(
                format,
                width,
                height,
                to,
                width,
                height,
                scaling::Flags::BILINEAR,
            )?;
            // Without this swscale makes Y'CbCr from RGB with BT.601.
            unsafe {
                ffmpeg::ffi::sws_setColorspaceDetails(
                    context.as_mut_ptr(),
                    sws_table(from_matrix),
                    from_full as i32,
                    sws_table(to_matrix),
                    to_full as i32,
                    0,
                    1 << 16,
                    1 << 16,
                );
            }
            Ok(Some(context))
        };
        let (scale, step) = if colour.is_working() {
            (
                scaler(scaled, Matrix::Bt709, false, Matrix::Bt709, false)?,
                Step::None,
            )
        } else if colour.needs_linear_light() {
            // R'G'B' pictures become BT.2020 full-range Y'CbCr for the tone map.
            let (matrix, full) = match colour.matrix {
                Matrix::Rgb => (Matrix::Bt2020, true),
                matrix => (matrix, colour.full_range),
            };
            let scale = scaler(
                ToneMap::INPUT,
                colour.matrix,
                colour.full_range,
                matrix,
                full,
            )?;
            let colour = Colour {
                matrix,
                full_range: full,
                ..colour
            };
            (scale, Step::ToneMap(ToneMap::new(colour)))
        } else if colour.matrix == Matrix::Rgb {
            (
                scaler(scaled, Matrix::Rgb, true, Matrix::Bt709, false)?,
                Step::None,
            )
        } else {
            // swscale only changes the layout, keeping matrix and range;
            // the fixup then converts both.
            let layout = match format {
                Pixel::YUVJ420P => None,
                _ => scaler(
                    scaled,
                    colour.matrix,
                    colour.full_range,
                    colour.matrix,
                    colour.full_range,
                )?,
            };
            (layout, Step::Fixup(Box::new(Fixup::new(colour))))
        };
        Ok(Conversion {
            source: (format, width, height, colour),
            scale,
            step,
            target,
            scaled,
            copy_alpha: transparent && colour.needs_linear_light(),
        })
    }
}

impl VideoReader {
    /// Converts `self.raw` into `self.next`.
    fn convert(&mut self) -> Result<()> {
        let raw = &self.raw;
        let source = (
            raw.format(),
            raw.width(),
            raw.height(),
            Colour::of(&Tags::of_frame(raw)),
        );
        if self
            .conversion
            .as_ref()
            .is_none_or(|conversion| conversion.source != source)
        {
            let (format, width, height, colour) = source;
            let transparent = self.transparent && alpha::has_alpha(format);
            self.conversion = Some(Conversion::new(format, width, height, colour, transparent)?);
        }
        let conversion = self.conversion.as_mut().unwrap();
        let (width, height) = (raw.width(), raw.height());
        if !matches!(conversion.step, Step::None) || conversion.scale.is_some() {
            // `next` may still hold a decoder's picture, which must not be written to.
            writable(&mut self.next, conversion.target, width, height);
        }
        match (&mut conversion.scale, &conversion.step) {
            (scale, step) if conversion.scaled != conversion.target => {
                let input = match scale {
                    Some(scale) => {
                        writable(&mut self.stage, conversion.scaled, width, height);
                        scale.run(&self.raw, &mut self.stage)?;
                        &self.stage
                    }
                    None => &self.raw,
                };
                match step {
                    Step::Fixup(fixup) => {
                        writable(&mut self.subsampled, conversion.target, width, height);
                        alpha::subsample(input, &mut self.subsampled);
                        fixup.run(&self.subsampled, &mut self.next);
                    }
                    _ => alpha::subsample(input, &mut self.next),
                }
            }
            (None, Step::None) => std::mem::swap(&mut self.raw, &mut self.next),
            (Some(scale), Step::None) => scale.run(&self.raw, &mut self.next)?,
            (scale, Step::Fixup(fixup)) => {
                let input = match scale {
                    Some(scale) => {
                        writable(&mut self.stage, conversion.target, width, height);
                        scale.run(&self.raw, &mut self.stage)?;
                        &self.stage
                    }
                    None => &self.raw,
                };
                fixup.run(input, &mut self.next);
            }
            (scale, Step::ToneMap(tone)) => {
                let peak = tone.peak(&self.raw);
                let input = match scale {
                    Some(scale) => {
                        writable(&mut self.stage, ToneMap::INPUT, width, height);
                        scale.run(&self.raw, &mut self.stage)?;
                        &self.stage
                    }
                    None => &self.raw,
                };
                tone.run(input, &mut self.next, peak, self.threads);
                if conversion.copy_alpha {
                    alpha::copy_alpha(&self.raw, &mut self.next);
                }
            }
        }
        if conversion.target == Pixel::YUVA420P {
            alpha::bleed(&mut self.next);
        }
        if !self.orientation.is_upright() {
            // `next` is turned into a picture of its own; the one it was
            // is written to next time, unless it is a decoder's.
            std::mem::swap(&mut self.next, &mut self.unturned);
            let (width, height) = self.orientation.shown(width, height);
            writable(&mut self.next, self.unturned.format(), width, height);
            self.orientation.apply(&self.unturned, &mut self.next);
        }
        if let Some(factor) = self.shrink {
            self.shrink_next(factor)?;
        }
        Ok(())
    }

    /// Scales `self.next` down to `factor` of its size, as
    /// [`shrink`](Self::shrink) says.
    fn shrink_next(&mut self, factor: f64) -> Result<()> {
        let from = (self.next.format(), self.next.width(), self.next.height());
        let side = |pixels: u32| {
            (((pixels as f64 * factor / 2.0).round() as u32) * 2).clamp(2, pixels.max(2))
        };
        let to = (side(from.1), side(from.2));
        if to == (from.1, from.2) {
            return Ok(());
        }
        if self
            .shrinker
            .as_ref()
            .is_none_or(|shrinker| shrinker.from != from || shrinker.to != to)
        {
            let context = scaling::Context::get(
                from.0,
                from.1,
                from.2,
                from.0,
                to.0,
                to.1,
                scaling::Flags::AREA,
            )?;
            self.shrinker = Some(Shrinker { from, to, context });
        }
        let shrinker = self.shrinker.as_mut().expect("made above");
        writable(&mut self.shrunk, from.0, to.0, to.1);
        shrinker.context.run(&self.next, &mut self.shrunk)?;
        self.shrunk.set_pts(self.next.pts());
        std::mem::swap(&mut self.next, &mut self.shrunk);
        Ok(())
    }
}

/// Makes `frame` a picture of its own with the given format and size.
fn writable(frame: &mut ffmpeg::frame::Video, format: Pixel, width: u32, height: u32) {
    let fits = unsafe { !frame.is_empty() }
        && frame.format() == format
        && frame.width() == width
        && frame.height() == height
        && unsafe { ffmpeg::ffi::av_frame_is_writable(frame.as_mut_ptr()) } > 0;
    if !fits {
        *frame = ffmpeg::frame::Video::new(format, width, height);
    }
}

/// The opacity plane of a decoded frame and its stride, if it has one.
pub fn alpha_plane(frame: &ffmpeg::frame::Video) -> Option<(&[u8], usize)> {
    (frame.format() == Pixel::YUVA420P).then(|| (frame.data(3), frame.stride(3)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EncodeOptions, Writer};
    use dukcut_core::FrameRate;

    /// Frame `n` of the test sources: its luma and its chroma.
    fn marks(n: u32) -> (u8, u8) {
        ((20 + 3 * (n % 60)) as u8, (40 + 12 * (n / 60)) as u8)
    }

    fn identify(picture: &ffmpeg::frame::Video) -> u32 {
        let y = picture.data(0)[8 * picture.stride(0) + 8] as f64;
        let u = picture.data(1)[4 * picture.stride(1) + 4] as f64;
        ((u - 40.0) / 12.0).round() as u32 * 60 + ((y - 20.0) / 3.0).round() as u32
    }

    #[test]
    fn reads_backwards_window_by_window_from_anywhere() {
        let fps = FrameRate::new(30, 1);
        for interval in [1, 4, 25, 1000] {
            let path = std::env::temp_dir().join(format!("dukcut-backwards-{interval}.mp4"));
            let options = EncodeOptions {
                preset: Some("ultrafast".into()),
                crf: Some(4),
                keyframe_interval: Some(interval),
                ..Default::default()
            };
            let mut writer = Writer::create(&path, 64, 64, fps, None, &options).unwrap();
            for n in 0..150 {
                writer
                    .write_video(|[y, u, v], _| {
                        let (luma, chroma) = marks(n);
                        y.fill(luma);
                        u.fill(chroma);
                        v.fill(128);
                        Ok(())
                    })
                    .unwrap();
            }
            writer.finish().unwrap();

            let mut reader = VideoReader::open(&path).unwrap();
            // Seven frames at a time, so long groups of pictures are
            // decoded again for each window.
            reader.window_bytes = 64 * 64 * 3 / 2 * 7;
            for start in [149u32, 77, 3] {
                for n in (0..=start).rev() {
                    // Anywhere within the frame's time shows it.
                    let within = fps.frame_time(n as i64) + Time(fps.frame_time(1).0 / 3);
                    let shown = identify(reader.frame_at_backward(within).unwrap());
                    assert_eq!(shown, n, "every {interval}: frame {n}, from {start}");
                }
                // Past either end: the first and the last frame.
                let before = reader.frame_at_backward(Time(-1_000_000)).unwrap();
                assert_eq!(identify(before), 0);
                let after = reader.frame_at_backward(fps.frame_time(400)).unwrap();
                assert_eq!(identify(after), 149);
                // Seven, and the one after them.
                assert!(reader.window.frames.len() <= 8);
                // Forward reading still works after reading backwards.
                let forward = reader.frame_at(fps.frame_time(start as i64)).unwrap();
                assert_eq!(identify(forward), start, "every {interval}");
            }
            assert!(
                reader.window.frames.is_empty(),
                "reading forwards frees them"
            );
        }
    }

    #[test]
    fn a_forward_read_past_a_keyframe_starts_from_it() {
        let fps = FrameRate::new(30, 1);
        let path = std::env::temp_dir().join("dukcut-skip-to-keyframe.mp4");
        let options = EncodeOptions {
            preset: Some("ultrafast".into()),
            crf: Some(4),
            keyframe_interval: Some(30),
            ..Default::default()
        };
        let mut writer = Writer::create(&path, 64, 64, fps, None, &options).unwrap();
        for n in 0..150 {
            writer
                .write_video(|[y, u, v], _| {
                    let (luma, chroma) = marks(n);
                    y.fill(luma);
                    u.fill(chroma);
                    v.fill(128);
                    Ok(())
                })
                .unwrap();
        }
        writer.finish().unwrap();

        let mut reader = VideoReader::open(&path).unwrap();
        assert_eq!(reader.keyframes.len(), 5, "{:?}", reader.keyframes);
        assert_eq!(identify(reader.frame_at(fps.frame_time(5)).unwrap()), 5);
        let before = reader.decoded;
        // Under three seconds on, which is decoded forward unless a
        // keyframe (at frame 60) is nearer.
        assert_eq!(identify(reader.frame_at(fps.frame_time(88)).unwrap()), 88);
        let decoded = reader.decoded - before;
        assert!(decoded <= 40, "{decoded} frames decoded");
        // One frame after the other, nothing is skipped.
        for n in 89..=95 {
            assert_eq!(
                identify(reader.frame_at(fps.frame_time(n)).unwrap()),
                n as u32
            );
        }
    }

    #[test]
    fn frames_around_a_moment_are_the_same_read_forwards_or_backwards() {
        let fps = FrameRate::new(30, 1);
        let path = std::env::temp_dir().join("dukcut-around.mp4");
        let options = EncodeOptions {
            preset: Some("ultrafast".into()),
            crf: Some(4),
            keyframe_interval: Some(10),
            ..Default::default()
        };
        let mut writer = Writer::create(&path, 64, 64, fps, None, &options).unwrap();
        for n in 0..40 {
            writer
                .write_video(|[y, u, v], _| {
                    let (luma, chroma) = marks(n);
                    y.fill(luma);
                    u.fill(chroma);
                    v.fill(128);
                    Ok(())
                })
                .unwrap();
        }
        writer.finish().unwrap();

        let mut reader = VideoReader::open(&path).unwrap();
        reader.window_bytes = 64 * 64 * 3 / 2 * 7;
        assert_eq!(reader.frame_duration(), fps.frame_time(1));
        let third = Time(fps.frame_time(1).0 / 3);
        let seen = |around: Around<'_>| {
            (
                around.at,
                identify(around.frame),
                around.next.map(|(at, frame)| (at, identify(frame))),
            )
        };
        let expected = |n: u32| {
            let next = (n < 39).then(|| (fps.frame_time(n as i64 + 1), n + 1));
            (fps.frame_time(n as i64), n, next)
        };
        let forward: Vec<_> = (0..40)
            .map(|n| seen(reader.frames_around(fps.frame_time(n) + third).unwrap()))
            .collect();
        let mut backward: Vec<_> = (0..40)
            .rev()
            .map(|n| {
                seen(
                    reader
                        .frames_around_backward(fps.frame_time(n) + third)
                        .unwrap(),
                )
            })
            .collect();
        backward.reverse();
        let want: Vec<_> = (0..40).map(expected).collect();
        assert_eq!(forward, want);
        assert_eq!(backward, want);
        // On a frame exactly, that frame, with the next one after it.
        assert_eq!(
            seen(reader.frames_around(fps.frame_time(12)).unwrap()),
            expected(12)
        );
    }
}
