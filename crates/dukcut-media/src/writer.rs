use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::FrameRate;
use ffmpeg::format::sample::Type as SampleType;
use ffmpeg::format::{Pixel, Sample};
use ffmpeg::{ChannelLayout, Rational, color, frame};
use ffmpeg_next as ffmpeg;

#[derive(Clone, Debug)]
pub struct EncodeOptions {
    /// x264 speed/size trade-off (ultrafast … veryslow).
    pub preset: String,
    /// Constant quality, lower is better (18–28 is the useful range).
    pub crf: u8,
    /// AAC bit rate in bits per second.
    pub audio_bitrate: usize,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            preset: "veryfast".into(),
            crf: 23,
            audio_bitrate: 192_000,
        }
    }
}

/// Encodes H.264 video and optional stereo AAC audio into the container
/// implied by the file name.
pub struct Writer {
    output: ffmpeg::format::context::Output,
    video: Lane<ffmpeg::encoder::Video>,
    picture: frame::Video,
    audio: Option<AudioLane>,
}

/// One encoder and the stream it feeds.
struct Lane<E> {
    encoder: E,
    stream: usize,
    encoder_time_base: Rational,
    stream_time_base: Rational,
    next_pts: i64,
}

struct AudioLane {
    lane: Lane<ffmpeg::encoder::Audio>,
    rate: u32,
    frame_size: usize,
    /// Interleaved stereo samples waiting to fill a whole encoder frame.
    pending: Vec<f32>,
}

impl Writer {
    /// `audio_rate` adds a stereo audio stream at that sample rate.
    pub fn create(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        fps: FrameRate,
        audio_rate: Option<u32>,
        options: &EncodeOptions,
    ) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let mut output = ffmpeg::format::output(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);

        let codec = ffmpeg::encoder::find_by_name("libx264")
            .context("this FFmpeg build has no libx264 encoder")?;
        let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        let video_time_base = Rational::new(fps.den as i32, fps.num as i32);
        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(Pixel::YUV420P);
        encoder.set_time_base(video_time_base);
        encoder.set_frame_rate(Some(Rational::new(fps.num as i32, fps.den as i32)));
        encoder.set_colorspace(color::Space::BT709);
        encoder.set_color_range(color::Range::MPEG);
        if global_header {
            encoder.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        let mut settings = ffmpeg::Dictionary::new();
        settings.set("preset", &options.preset);
        settings.set("crf", &options.crf.to_string());
        let video_encoder = encoder
            .open_with(settings)
            .context("could not start the H.264 encoder")?;
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&video_encoder);
        stream.set_time_base(video_time_base);
        let video_stream = stream.index();

        let audio = audio_rate
            .map(|rate| -> Result<_> {
                let codec = ffmpeg::encoder::find(ffmpeg::codec::Id::AAC)
                    .context("this FFmpeg build has no AAC encoder")?;
                let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
                    .encoder()
                    .audio()?;
                let time_base = Rational::new(1, rate as i32);
                encoder.set_rate(rate as i32);
                encoder.set_channel_layout(ChannelLayout::STEREO);
                encoder.set_format(Sample::F32(SampleType::Planar));
                encoder.set_bit_rate(options.audio_bitrate);
                encoder.set_time_base(time_base);
                if global_header {
                    encoder.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
                }
                let encoder = encoder
                    .open_as(codec)
                    .context("could not start the AAC encoder")?;
                let mut stream = output.add_stream(codec)?;
                stream.set_parameters(&encoder);
                stream.set_time_base(time_base);
                Ok((encoder, stream.index(), time_base))
            })
            .transpose()?;

        output.write_header()?;
        let stream_time_base = |index: usize| output.stream(index).unwrap().time_base();
        let video = Lane {
            encoder: video_encoder,
            stream: video_stream,
            encoder_time_base: video_time_base,
            stream_time_base: stream_time_base(video_stream),
            next_pts: 0,
        };
        let audio = audio.map(|(encoder, stream, time_base)| AudioLane {
            rate: encoder.rate(),
            frame_size: encoder.frame_size() as usize,
            lane: Lane {
                encoder,
                stream,
                encoder_time_base: time_base,
                stream_time_base: stream_time_base(stream),
                next_pts: 0,
            },
            pending: Vec::new(),
        });

