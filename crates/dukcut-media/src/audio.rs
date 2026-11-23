use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::Time;
use ffmpeg::format::Sample;
use ffmpeg::format::sample::Type as SampleType;
use ffmpeg::software::resampling;
use ffmpeg::{ChannelLayout, frame};
use ffmpeg_next as ffmpeg;

use crate::Clock;

const CHANNELS: usize = 2;

/// Sequential audio decoding from a chosen start time, as interleaved stereo
/// `f32` at a chosen sample rate.
pub struct AudioReader {
    input: ffmpeg::format::context::Input,
    decoder: ffmpeg::decoder::Audio,
    stream: usize,
    clock: Clock,
    rate: u32,
    start: Time,
    resampler: Option<resampling::Context>,
    /// Decoded samples not yet handed out.
    ready: Vec<f32>,
    /// Sample frames still to drop so that output begins exactly at `start`.
    /// Unknown until the first frame is decoded.
    skip: Option<usize>,
    ended: bool,
}

impl AudioReader {
    /// Opens `path` positioned at `start`, producing audio at `rate` Hz.
    pub fn open(path: impl AsRef<Path>, rate: u32, start: Time) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let mut input = ffmpeg::format::input(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .with_context(|| format!("{} has no audio stream", path.display()))?;
        let index = stream.index();
        let clock = Clock::of(&stream);
        let decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())?
            .decoder()
            .audio()?;
        if start > Time::ZERO {
            crate::seek(&mut input, start)?;
        }
        Ok(AudioReader {
            input,
            decoder,
            stream: index,
            clock,
            rate,
            start,
            resampler: None,
            ready: Vec::new(),
            skip: None,
            ended: false,
        })
    }

    /// Fills `out` (interleaved stereo) with the next samples and returns how
    /// many sample frames were written; fewer than requested means the stream
    /// ended.
    pub fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        while self.ready.len() < out.len() && !self.ended {
            self.decode_more()?;
        }
        let count = self.ready.len().min(out.len());
        out[..count].copy_from_slice(&self.ready[..count]);
        self.ready.drain(..count);
        Ok(count / CHANNELS)
    }

    fn decode_more(&mut self) -> Result<()> {
        let mut decoded = frame::Audio::empty();
        loop {
            match self.decoder.receive_frame(&mut decoded) {
                Ok(()) => return self.push(&decoded),
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {}
                Err(error) => return Err(error.into()),
            }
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
            }
        }
        self.ended = true;
        // The resampler holds back a few samples; collect them.
        if let Some(resampler) = &mut self.resampler {
            let mut tail = frame::Audio::empty();
            if resampler.flush(&mut tail).is_ok() {
                self.append(&tail);
            }
        }
        Ok(())
    }

    fn push(&mut self, decoded: &frame::Audio) -> Result<()> {
        if self.skip.is_none() {
            // Seeking lands on a packet boundary before `start`; a stream may
            // also begin after it. Trim or pad so output starts on time.
            let first = self.clock.time(decoded.timestamp()).unwrap_or(self.start);
            let offset = self.start.sample_index(self.rate) - first.sample_index(self.rate);
            if offset < 0 {
                self.ready
                    .resize(offset.unsigned_abs() as usize * CHANNELS, 0.0);
            }
            self.skip = Some(offset.max(0) as usize);
        }
        if self.resampler.is_none() {
            let layout = match decoded.channel_layout() {
                layout if layout.is_empty() => ChannelLayout::default(decoded.channels() as i32),
                layout => layout,
            };
            self.resampler = Some(resampling::Context::get(
                decoded.format(),
                layout,
                decoded.rate(),
                Sample::F32(SampleType::Packed),
                ChannelLayout::STEREO,
                self.rate,
            )?);
        }
        let mut converted = frame::Audio::empty();
        self.resampler
            .as_mut()
            .unwrap()
            .run(decoded, &mut converted)?;
        self.append(&converted);
        Ok(())
    }

    fn append(&mut self, converted: &frame::Audio) {
        let frames = converted.samples();
        if frames == 0 {
            return;
        }
        let skip = self.skip.unwrap_or(0).min(frames);
        self.skip = Some(self.skip.unwrap_or(0) - skip);
        let bytes = &converted.data(0)[skip * CHANNELS * 4..frames * CHANNELS * 4];
        self.ready.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_ne_bytes(*b)),
        );
    }
}
