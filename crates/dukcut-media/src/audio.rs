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
                Ok(()) => return self.push(&mut decoded),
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

    fn push(&mut self, decoded: &mut frame::Audio) -> Result<()> {
        // Some files (WAV without a channel mask, for one) leave the layout
        // unset; the resampler then refuses frames that do not match the
        // layout it was given, so name the usual one for the channel count.
        if decoded.channel_layout().is_empty() {
            decoded.set_channel_layout(ChannelLayout::default(decoded.channels() as i32));
        }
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
            self.resampler = Some(resampling::Context::get(
                decoded.format(),
                decoded.channel_layout(),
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

/// Samples decoded at a time when reading backwards: about 1.4 s at 48 kHz.
const CHUNK: i64 = 1 << 16;
/// Decoded before each chunk and dropped, so that a codec that needs to
/// warm up after a seek has done so by the chunk's first sample.
const PREROLL: i64 = 4096;

/// Audio read backwards, as interleaved stereo `f32` at a chosen sample
/// rate: each sample handed out is the one before the last.
///
/// The source is decoded forward in chunks that always start at the same
/// samples, `CHUNK` long, and only one is held at a time; so what comes out
/// is the same sample for sample wherever reading starts. Before the
/// source's first sample and past its end it is silent.
pub struct ReverseAudioReader {
    path: std::path::PathBuf,
    rate: u32,
    /// The next sample handed out is the one before this index.
    position: i64,
    /// The chunk held, by index, and its samples.
    chunk: Option<(i64, Vec<f32>)>,
}

impl ReverseAudioReader {
    /// Reads `path` at `rate` Hz backwards from the sample before index
    /// `before` (at `rate`, from the start of the stream).
    pub fn open(path: impl AsRef<Path>, rate: u32, before: i64) -> Result<Self> {
        let path = path.as_ref();
        // Fails now, rather than at the first read, for a file without sound.
        AudioReader::open(path, rate, Time::ZERO)?;
        Ok(ReverseAudioReader {
            path: path.to_path_buf(),
            rate,
            position: before,
            chunk: None,
        })
    }

    /// Fills `out` (interleaved stereo) with the samples before the last
    /// ones handed out, latest first.
    pub fn read(&mut self, out: &mut [f32]) -> Result<()> {
        for pair in out.as_chunks_mut::<2>().0 {
            self.position -= 1;
            let index = self.position;
            if index < 0 {
                *pair = [0.0; 2];
                continue;
            }
            let chunk = index.div_euclid(CHUNK);
            if self.chunk.as_ref().is_none_or(|(held, _)| *held != chunk) {
                self.chunk = Some((chunk, self.decode(chunk)?));
            }
            let samples = &self.chunk.as_ref().unwrap().1;
            let at = (index - chunk * CHUNK) as usize * CHANNELS;
            *pair = match samples.get(at..at + CHANNELS) {
                Some(&[left, right]) => [left, right],
                // Past the end of the source.
                _ => [0.0; 2],
            };
        }
        Ok(())
    }

    /// The samples of chunk `chunk`, fewer at the end of the source.
    fn decode(&self, chunk: i64) -> Result<Vec<f32>> {
        let first = chunk * CHUNK - PREROLL;
        // The exact time of sample `first`, so the reader starts on it.
        let rate = self.rate as i128;
        let start = Time(
            (first as i128 * dukcut_core::time::FLICKS_PER_SECOND as i128 + rate - 1)
                .div_euclid(rate) as i64,
        );
        let mut reader = AudioReader::open(&self.path, self.rate, start)?;
        let mut samples = vec![0.0; (PREROLL + CHUNK) as usize * CHANNELS];
        let read = reader.read(&mut samples)?;
        samples.truncate(read * CHANNELS);
        samples.drain(..(PREROLL as usize * CHANNELS).min(samples.len()));
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain 16-bit PCM WAV file: its header names no channel layout.
    fn plain_wav(path: &Path, rate: u32, samples: &[[i16; 2]]) {
        let data = samples.len() as u32 * 4;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&2u16.to_le_bytes()); // channels
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        for [left, right] in samples {
            bytes.extend_from_slice(&left.to_le_bytes());
            bytes.extend_from_slice(&right.to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn reads_a_wav_file_that_names_no_channel_layout() {
        let path = std::env::temp_dir().join("dukcut-plain.wav");
        let samples: Vec<[i16; 2]> = (0..4800)
            .map(|i| [if i % 2 == 0 { 8192 } else { -8192 }, 0])
            .collect();
        plain_wav(&path, 48_000, &samples);
        let mut reader = AudioReader::open(&path, 48_000, Time::ZERO).unwrap();
        let mut out = vec![0f32; 4800 * CHANNELS];
        let read = reader.read(&mut out).unwrap();
        assert_eq!(read, 4800);
        // Left keeps its square wave at a quarter of full scale; right is silent.
        assert!(
            (out[2000] - 0.25).abs() < 0.01 || (out[2000] + 0.25).abs() < 0.01,
            "{}",
            out[2000]
        );
        assert!(out[2001].abs() < 1e-3);
    }

    #[test]
    fn reads_backwards_the_same_wherever_it_starts() {
        let path = std::env::temp_dir().join("dukcut-reverse.wav");
        let value = |i: usize| ((i * 7) % 20_000) as i16 - 10_000;
        let samples: Vec<[i16; 2]> = (0..200_000).map(|i| [value(i), -value(i)]).collect();
        plain_wav(&path, 48_000, &samples);
        let expected = |index: i64| match index {
            0..200_000 => value(index as usize) as f32 / 32768.0,
            _ => 0.0,
        };
        for before in [150_000i64, 65_537, 200_100, 10] {
            let mut reader = ReverseAudioReader::open(&path, 48_000, before).unwrap();
            let mut out = vec![0f32; (before as usize + 50) * CHANNELS];
            // In uneven blocks, across chunk edges.
            for block in out.chunks_mut(2 * 777) {
                reader.read(block).unwrap();
            }
            for (k, pair) in out.chunks(2).enumerate() {
                let index = before - 1 - k as i64;
                let wanted = if index < 0 { 0.0 } else { expected(index) };
                assert!(
                    (pair[0] - wanted).abs() < 1e-6 && (pair[1] + wanted).abs() < 1e-6,
                    "from {before}, sample {index}: {pair:?}, wanted {wanted}"
                );
            }
        }
    }
}