        Ok(Writer {
            output,
            video,
            picture: frame::Video::new(Pixel::YUV420P, width, height),
            audio,
        })
    }

    /// Appends one video frame that `draw` paints straight into the encoder's
    /// YUV 4:2:0 planes (`[y, u, v]` with their strides), with no extra copy.
    /// The planes hold leftovers from earlier frames until painted.
    pub fn write_video(
        &mut self,
        draw: impl FnOnce([&mut [u8]; 3], [usize; 3]) -> Result<()>,
    ) -> Result<()> {
        let height = self.picture.height() as usize;
        let strides = [
            self.picture.stride(0),
            self.picture.stride(1),
            self.picture.stride(2),
        ];
        // SAFETY: the frame is made exclusively writable first, and the three
        // planes are distinct allocations of at least `stride * rows` bytes.
        let planes = unsafe {
            let frame = self.picture.as_mut_ptr();
            let status = ffmpeg::ffi::av_frame_make_writable(frame);
            anyhow::ensure!(
                status >= 0,
                "could not get a writable frame: {}",
                ffmpeg::Error::from(status)
            );
            let rows = [height, height.div_ceil(2), height.div_ceil(2)];
            [0, 1, 2]
                .map(|i| std::slice::from_raw_parts_mut((*frame).data[i], strides[i] * rows[i]))
        };
        draw(planes, strides)?;
        self.picture.set_pts(Some(self.video.next_pts));
        self.video.next_pts += 1;
        self.video.encoder.send_frame(&self.picture)?;
        drain(&mut self.video, &mut self.output)
    }

    /// Appends interleaved stereo samples. Requires an audio stream.
    pub fn write_audio(&mut self, samples: &[f32]) -> Result<()> {
        let audio = self
            .audio
            .as_mut()
            .context("this writer has no audio stream")?;
        audio.pending.extend_from_slice(samples);
        let chunk = audio.frame_size * 2;
        let whole = audio.pending.len() / chunk * chunk;
        for samples in audio.pending[..whole].chunks_exact(chunk) {
            encode_audio(&mut audio.lane, audio.rate, samples, &mut self.output)?;
        }
        audio.pending.drain(..whole);
        Ok(())
    }

    /// Flushes the encoders and finalizes the file.
    pub fn finish(mut self) -> Result<()> {
        self.video.encoder.send_eof()?;
        drain(&mut self.video, &mut self.output)?;
        if let Some(audio) = &mut self.audio {
            if !audio.pending.is_empty() {
                encode_audio(
                    &mut audio.lane,
                    audio.rate,
                    &audio.pending,
                    &mut self.output,
                )?;
            }
            audio.lane.encoder.send_eof()?;
            drain(&mut audio.lane, &mut self.output)?;
        }
        self.output.write_trailer()?;
        Ok(())
    }
}

fn encode_audio(
    lane: &mut Lane<ffmpeg::encoder::Audio>,
    rate: u32,
    interleaved: &[f32],
    output: &mut ffmpeg::format::context::Output,
) -> Result<()> {
    let count = interleaved.len() / 2;
    let mut samples = frame::Audio::new(
        Sample::F32(SampleType::Planar),
        count,
        ChannelLayout::STEREO,
    );
    samples.set_rate(rate);
    for channel in 0..2 {
        for (out, pair) in samples
            .plane_mut::<f32>(channel)
            .iter_mut()
            .zip(interleaved.as_chunks::<2>().0)
        {
            *out = pair[channel];
        }
    }
    samples.set_pts(Some(lane.next_pts));
    lane.next_pts += count as i64;
    lane.encoder.send_frame(&samples)?;
    drain(lane, output)
}

/// Moves every packet the encoder has ready into the file.
fn drain<E>(lane: &mut Lane<E>, output: &mut ffmpeg::format::context::Output) -> Result<()>
where
    E: std::ops::DerefMut<Target: std::ops::DerefMut<Target = ffmpeg::encoder::Encoder>>,
{
    let mut packet = ffmpeg::Packet::empty();
    while lane.encoder.receive_packet(&mut packet).is_ok() {
        packet.set_stream(lane.stream);
        if packet.duration() == 0 {
            // x264 leaves this unset; without it the last frame has no length.
            packet.set_duration(1);
        }
        packet.rescale_ts(lane.encoder_time_base, lane.stream_time_base);
        packet.write_interleaved(output)?;
    }
    Ok(())
}
