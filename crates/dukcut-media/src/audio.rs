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

/// Which sound of a file a reader plays: one of its audio streams, and
/// some of that stream's channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Tap {
    /// The audio stream, by its number among the file's audio streams
    /// from 1; the one FFmpeg picks as the main one when `None`.
    pub stream: Option<u32>,
    /// Channels of the stream, from 0, played on the left and on the
    /// right (the same one twice plays it on both sides); all of them,
    /// mixed to stereo by FFmpeg's resampler, when `None`.
    pub pick: Option<[usize; 2]>,
}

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
    /// The channels played, see [`Tap::pick`].
    pick: Option<[usize; 2]>,
    /// Sample frames still to drop so that output begins exactly at `start`.
    /// Unknown until the first frame is decoded.
    skip: Option<usize>,
    /// Decoded sample frames (at the source's rate) still to drop before
    /// the resampler: see [`Alignment`].
    drop: usize,
    ended: bool,
}

/// Where resampling starts, when the source's rate is not the one asked.
///
/// The resampler's first output sample is at the time of its first input
/// sample, and later ones follow at the output rate. To land each on the
/// output's own grid (sample `n` at `n / rate` seconds into the source,
/// wherever reading began), resampling starts on an input sample that is
/// also on that grid: a multiple of `period`. And it starts at least
/// `warm_up` input samples before `start`, so that the filter has the same
/// history there as when the source is read from its beginning: a reader
/// opened later then gives the very same samples.
struct Alignment {
    period: i64,
    warm_up: i64,
}

impl Alignment {
    fn of(source: u32, rate: u32) -> Alignment {
        let gcd = |mut a: u32, mut b: u32| {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        // libswresample's default filter reaches 16 taps either side, at
        // the lower of the two rates; with room to spare.
        let ratio = source.div_ceil(rate) as i64;
        Alignment {
            period: (source / gcd(source, rate)) as i64,
            warm_up: 64 * ratio + 64,
        }
    }

    /// How far before `start` to seek, in input samples.
    fn margin(&self) -> i64 {
        self.period + self.warm_up
    }
}

impl AudioReader {
    /// Opens `path` positioned at `start`, producing audio at `rate` Hz.
    pub fn open(path: impl AsRef<Path>, rate: u32, start: Time) -> Result<Self> {
        AudioReader::tapped(path, Tap::default(), rate, start)
    }

