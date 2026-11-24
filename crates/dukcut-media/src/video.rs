use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::Time;
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling;
use ffmpeg_next as ffmpeg;

use crate::Clock;
use crate::color::{Colour, Fixup, Matrix, Tags, ToneMap, sws_table};

/// Decoding forward this far is cheaper than seeking to a keyframe.
const SEEK_AHEAD: Time = Time(3 * dukcut_core::time::FLICKS_PER_SECOND);
/// Absorbs timestamp rounding when comparing frame times (about 1.4 µs).
const TOLERANCE: Time = Time(1000);

/// Random-access video decoding: the frame shown at any given time, as 8-bit
/// YUV 4:2:0 (with an alpha plane when the source has transparency) in the
/// working colour space: BT.709, limited range, SDR (see [`crate::color`]).
/// Asking for increasing times decodes sequentially.
pub struct VideoReader {
    input: ffmpeg::format::context::Input,
    decoder: ffmpeg::decoder::Video,
    stream: usize,
    clock: Clock,
    transparent: bool,
    /// Threads for tone mapping.
    threads: usize,
    /// How decoded frames are converted; rebuilt when their format changes.
    conversion: Option<Conversion>,
    raw: ffmpeg::frame::Video,
    /// Between the two steps of a conversion.
    stage: ffmpeg::frame::Video,
    /// The frame at `current_time`, valid once that is set.
    current: ffmpeg::frame::Video,
    current_time: Option<Time>,
    /// The frame after `current`, decoded ahead to know when `current` ends.
    next: ffmpeg::frame::Video,
    next_time: Option<Time>,
    draining: bool,
    ended: bool,
}

impl VideoReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_threads(path, 0)
    }

    /// Like [`open`](Self::open), limiting the decoder to `threads` threads
    /// (0 lets it use every core). Lower counts suit many readers at once.
    pub fn open_with_threads(path: impl AsRef<Path>, threads: usize) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let input = ffmpeg::format::input(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .with_context(|| format!("{} has no video stream", path.display()))?;
        let index = stream.index();
        let clock = Clock::of(&stream);

        let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        context.set_threading(ffmpeg::threading::Config {
            kind: ffmpeg::threading::Type::Frame,
            count: threads,
        });
        let decoder = context.decoder().video()?;
        // Sources with transparency (PNG logos, for instance) keep it.
        let transparent = decoder
            .format()
            .descriptor()
            .is_some_and(|format| matches!(format.nb_components(), 2 | 4));
        let threads = match threads {
            0 => std::thread::available_parallelism().map_or(1, |n| n.get()),
            n => n,
        };

        Ok(VideoReader {
            input,
            decoder,
            stream: index,
            clock,
            transparent,
            threads,
            conversion: None,
            raw: ffmpeg::frame::Video::empty(),
            stage: ffmpeg::frame::Video::empty(),
            current: ffmpeg::frame::Video::empty(),
            current_time: None,
            next: ffmpeg::frame::Video::empty(),
            next_time: None,
            draining: false,
            ended: false,
        })
    }

    /// The frame on screen at `time` (measured from the start of the stream).
    /// Past the end of the stream this is the last frame.
    pub fn frame_at(&mut self, time: Time) -> Result<&ffmpeg::frame::Video> {
        let position = self.current_time.unwrap_or(Time::ZERO);
        if time + TOLERANCE < position || time > position + SEEK_AHEAD {
            crate::seek(&mut self.input, time)?;
            self.decoder.flush();
            (self.current_time, self.next_time) = (None, None);
            (self.draining, self.ended) = (false, false);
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
        loop {
            match self.decoder.receive_frame(&mut self.raw) {
                Ok(()) => {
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
            if self.draining {
                return Ok(None);
            }
            // Feed packets until the decoder has something to give back.
            let mut fed = false;
            for (stream, packet) in self.input.packets() {
                if stream.index() == self.stream {
                    self.decoder.send_packet(&packet)?;
                    fed = true;
                    break;
                }
            }
            if !fed {
                self.decoder.send_eof()?;
                self.draining = true;
            }
        }
    }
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
        let target = match transparent && !colour.needs_linear_light() {
            true => Pixel::YUVA420P,
            false => Pixel::YUV420P,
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
                scaler(target, Matrix::Bt709, false, Matrix::Bt709, false)?,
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
                scaler(target, Matrix::Rgb, true, Matrix::Bt709, false)?,
                Step::None,
            )
        } else {
            // swscale only changes the layout, keeping matrix and range;
            // the fixup then converts both.
            let layout = match format {
                Pixel::YUVJ420P => None,
                _ => scaler(
                    target,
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
            self.conversion = Some(Conversion::new(
                format,
                width,
                height,
                colour,
                self.transparent,
            )?);
        }
        let conversion = self.conversion.as_mut().unwrap();
        let (width, height) = (raw.width(), raw.height());
        if !matches!(conversion.step, Step::None) || conversion.scale.is_some() {
            // `next` may still hold a decoder's picture, which must not be written to.
            writable(&mut self.next, conversion.target, width, height);
        }
        match (&mut conversion.scale, &conversion.step) {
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
            }
        }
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
