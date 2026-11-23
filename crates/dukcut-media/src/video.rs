use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::Time;
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling;
use ffmpeg_next as ffmpeg;

use crate::Clock;

/// Decoding forward this far is cheaper than seeking to a keyframe.
const SEEK_AHEAD: Time = Time(3 * dukcut_core::time::FLICKS_PER_SECOND);
/// Absorbs timestamp rounding when comparing frame times (about 1.4 µs).
const TOLERANCE: Time = Time(1000);

/// Random-access video decoding: the frame shown at any given time, as 8-bit
/// YUV 4:2:0 (with an alpha plane when the source has transparency). Asking
/// for increasing times decodes sequentially.
pub struct VideoReader {
    input: ffmpeg::format::context::Input,
    decoder: ffmpeg::decoder::Video,
    stream: usize,
    clock: Clock,
    /// Present only when the source is not already in the output format.
    converter: Option<scaling::Context>,
    raw: ffmpeg::frame::Video,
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
        let target = if transparent {
            Pixel::YUVA420P
        } else {
            Pixel::YUV420P
        };
        let converter = (decoder.format() != target)
            .then(|| {
                scaling::Context::get(
                    decoder.format(),
                    decoder.width(),
                    decoder.height(),
                    target,
                    decoder.width(),
                    decoder.height(),
                    scaling::Flags::BILINEAR,
                )
            })
            .transpose()?;

        Ok(VideoReader {
            input,
            decoder,
            stream: index,
            clock,
            converter,
            raw: ffmpeg::frame::Video::empty(),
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
            let target = if self.converter.is_some() {
                &mut self.raw
            } else {
                &mut self.next
            };
            match self.decoder.receive_frame(target) {
                Ok(()) => {
                    let time = self
                        .clock
                        .time(target.timestamp())
                        .context("video frame has no timestamp")?;
                    if let Some(converter) = &mut self.converter {
                        converter.run(&self.raw, &mut self.next)?;
                    }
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

/// The opacity plane of a decoded frame and its stride, if it has one.
pub fn alpha_plane(frame: &ffmpeg::frame::Video) -> Option<(&[u8], usize)> {
    (frame.format() == Pixel::YUVA420P).then(|| (frame.data(3), frame.stride(3)))
}