    /// [`AudioReader::open`] on the stream and channels `tap` names.
    pub fn tapped(path: impl AsRef<Path>, tap: Tap, rate: u32, start: Time) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let mut input = ffmpeg::format::input(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let stream = match tap.stream {
            None => input.streams().best(ffmpeg::media::Type::Audio),
            Some(number) => input
                .streams()
                .filter(|stream| stream.parameters().medium() == ffmpeg::media::Type::Audio)
                .nth((number as usize).saturating_sub(1)),
        }
        .with_context(|| match tap.stream {
            None => format!("{} has no audio stream", path.display()),
            Some(number) => format!("{} has no audio stream {number}", path.display()),
        })?;
        let index = stream.index();
        let clock = Clock::of(&stream);
        let decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())?
            .decoder()
            .audio()?;
        let source = decoder.rate();
        // Earlier, when resampling, so that it can start on an aligned sample.
        let margin = match source != rate && source > 0 {
            true => {
                let samples = Alignment::of(source, rate).margin();
                let flicks = samples * dukcut_core::time::FLICKS_PER_SECOND;
                Time((flicks + source as i64 - 1) / source as i64)
            }
            false => Time::ZERO,
        };
        if start > margin {
            crate::seek(&mut input, Time(start.0 - margin.0))?;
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
            pick: tap.pick,
            skip: None,
            drop: 0,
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
        // The resampler holds back the last samples (its filter's reach);
        // collect them until it has none left.
        while let Some(resampler) = &mut self.resampler {
            let mut tail = output_frame(resampler, 0);
            resampler.flush(&mut tail)?;
            if tail.samples() == 0 {
                break;
            }
            self.append(&tail);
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
            let source = decoded.rate();
            let begin = if source == self.rate {
                first.sample_index(self.rate)
            } else {
                // Resampling starts on the aligned input sample `from`.
                let align = Alignment::of(source, self.rate);
                let at = first.sample_index(source);
                let wanted = self.start.sample_index(source) - align.warm_up;
                let mut from = wanted.div_euclid(align.period) * align.period;
                if from < at {
                    // Reading from the beginning, or a stream that begins
                    // late: the first aligned sample there is.
                    from = (at + align.period - 1).div_euclid(align.period) * align.period;
                }
                self.drop = (from - at) as usize;
                // Exact, as `from` is a multiple of `period`.
                from * self.rate as i64 / source as i64
            };
            let offset = self.start.sample_index(self.rate) - begin;
            if offset < 0 {
                self.ready
                    .resize(offset.unsigned_abs() as usize * CHANNELS, 0.0);
            }
            self.skip = Some(offset.max(0) as usize);
        }
        if self.drop > 0 {
            let dropped = self.drop.min(decoded.samples());
            self.drop -= dropped;
            if dropped == decoded.samples() {
                return Ok(());
            }
            *decoded = after(decoded, dropped);
        }
        if let Some(pick) = self.pick {
            *decoded = picked(decoded, pick)?;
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
        let resampler = self.resampler.as_mut().unwrap();
        let mut converted = output_frame(resampler, decoded.samples());
        resampler.run(decoded, &mut converted)?;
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

/// Channels `pick` of `frame`, as a stereo frame of the same sample format:
/// the first on the left, the second on the right.
fn picked(frame: &frame::Audio, pick: [usize; 2]) -> Result<frame::Audio> {
    let channels = frame.channels() as usize;
    let highest = pick[0].max(pick[1]);
    anyhow::ensure!(
        highest < channels,
        "the sound has {channels} channels, so no channel {}",
        highest + 1
    );
    let format = frame.format();
    let width = format.bytes();
    let samples = frame.samples();
    let mut out = frame::Audio::new(format, samples, ChannelLayout::STEREO);
    out.set_rate(frame.rate());
    out.set_pts(frame.pts());
    // SAFETY: a decoded frame holds `samples` samples of each channel, in
    // one plane per channel (all of them in `extended_data`, which goes
    // past the eight of `data`) or interleaved in the first.
    let plane = |index: usize, length: usize| unsafe {
        std::slice::from_raw_parts(*(*frame.as_ptr()).extended_data.add(index), length)
    };
    if frame.is_planar() {
        for (side, &channel) in pick.iter().enumerate() {
            let length = samples * width;
            out.data_mut(side)[..length].copy_from_slice(plane(channel, length));
        }
    } else {
        let source = plane(0, samples * channels * width);
        let target = out.data_mut(0);
        for n in 0..samples {
            for (side, &channel) in pick.iter().enumerate() {
                let from = (n * channels + channel) * width;
                let to = (n * CHANNELS + side) * width;
                target[to..to + width].copy_from_slice(&source[from..from + width]);
            }
        }
    }
    Ok(out)
}

/// The sample frames of `frame` from `from` on.
fn after(frame: &frame::Audio, from: usize) -> frame::Audio {
    let format = frame.format();
    let mut rest = frame::Audio::new(format, frame.samples() - from, frame.channel_layout());
    rest.set_rate(frame.rate());
    rest.set_pts(frame.pts());
    let width = match frame.is_packed() {
        true => format.bytes() * frame.channels() as usize,
        false => format.bytes(),
    };
    let length = (frame.samples() - from) * width;
    for plane in 0..frame.planes() {
        let source = &frame.data(plane)[from * width..from * width + length];
        rest.data_mut(plane)[..length].copy_from_slice(source);
    }
    rest
}

/// An output frame with room for everything `resampler` can give for
/// `input` more sample frames, on top of what it holds already.
///
/// `resampling::Context::run` would otherwise size it to the input: when
/// raising the rate, each call then hands out fewer samples than it could
/// and keeps the rest of the input queued inside, so that a growing part of
/// the sound only came out at the end, if at all. Draining with a null
/// input instead would mean the end of the stream to libswresample.
fn output_frame(resampler: &mut resampling::Context, input: usize) -> frame::Audio {
    // SAFETY: the context is valid for as long as `resampler` lives.
    let room = unsafe { ffmpeg::ffi::swr_get_out_samples(resampler.as_mut_ptr(), input as i32) };
    let output = *resampler.output();
    // Never too small to make progress: at the end of the stream the
    // estimate may leave out the filter's padding, and whatever does not
    // fit comes out at the next flush.
    let mut frame = frame::Audio::new(
        output.format,
        (room.max(0) as usize).max(1024),
        output.channel_layout,
    );
    frame.set_rate(output.rate);
    frame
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
    tap: Tap,
    rate: u32,
    /// The next sample handed out is the one before this index.
    position: i64,
    /// The chunk held, by index, and its samples.
    chunk: Option<(i64, Vec<f32>)>,
}

impl ReverseAudioReader {
    /// Reads `path` (the sound `tap` names) at `rate` Hz backwards from the sample before index
    /// `before` (at `rate`, from the start of the stream).
    pub fn open(path: impl AsRef<Path>, tap: Tap, rate: u32, before: i64) -> Result<Self> {
        let path = path.as_ref();
        // Fails now, rather than at the first read, for a file without sound.
        AudioReader::tapped(path, tap, rate, Time::ZERO)?;
        Ok(ReverseAudioReader {
            path: path.to_path_buf(),
            tap,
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
        let mut reader = AudioReader::tapped(&self.path, self.tap, self.rate, start)?;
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

    /// Reads all of `path` at `rate` from `start`.
    fn read_all(path: &Path, rate: u32, start: Time) -> Vec<f32> {
        let mut reader = AudioReader::open(path, rate, start).unwrap();
        let mut all = Vec::new();
        let mut block = vec![0f32; 4096 * CHANNELS];
        loop {
            let read = reader.read(&mut block).unwrap();
            all.extend_from_slice(&block[..read * CHANNELS]);
            if read * CHANNELS < block.len() {
                return all;
            }
        }
    }

    /// The root mean square of the left channel over sample frames `range`.
    fn rms(samples: &[f32], range: std::ops::Range<usize>) -> f32 {
        let sum: f32 = range.clone().map(|i| samples[i * CHANNELS].powi(2)).sum();
        (sum / range.len() as f32).sqrt()
    }

    #[test]
    fn a_raised_sample_rate_keeps_the_end_of_the_sound() {
        for rate in [44_100u32, 8_000] {
            let path = std::env::temp_dir().join(format!("dukcut-upsample-{rate}.wav"));
            // Ten seconds of a 440 Hz tone at half of full scale.
            let length = rate as usize * 10;
            let samples: Vec<[i16; 2]> = (0..length)
                .map(|i| {
                    let phase = i as f64 * 440.0 / rate as f64 * std::f64::consts::TAU;
                    let value = (phase.sin() * 16384.0) as i16;
                    [value, value]
                })
                .collect();
            plain_wav(&path, rate, &samples);
            let out = read_all(&path, 48_000, Time::ZERO);
            let frames = out.len() / CHANNELS;
            assert!(
                frames.abs_diff(480_000) <= 4,
                "{rate} Hz: {frames} sample frames, wanted 480000"
            );
            // The tone is there to the last 10 ms, at its level (0.5 / √2).
            let level = rms(&out, frames - 480..frames);
            assert!((level - 0.3536).abs() < 0.02, "{rate} Hz: level {level}");
        }
    }

    #[test]
    fn a_raised_sample_rate_keeps_the_sound_on_time() {
        let path = std::env::temp_dir().join("dukcut-upsample-click.wav");
        // A minute of silence with a 2 ms burst at 59.5 s.
        let rate = 44_100;
        let burst = 59.5 * rate as f64;
        let samples: Vec<[i16; 2]> = (0..rate * 60)
            .map(|i| {
                let on = (i as f64) >= burst && (i as f64) < burst + 0.002 * rate as f64;
                let value = if on { 16384 } else { 0 };
                [value, value]
            })
            .collect();
        plain_wav(&path, rate as u32, &samples);
        let out = read_all(&path, 48_000, Time::ZERO);
        let frames = out.len() / CHANNELS;
        assert!(frames >= 60 * 48_000 - 4, "{frames} sample frames");
        let onset = out
            .chunks(CHANNELS)
            .position(|pair| pair[0] > 0.25)
            .expect("the burst is missing");
        let wanted = 59.5 * 48_000.0;
        assert!(
            (onset as f64 - wanted).abs() <= 48.0,
            "burst at sample {onset}, wanted {wanted}"
        );
    }

    #[test]
    fn a_resampled_source_reads_the_same_wherever_it_starts() {
        for (source, rate) in [
            (44_100u32, 48_000u32),
            (8_000, 48_000),
            (96_000, 48_000),
            (48_000, 44_100),
            (48_000, 22_050),
            (44_100, 47_999),
        ] {
            let path = std::env::temp_dir().join(format!("dukcut-align-{source}-{rate}.wav"));
            // Three seconds of a rising tone, different on each side.
            let samples: Vec<[i16; 2]> = (0..source as usize * 3)
                .map(|i| {
                    let t = i as f64 / source as f64;
                    let phase = (300.0 + 400.0 * t) * t * std::f64::consts::TAU;
                    [
                        (phase.sin() * 12000.0) as i16,
                        (phase.cos() * 9000.0) as i16,
                    ]
                })
                .collect();
            plain_wav(&path, source, &samples);
            let whole = read_all(&path, rate, Time::ZERO);
            assert_eq!(
                whole.len(),
                rate as usize * 3 * CHANNELS,
                "{source} to {rate}"
            );
            for start in [0.0001, 0.003, 0.5, 1.234567, 2.9] {
                let start = Time::from_secs_f64(start);
                let from = start.sample_index(rate) as usize * CHANNELS;
                let part = read_all(&path, rate, start);
                assert!(
                    part == whole[from..],
                    "{source} to {rate}, from {start:?}: {} samples, wanted {}",
                    part.len(),
                    whole.len() - from
                );
            }
        }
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
            let mut reader =
                ReverseAudioReader::open(&path, Tap::default(), 48_000, before).unwrap();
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
