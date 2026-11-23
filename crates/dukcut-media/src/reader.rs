use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::{FrameRate, Time};
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling;
use ffmpeg_next as ffmpeg;

#[derive(Clone, Copy, Debug)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    /// Container-reported duration, if known.
    pub duration: Option<Time>,
}

/// Sequentially decodes the best video stream of a file as YUV 4:2:0 frames.
pub struct VideoReader {
    input: ffmpeg::format::context::Input,
    decoder: ffmpeg::decoder::Video,
    stream: usize,
    info: VideoInfo,
    /// Present only when the source is not already 8-bit YUV 4:2:0.
    converter: Option<scaling::Context>,
    decoded: ffmpeg::frame::Video,
    draining: bool,
}

impl VideoReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let input = ffmpeg::format::input(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .with_context(|| format!("{} has no video stream", path.display()))?;
        let index = stream.index();

        let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        context.set_threading(ffmpeg::threading::Config {
            kind: ffmpeg::threading::Type::Frame,
            count: 0,
        });
        let decoder = context.decoder().video()?;

        let rate = match stream.avg_frame_rate() {
            r if r.numerator() > 0 && r.denominator() > 0 => r,
            _ => stream.rate(),
        };
        anyhow::ensure!(
            rate.numerator() > 0 && rate.denominator() > 0,
            "{} has no usable frame rate",
            path.display()
        );
        let duration = (input.duration() > 0)
            .then(|| Time::from_timebase(input.duration(), 1, ffmpeg::ffi::AV_TIME_BASE));
        let info = VideoInfo {
            width: decoder.width(),
            height: decoder.height(),
            frame_rate: FrameRate::new(rate.numerator() as u32, rate.denominator() as u32),
            duration,
        };
        let converter = (decoder.format() != Pixel::YUV420P)
            .then(|| {
                scaling::Context::get(
                    decoder.format(),
                    info.width,
                    info.height,
                    Pixel::YUV420P,
                    info.width,
                    info.height,
                    scaling::Flags::BILINEAR,
                )
            })
            .transpose()?;

        Ok(VideoReader {
            input,
            decoder,
            stream: index,
            info,
            converter,
            decoded: ffmpeg::frame::Video::empty(),
            draining: false,
        })
    }

    pub fn info(&self) -> VideoInfo {
        self.info
    }

    /// Decodes the next frame into `frame`. Returns `false` at end of stream.
    pub fn read(&mut self, frame: &mut ffmpeg::frame::Video) -> Result<bool> {
        loop {
            let target = if self.converter.is_some() {
                &mut self.decoded
            } else {
                &mut *frame
            };
            match self.decoder.receive_frame(target) {
                Ok(()) => {
                    if let Some(converter) = &mut self.converter {
                        converter.run(&self.decoded, frame)?;
                    }
                    return Ok(true);
                }
                Err(ffmpeg::Error::Eof) => return Ok(false),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {}
                Err(error) => return Err(error.into()),
            }
            if self.draining {
                return Ok(false);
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
