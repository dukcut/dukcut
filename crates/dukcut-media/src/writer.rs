use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::FrameRate;
use ffmpeg::format::sample::Type as SampleType;
use ffmpeg::format::{Pixel, Sample};
use ffmpeg::{ChannelLayout, Rational, color, frame};
use ffmpeg_next as ffmpeg;

use crate::copy::{self, ParameterSets};

#[derive(Clone, Debug)]
pub struct EncodeOptions {
    /// x264 speed/size trade-off (ultrafast … veryslow).
    pub preset: String,
    /// Constant quality, lower is better (18–28 is the useful range).
    pub crf: u8,
    /// Maximum frames between keyframes; the encoder's default when `None`.
    pub keyframe_interval: Option<u32>,
    /// Threads the video encoder may use; as many as it likes when `None`.
    pub threads: Option<u32>,
    /// AAC bit rate in bits per second.
    pub audio_bitrate: usize,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            preset: "veryfast".into(),
            crf: 23,
            keyframe_interval: None,
            threads: None,
            audio_bitrate: 192_000,
        }
    }
}

/// Encodes H.264 video and optional stereo AAC audio into the container
/// implied by the file name.
///
/// Video can alternate between frames to encode ([`write_video`]) and packets
/// copied from a source ([`copy_video`]). Each stretch of encoded frames gets
/// a fresh encoder, so it starts on a keyframe and ends with nothing pending.
///
/// [`write_video`]: Writer::write_video
/// [`copy_video`]: Writer::copy_video
pub struct Writer {
    output: ffmpeg::format::context::Output,
    video: VideoLane,
    picture: frame::Video,
    audio: Option<AudioLane>,
}

struct VideoLane {
    settings: VideoSettings,
    /// Open while a stretch of encoded frames is in progress.
    encoder: Option<ffmpeg::encoder::Video>,
    route: Route,
    /// Index of the next output frame.
    next_frame: i64,
    /// Packets written so far; decode timestamps are derived from it.
    packets: i64,
    /// Largest distance any packet travels between decode and display order.
    reorder_delay: i64,
}

struct VideoSettings {
    width: u32,
    height: u32,
    fps: FrameRate,
    options: EncodeOptions,
    global_header: bool,
    /// Id for the encoder's parameter sets when sharing the stream with copied packets.
    parameter_set_id: Option<u32>,
}

/// Where an encoder's packets go.
#[derive(Clone, Copy)]
struct Route {
    stream: usize,
    encoder_time_base: Rational,
    stream_time_base: Rational,
}

struct AudioLane {
    encoder: ffmpeg::encoder::Audio,
    route: Route,
    rate: u32,
    frame_size: usize,
    next_pts: i64,
    /// Interleaved stereo samples waiting to fill a whole encoder frame.
    pending: Vec<f32>,
}

impl VideoSettings {
    fn open(&self) -> Result<ffmpeg::encoder::Video> {
        let codec = ffmpeg::encoder::find_by_name("libx264")
            .context("this FFmpeg build has no libx264 encoder")?;
        let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        encoder.set_width(self.width);
        encoder.set_height(self.height);
        encoder.set_format(Pixel::YUV420P);
        encoder.set_time_base(Rational::new(self.fps.den as i32, self.fps.num as i32));
        encoder.set_frame_rate(Some(Rational::new(
            self.fps.num as i32,
            self.fps.den as i32,
        )));
        encoder.set_colorspace(color::Space::BT709);
        encoder.set_color_range(color::Range::MPEG);
        if let Some(interval) = self.options.keyframe_interval {
            encoder.set_gop(interval);
        }
        // Closed GOPs make every keyframe a clean entry point, which seeking
        // and later stream copies of this output rely on. Setting flags
        // replaces the encoder's defaults, so it has to be named here.
        let mut flags = ffmpeg::codec::Flags::CLOSED_GOP;
        if self.global_header {
            flags |= ffmpeg::codec::Flags::GLOBAL_HEADER;
        }
        encoder.set_flags(flags);
        let mut settings = ffmpeg::Dictionary::new();
        settings.set("preset", &self.options.preset);
        settings.set("crf", &self.options.crf.to_string());
        if let Some(id) = self.parameter_set_id {
            settings.set("x264-params", &format!("sps-id={id}"));
        }
        if let Some(threads) = self.options.threads {
            settings.set("threads", &threads.to_string());
        }
        encoder
            .open_with(settings)
            .context("could not start the H.264 encoder")
    }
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
        Self::open(
            path.as_ref(),
            width,
            height,
            fps,
            audio_rate,
            options,
            &ParameterSets::default(),
            None,
            0,
        )
    }

    /// Like [`create`](Self::create), for an output that will also receive
    /// copied packets. `sources` holds the parameter sets of every stream
    /// packets will be copied from, and `reorder_delay` the largest number of
    /// frames any of their packets is decoded ahead of its display position.
    #[allow(clippy::too_many_arguments)]
    pub fn create_for_copy(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        fps: FrameRate,
        audio_rate: Option<u32>,
        options: &EncodeOptions,
        sources: &ParameterSets,
        reorder_delay: i64,
    ) -> Result<Self> {
        let id = Self::parameter_set_id(sources)?;
        Self::open(
            path.as_ref(),
            width,
            height,
            fps,
            audio_rate,
            options,
            sources,
            id,
            reorder_delay,
        )
    }

    /// A video-only file encoded with the given parameter set id, meant to be
    /// copied into a [`create_for_copy`](Self::create_for_copy) output later.
    pub fn create_piece(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        fps: FrameRate,
        options: &EncodeOptions,
        parameter_set_id: Option<u32>,
    ) -> Result<Self> {
        Self::open(
            path.as_ref(),
            width,
            height,
            fps,
            None,
            options,
            &ParameterSets::default(),
            parameter_set_id,
            0,
        )
    }

    /// The id encoded video must use to share a stream with packets copied
    /// from `sources`; `None` when there are none to share with.
    pub fn parameter_set_id(sources: &ParameterSets) -> Result<Option<u32>> {
        match sources.is_empty() {
            true => Ok(None),
            false => sources
                .free_id()
                .map(Some)
                .context("the sources leave no free parameter set id"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        path: &Path,
        width: u32,
        height: u32,
        fps: FrameRate,
        audio_rate: Option<u32>,
        options: &EncodeOptions,
        sources: &ParameterSets,
        parameter_set_id: Option<u32>,
        reorder_delay: i64,
    ) -> Result<Self> {
        crate::init();
        let mut output = ffmpeg::format::output(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);

        let copying = !sources.is_empty();
        anyhow::ensure!(
            !copying || global_header,
            "this container cannot mix copied and encoded video"
        );
        let settings = VideoSettings {
            width,
            height,
            fps,
            options: options.clone(),
            global_header,
            parameter_set_id,
        };
        let encoder = settings.open()?;
        let codec = ffmpeg::encoder::find_by_name("libx264").unwrap();
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        let video_time_base = Rational::new(fps.den as i32, fps.num as i32);
        stream.set_time_base(video_time_base);
        let video_stream = stream.index();
        if copying {
            // The stream header must describe both the encoder's parameter
            // sets and the sources', each under its own id.
            let mut sets = unsafe {
                let context = encoder.as_ptr();
                let header = std::slice::from_raw_parts(
                    (*context).extradata,
                    (*context).extradata_size as usize,
                );
                ParameterSets::from_annex_b(header).context("unexpected H.264 encoder header")?
            };
            if let Some(id) = settings.parameter_set_id {
                anyhow::ensure!(
                    sets.has_ids(id),
                    "the H.264 encoder ignored the requested parameter set id"
                );
            }
            anyhow::ensure!(
                sets.merge(sources),
                "source parameter sets clash with the encoder's"
            );
            set_extradata(&mut stream, &sets.to_annex_b());
        }
        // has_b_frames is the encoder's own reorder delay.
        let encoder_delay = unsafe { (*encoder.as_ptr()).has_b_frames as i64 };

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
        let route = |stream: usize, encoder_time_base| Route {
            stream,
            encoder_time_base,
            stream_time_base: output.stream(stream).unwrap().time_base(),
        };
        let video = VideoLane {
            settings,
            encoder: Some(encoder),
            route: route(video_stream, video_time_base),
            next_frame: 0,
            packets: 0,
            reorder_delay: reorder_delay.max(encoder_delay),
        };
        let audio = audio.map(|(encoder, stream, time_base)| AudioLane {
            rate: encoder.rate(),
            frame_size: encoder.frame_size() as usize,
            route: route(stream, time_base),
            encoder,
            next_pts: 0,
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

        let video = &mut self.video;
        if video.encoder.is_none() {
            video.encoder = Some(video.settings.open()?);
        }
        self.picture.set_pts(Some(video.next_frame));
        video.next_frame += 1;
        video.encoder.as_mut().unwrap().send_frame(&self.picture)?;
        video.drain(&mut self.output)
    }

    /// Appends a video packet read from a [`CopySource`](crate::CopySource)
    /// as the picture for output frame `frame`. Packets must arrive in the
    /// source's decode order, starting at a keyframe, one per output frame,
    /// and together cover a contiguous run of frames.
    pub fn copy_video(&mut self, mut packet: ffmpeg::Packet, frame: i64) -> Result<()> {
        self.video.finish_encoding(&mut self.output)?;
        copy::to_annex_b(&mut packet)?;
        packet.set_pts(Some(frame));
        packet.set_duration(1);
        self.video.next_frame += 1;
        self.video.send(packet, &mut self.output)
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
        let pending = std::mem::take(&mut audio.pending);
        for samples in pending[..whole].chunks_exact(chunk) {
            audio.encode(samples, &mut self.output)?;
        }
        audio.pending.extend_from_slice(&pending[whole..]);
        Ok(())
    }

    /// Flushes the encoders and finalizes the file.
    pub fn finish(mut self) -> Result<()> {
        self.video.finish_encoding(&mut self.output)?;
        if let Some(audio) = &mut self.audio {
            let rest = std::mem::take(&mut audio.pending);
            if !rest.is_empty() {
                audio.encode(&rest, &mut self.output)?;
            }
            audio.encoder.send_eof()?;
            audio.drain(&mut self.output)?;
        }
        self.output.write_trailer()?;
        Ok(())
    }
}

impl VideoLane {
    /// Ends the current stretch of encoded frames, if one is open.
    fn finish_encoding(&mut self, output: &mut ffmpeg::format::context::Output) -> Result<()> {
        if let Some(encoder) = &mut self.encoder {
            encoder.send_eof()?;
            self.drain(output)?;
            self.encoder = None;
        }
        Ok(())
    }

    fn drain(&mut self, output: &mut ffmpeg::format::context::Output) -> Result<()> {
        loop {
            let mut packet = ffmpeg::Packet::empty();
            if self
                .encoder
                .as_mut()
                .unwrap()
                .receive_packet(&mut packet)
                .is_err()
            {
                return Ok(());
            }
            // x264 leaves the duration unset; without it the last frame has no length.
            packet.set_duration(1);
            self.send(packet, output)?;
        }
    }

    /// Writes a packet whose pts is its output frame index.
    ///
    /// Decode timestamps are assigned here rather than taken from the packet:
    /// counting packets and stepping back by the reorder delay yields values
    /// that increase steadily and never exceed any packet's pts, across
    /// encoded and copied stretches alike.
    fn send(
        &mut self,
        mut packet: ffmpeg::Packet,
        output: &mut ffmpeg::format::context::Output,
    ) -> Result<()> {
        let dts = self.packets - self.reorder_delay;
        self.packets += 1;
        anyhow::ensure!(
            packet.pts().is_some_and(|pts| pts >= dts),
            "video packet is reordered further than planned"
        );
        packet.set_dts(Some(dts));
        packet.set_stream(self.route.stream);
        packet.rescale_ts(self.route.encoder_time_base, self.route.stream_time_base);
        packet.write_interleaved(output)?;
        Ok(())
    }
}

impl AudioLane {
    fn encode(
        &mut self,
        interleaved: &[f32],
        output: &mut ffmpeg::format::context::Output,
    ) -> Result<()> {
        let count = interleaved.len() / 2;
        let mut samples = frame::Audio::new(
            Sample::F32(SampleType::Planar),
            count,
            ChannelLayout::STEREO,
        );
        samples.set_rate(self.rate);
        for channel in 0..2 {
            for (out, pair) in samples
                .plane_mut::<f32>(channel)
                .iter_mut()
                .zip(interleaved.as_chunks::<2>().0)
            {
                *out = pair[channel];
            }
        }
        samples.set_pts(Some(self.next_pts));
        self.next_pts += count as i64;
        self.encoder.send_frame(&samples)?;
        self.drain(output)
    }

    fn drain(&mut self, output: &mut ffmpeg::format::context::Output) -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.route.stream);
            packet.rescale_ts(self.route.encoder_time_base, self.route.stream_time_base);
            packet.write_interleaved(output)?;
        }
        Ok(())
    }
}

/// Replaces a stream's codec header.
fn set_extradata(stream: &mut ffmpeg::format::stream::StreamMut, data: &[u8]) {
    // SAFETY: the old buffer is freed and replaced by a zero-padded
    // allocation of the size FFmpeg requires; the stream owns it afterwards.
    unsafe {
        let parameters = (*stream.as_mut_ptr()).codecpar;
        ffmpeg::ffi::av_freep(
            &mut (*parameters).extradata as *mut *mut u8 as *mut std::ffi::c_void,
        );
        let padded = data.len() + ffmpeg::ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize;
        let buffer = ffmpeg::ffi::av_mallocz(padded) as *mut u8;
        assert!(!buffer.is_null(), "out of memory");
        std::ptr::copy_nonoverlapping(data.as_ptr(), buffer, data.len());
        (*parameters).extradata = buffer;
        (*parameters).extradata_size = data.len() as i32;
    }
}
