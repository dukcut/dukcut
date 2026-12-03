use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use dukcut_core::FrameRate;
use ffmpeg::format::sample::Type as SampleType;
use ffmpeg::format::{Pixel, Sample};
use ffmpeg::{ChannelLayout, Rational, color, frame};
use ffmpeg_next as ffmpeg;

use crate::copy::{self, ParameterSets};
use crate::format::{
    AudioCodec, OutputFormat, ProresProfile, VideoCodec, output_format, preset_rank,
};
use crate::hardware::Hardware;
use crate::labels::Labels;

/// How to encode. Options a codec has no use for are refused by
/// [`output_format`] rather than ignored.
#[derive(Clone)]
pub struct EncodeOptions {
    /// The video codec; picked from the file's extension when `None`.
    pub codec: Option<VideoCodec>,
    /// Speed/size trade-off, named as x264 names it (ultrafast … veryslow)
    /// and mapped onto each encoder's own scale; `veryfast` when `None`.
    pub preset: Option<String>,
    /// Constant quality on the encoder's own scale, lower is better; the
    /// codec's usual default when `None`.
    pub crf: Option<u8>,
    /// Maximum frames between keyframes; the encoder's default when `None`.
    pub keyframe_interval: Option<u32>,
    /// Threads the video encoder may use; as many as it likes when `None`.
    pub threads: Option<u32>,
    /// Bit rate of lossy audio (AAC, Opus, Vorbis, MP3), in bits per second.
    pub audio_bitrate: usize,
    /// ProRes only; `hq` when `None`.
    pub profile: Option<ProresProfile>,
    /// GIF only: picture width (height follows); 480 or the project's
    /// width, if smaller, when `None`.
    pub width: Option<u32>,
    /// GIF only: frames per second; 15 or the project's rate, if lower,
    /// when `None`.
    pub fps: Option<FrameRate>,
    /// Keep the pictures' transparency, which only ProRes 4444 and VP9
    /// hold: frames are written with
    /// [`write_video_with_alpha`](Writer::write_video_with_alpha).
    pub alpha: bool,
    /// Encode the video with this family's hardware encoder rather than the
    /// software one; see [`choose_encoder`](crate::choose_encoder).
    pub hardware: Option<Hardware>,
    /// Write the sound as one channel: the left of the stereo samples
    /// handed to the writer, which the mix makes the same on both sides.
    pub mono: bool,
}

/// Written out rather than derived so that `alpha` and `hardware` show
/// only when set: the render's piece cache keys hold this text, and pieces
/// encoded before the fields existed stay valid.
impl std::fmt::Debug for EncodeOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("EncodeOptions");
        s.field("codec", &self.codec)
            .field("preset", &self.preset)
            .field("crf", &self.crf)
            .field("keyframe_interval", &self.keyframe_interval)
            .field("threads", &self.threads)
            .field("audio_bitrate", &self.audio_bitrate)
            .field("profile", &self.profile)
            .field("width", &self.width)
            .field("fps", &self.fps);
        if self.alpha {
            s.field("alpha", &true);
        }
        if let Some(hardware) = &self.hardware {
            s.field("hardware", hardware);
        }
        // `mono` is left out: pieces hold no sound, and the sound's own
        // key says how many channels it has.
        s.finish()
    }
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            codec: None,
            preset: None,
            crf: None,
            keyframe_interval: None,
            threads: None,
            audio_bitrate: 192_000,
            profile: None,
            width: None,
            fps: None,
            alpha: false,
            hardware: None,
            mono: false,
        }
    }
}

/// Encodes video, and optionally stereo audio, into the container implied by
/// the file name, with the codecs [`output_format`] picks for it.
///
/// H.264 video can alternate between frames to encode ([`write_video`]) and packets
/// copied from a source ([`copy_video`]). Each stretch of encoded frames gets
/// a fresh encoder, so it starts on a keyframe and ends with nothing pending.
///
/// [`write_video`]: Writer::write_video
/// [`copy_video`]: Writer::copy_video
pub struct Writer {
    output: ffmpeg::format::context::Output,
    video: VideoLane,
    /// What the compositor paints: 8-bit YUV 4:2:0, with alpha when the
    /// output keeps transparency.
    picture: frame::Video,
    /// The picture converted for an encoder that wants another format.
    converted: Option<frame::Video>,
    audio: Option<AudioLane>,
    /// Where copied sound goes, when the sound is copied rather than
    /// encoded.
    copied_audio: Option<Route>,
    /// The parameter sets (AV1: sequence header) of the video stream's
    /// header, one unit each, as [`copy::header_units`] reads them.
    header: Vec<Vec<u8>>,
}

/// The sound of a [`Writer`].
enum AudioOut<'a> {
    None,
    /// Encoded from samples at this rate.
    Encode(u32),
    /// Copied from these packets' file.
    Copy(&'a crate::SoundPackets),
}

struct VideoLane {
    settings: VideoSettings,
    /// Open while a stretch of encoded frames is in progress.
    encoder: Option<Encoder>,
    route: Route,
    /// Index of the next output frame.
    next_frame: i64,
    /// Packets written so far; decode timestamps are derived from it.
    packets: i64,
    /// Largest distance any packet travels between decode and display order.
    reorder_delay: i64,
    /// Packets are copied in (from sources or encoded pieces), so decode
    /// timestamps are derived here rather than taken from them.
    assembled: bool,
}

struct VideoSettings {
    codec: VideoCodec,
    /// The FFmpeg encoder for `codec`.
    encoder: &'static str,
    /// Set when `encoder` is that family's hardware encoder.
    hardware: Option<Hardware>,
    /// The pixel format the encoder takes.
    pixel: Pixel,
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
    /// Channels written: 2, or 1 for the left of each stereo sample.
    channels: usize,
    /// The sample layout the encoder takes.
    format: Sample,
    frame_size: usize,
    next_pts: i64,
    /// Interleaved stereo samples waiting to fill a whole encoder frame.
    pending: Vec<f32>,
}

impl VideoSettings {
    fn new(
        codec: VideoCodec,
        width: u32,
        height: u32,
        fps: FrameRate,
        options: &EncodeOptions,
        global_header: bool,
        parameter_set_id: Option<u32>,
    ) -> Result<Self> {
        let (encoder, pixel) = match options.hardware {
            None => (
                codec.encoder().context("no encoder")?,
                match codec {
                    VideoCodec::ProRes if options.alpha => Pixel::YUVA444P10LE,
                    VideoCodec::ProRes if options.profile == Some(ProresProfile::P4444) => {
                        Pixel::YUV444P10LE
                    }
                    VideoCodec::ProRes => Pixel::YUV422P10LE,
                    _ if options.alpha => Pixel::YUVA420P,
                    _ => Pixel::YUV420P,
                },
            ),
            Some(hardware) => {
                let name = hardware
                    .encoder(codec)
                    .with_context(|| format!("{hardware} has no {codec} encoder"))?;
                let found = ffmpeg::encoder::find_by_name(name)
                    .with_context(|| format!("this FFmpeg build has no {name} encoder"))?;
                // NV12 is what every hardware family takes from memory; plain
                // 4:2:0 when one offers only that.
                let takes: Vec<Pixel> = found
                    .video()?
                    .formats()
                    .map(|formats| formats.collect())
                    .unwrap_or_default();
                let pixel = [Pixel::NV12, Pixel::YUV420P]
                    .into_iter()
                    .find(|pixel| takes.contains(pixel))
                    .with_context(|| {
                        format!("{name} takes neither NV12 nor YUV 4:2:0 pictures from memory")
                    })?;
                (name, pixel)
            }
        };
        Ok(VideoSettings {
            codec,
            encoder,
            hardware: options.hardware,
            pixel,
            width,
            height,
            fps,
            options: options.clone(),
            global_header,
            parameter_set_id,
        })
    }

    /// The pixel format the encoder takes.
    fn pixel(&self) -> Pixel {
        self.pixel
    }

    fn open(&self) -> Result<Encoder> {
        let serial = self.encoder == "libsvtav1";
        // Held until the encoder is open, or freed if it fails to open.
        let _turn = serial.then(svt_av1_turn);
        Ok(Encoder {
            inner: ManuallyDrop::new(self.open_encoder()?),
            serial,
        })
    }

    fn open_encoder(&self) -> Result<ffmpeg::encoder::Video> {
        let codec = ffmpeg::encoder::find_by_name(self.encoder)
            .with_context(|| format!("this FFmpeg build has no {} encoder", self.encoder))?;
        let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        encoder.set_width(self.width);
        encoder.set_height(self.height);
        encoder.set_format(self.pixel());
        encoder.set_time_base(Rational::new(self.fps.den as i32, self.fps.num as i32));
        encoder.set_frame_rate(Some(Rational::new(
            self.fps.num as i32,
            self.fps.den as i32,
        )));
        // The compositor works in BT.709, limited range.
        encoder.set_colorspace(color::Space::BT709);
        encoder.set_color_range(color::Range::MPEG);
        unsafe {
            let context = encoder.as_mut_ptr();
            (*context).color_primaries = ffmpeg::ffi::AVColorPrimaries::AVCOL_PRI_BT709;
            (*context).color_trc = ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
        }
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
        let mut settings = ffmpeg::Dictionary::new();
        let preset = self.options.preset.as_deref().unwrap_or("veryfast");
        // 0 for ultrafast … 9 for placebo.
        let rank = preset_rank(preset);
        let crf_value = self
            .options
            .crf
            .or(self.codec.default_crf())
            .unwrap_or_default();
        let crf = crf_value.to_string();
        if let Some(hardware) = self.hardware {
            let quality = self.codec.default_crf().map(|_| crf_value);
            let chosen = hardware_settings(hardware, self.codec, quality, rank, &self.options);
            if chosen.qscale {
                // VideoToolbox reads its quality from global_quality only
                // when this flag is set (FFmpeg's -q:v).
                flags |= ffmpeg::codec::Flags::QSCALE;
            }
            encoder.set_flags(flags);
            if chosen.no_bit_rate {
                encoder.set_bit_rate(0);
            }
            for (name, value) in &chosen.options {
                settings.set(name, value);
            }
            return encoder
                .open_with(settings)
                .with_context(|| format!("could not start the {} encoder", self.encoder));
        }
        encoder.set_flags(flags);
        match (self.codec, self.encoder) {
            (VideoCodec::H264, _) => {
                settings.set("preset", preset);
                settings.set("crf", &crf);
                if let Some(id) = self.parameter_set_id {
                    settings.set("x264-params", &format!("sps-id={id}"));
                }
            }
            (VideoCodec::Hevc, _) => {
                settings.set("preset", preset);
                settings.set("crf", &crf);
                // x265 takes no thread count from FFmpeg: with one, the pool
                // and a single frame thread are named here, so the bytes do
                // not depend on the machine's cores (pieces rely on that).
                let params = match self.options.threads {
                    Some(threads) => {
                        format!("log-level=error:open-gop=0:pools={threads}:frame-threads=1")
                    }
                    None => "log-level=error:open-gop=0".to_string(),
                };
                settings.set("x265-params", &params);
            }
            (VideoCodec::ProRes, _) => {
                let profile = match self.options.alpha {
                    true => ProresProfile::P4444,
                    false => self.options.profile.unwrap_or_default(),
                };
                settings.set("profile", profile.name());
                // What Apple's own encoder writes; some players look for it.
                settings.set("vendor", "apl0");
            }
            (VideoCodec::Vp9, _) => {
                // Constant quality needs the bit rate unset.
                encoder.set_bit_rate(0);
                settings.set("crf", &crf);
                settings.set("deadline", "good");
                settings.set(
                    "cpu-used",
                    &[5, 5, 5, 4, 3, 2, 1, 0, 0, 0][rank].to_string(),
                );
                settings.set("row-mt", "1");
            }
            (VideoCodec::Av1, "libsvtav1") => {
                settings.set("crf", &crf);
                settings.set(
                    "preset",
                    &[12, 11, 10, 9, 8, 6, 4, 3, 2, 1][rank].to_string(),
                );
                // SVT-AV1 reads its parallelism from its own `lp`, not
                // FFmpeg's thread count.
                if let Some(threads) = self.options.threads {
                    settings.set("svtav1-params", &format!("lp={threads}"));
                }
            }
            (VideoCodec::Av1, _) => {
                encoder.set_bit_rate(0);
                settings.set("crf", &crf);
                settings.set(
                    "cpu-used",
                    &[6, 6, 6, 5, 4, 3, 2, 1, 0, 0][rank].to_string(),
                );
                settings.set("row-mt", "1");
            }
            (VideoCodec::Gif, _) => anyhow::bail!("GIF is written by GifWriter"),
        }
        // FFmpeg's own default is a single thread, which made ProRes and
        // VP9 encode several times slower than they can; 0 lets the encoder
        // use every core.
        let threads = self.options.threads.unwrap_or(0);
        settings.set("threads", &threads.to_string());
        encoder
            .open_with(settings)
            .with_context(|| format!("could not start the {} encoder", self.encoder))
    }
}

/// The most frames x265 holds a picture back before it is shown: its
/// `m_bframeDelay`, two with a B-frame pyramid.
const X265_DELAY: i64 = 2;

/// SVT-AV1 (1.7 at least) keeps one table for the whole process that every
/// encoder allocates if it is missing and fills as it opens, and frees as
/// it closes (`lp_group` in its `EbEncHandle.c`), with no lock: encoders
/// opened and closed at once on different threads free it twice, or write
/// into it after another has freed it, and the process aborts or crashes.
/// Pieces are encoded on several threads, so SVT-AV1 encoders are opened
/// and closed one at a time, behind this lock; encoding itself runs freely.
static SVT_AV1: Mutex<()> = Mutex::new(());

fn svt_av1_turn() -> std::sync::MutexGuard<'static, ()> {
    // Nothing is guarded but the library's own state, which a panic
    // elsewhere leaves as it was.
    SVT_AV1
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// An open video encoder, closed in turn with the others where its library
/// needs that (see [`SVT_AV1`]).
struct Encoder {
    inner: ManuallyDrop<ffmpeg::encoder::Video>,
    /// Opened and closed behind [`SVT_AV1`].
    serial: bool,
}

impl Deref for Encoder {
    type Target = ffmpeg::encoder::Video;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for Encoder {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _turn = self.serial.then(svt_av1_turn);
        // SAFETY: dropped once, here, and never used again.
        unsafe { ManuallyDrop::drop(&mut self.inner) }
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
        Self::create_labelled(
            path,
            width,
            height,
            fps,
            audio_rate,
            options,
            &Labels::default(),
        )
    }

    /// Like [`create`](Self::create), with `labels` written into the file.
    pub fn create_labelled(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        fps: FrameRate,
        audio_rate: Option<u32>,
        options: &EncodeOptions,
        labels: &Labels,
    ) -> Result<Self> {
        let audio = audio_rate.map_or(AudioOut::None, AudioOut::Encode);
        Self::open(
            path.as_ref(),
            width,
            height,
            fps,
            audio,
            options,
            &ParameterSets::default(),
            None,
            None,
            labels,
        )
    }

    /// Like [`create`](Self::create), for an output that will also receive
    /// copied packets. `sources` holds the parameter sets of every stream
    /// packets will be copied from, and `reorder_delay` the largest number of
    /// frames any of their packets is decoded ahead of its display position.
    /// `labels` are written into the file.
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
        labels: &Labels,
    ) -> Result<Self> {
        let id = Self::parameter_set_id(sources)?;
        let audio = audio_rate.map_or(AudioOut::None, AudioOut::Encode);
        Self::open(
            path.as_ref(),
            width,
            height,
            fps,
            audio,
            options,
            sources,
            id,
            Some(reorder_delay),
            labels,
        )
    }

    /// Like [`create_for_copy`](Self::create_for_copy), with the sound
    /// copied from `sound` ([`copy_audio`](Self::copy_audio)) rather than
    /// encoded.
    #[allow(clippy::too_many_arguments)]
    pub fn create_for_copy_with_sound(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        fps: FrameRate,
        sound: &crate::SoundPackets,
        options: &EncodeOptions,
        sources: &ParameterSets,
        reorder_delay: i64,
        labels: &Labels,
    ) -> Result<Self> {
        let id = Self::parameter_set_id(sources)?;
        Self::open(
            path.as_ref(),
            width,
            height,
            fps,
            AudioOut::Copy(sound),
            options,
            sources,
            id,
            Some(reorder_delay),
            labels,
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
            AudioOut::None,
            options,
            &ParameterSets::default(),
            parameter_set_id,
            None,
            &Labels::default(),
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
        audio_out: AudioOut<'_>,
        options: &EncodeOptions,
        sources: &ParameterSets,
        parameter_set_id: Option<u32>,
        reorder_delay: Option<i64>,
        labels: &Labels,
    ) -> Result<Self> {
        crate::init();
        let (codec, audio_codec) = match output_format(path, options)? {
            OutputFormat::Video { codec, audio } if codec != VideoCodec::Gif => (codec, audio),
            _ => anyhow::bail!("{} is not a video file Writer can write", path.display()),
        };
        let mut output = ffmpeg::format::output(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);

        let copying = !sources.is_empty() || parameter_set_id.is_some();
        anyhow::ensure!(
            !copying || codec == VideoCodec::H264,
            "only H.264 video can be copied into an output"
        );
        // A hardware encoder's parameter sets cannot be given an id of their
        // own, so its pictures never share a stream with copied packets.
        anyhow::ensure!(
            !copying || options.hardware.is_none(),
            "hardware-encoded video cannot be mixed with copied packets"
        );
        anyhow::ensure!(
            sources.is_empty() || global_header,
            "this container cannot mix copied and encoded video"
        );
        let copying = !sources.is_empty();
        let settings = VideoSettings::new(
            codec,
            width,
            height,
            fps,
            options,
            global_header,
            parameter_set_id,
        )?;
        let encoder_name = settings.encoder;
        let encoder = settings.open()?;
        let quicktime = ["mp4", "mov"].contains(&output.format().name());
        let mut stream = output.add_stream(ffmpeg::encoder::find_by_name(encoder_name))?;
        stream.set_parameters(&*encoder);
        if codec == VideoCodec::Hevc && quicktime {
            // Apple's players only take HEVC tagged hvc1, parameter sets in the header.
            unsafe {
                (*(*stream.as_mut_ptr()).codecpar).codec_tag = u32::from_le_bytes(*b"hvc1");
            }
        }
        let video_time_base = Rational::new(fps.den as i32, fps.num as i32);
        stream.set_time_base(video_time_base);
        // Matroska counts milliseconds; this lets it state the exact rate.
        stream.set_avg_frame_rate(Rational::new(fps.num as i32, fps.den as i32));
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
        // What packets copied in must have been encoded against.
        let header = unsafe {
            let parameters = (*stream.as_ptr()).codecpar;
            match (*parameters).extradata.is_null() {
                true => Vec::new(),
                false => copy::header_units(
                    codec,
                    std::slice::from_raw_parts(
                        (*parameters).extradata,
                        (*parameters).extradata_size as usize,
                    ),
                )
                .context("unexpected encoder header")?,
            }
        };
        // has_b_frames is the encoder's own reorder delay. x265 (as FFmpeg 6
        // runs it) states none, though it reorders by up to two frames (one
        // with B-frames, two with their pyramid, which every preset uses).
        let mut encoder_delay = unsafe { (*encoder.as_ptr()).has_b_frames as i64 };
        if encoder_name == "libx265" {
            encoder_delay = encoder_delay.max(X265_DELAY);
        }

        let audio = match audio_out {
            AudioOut::Encode(rate) => {
                let codec = audio_codec.context("this container takes no sound")?;
                Some(AudioLane::add(
                    &mut output,
                    codec,
                    rate,
                    options.audio_bitrate,
                    options.mono,
                )?)
            }
            _ => None,
        };
        let copied = match audio_out {
            AudioOut::Copy(sound) => {
                let mut stream = output.add_stream(ffmpeg::encoder::find(sound.parameters.id()))?;
                stream.set_parameters(sound.parameters.clone());
                unsafe {
                    (*(*stream.as_mut_ptr()).codecpar).codec_tag = 0;
                }
                stream.set_time_base(sound.time_base);
                Some((stream.index(), sound.time_base))
            }
            _ => None,
        };

        labels.apply(&mut output)?;
        output.write_header()?;
        let route = |stream: usize, encoder_time_base| Route {
            stream,
            encoder_time_base,
            stream_time_base: output.stream(stream).unwrap().time_base(),
        };
        let video = VideoLane {
            settings,
            // An output assembled from copied packets only needed the
            // encoder for its header. Flushed with no pictures, SVT-AV1
            // never returns, so it is dropped; one is opened again if
            // pictures are written.
            encoder: match reorder_delay {
                Some(_) => None,
                None => Some(encoder),
            },
            route: route(video_stream, video_time_base),
            next_frame: 0,
            packets: 0,
            assembled: reorder_delay.is_some(),
            reorder_delay: reorder_delay.unwrap_or(0).max(encoder_delay),
        };
        let audio = audio
            .map(|(encoder, stream, time_base)| AudioLane::new(encoder, route(stream, time_base)));
        let copied_audio = copied.map(|(stream, time_base)| route(stream, time_base));
        let painted = match options.alpha {
            true => Pixel::YUVA420P,
            false => Pixel::YUV420P,
        };
        let converted = (video.settings.pixel() != painted)
            .then(|| frame::Video::new(video.settings.pixel(), width, height));

        Ok(Writer {
            output,
            video,
            picture: frame::Video::new(painted, width, height),
            converted,
            audio,
            copied_audio,
            header,
        })
    }

    /// Checks that the packets of `piece`, a file
    /// [`create_piece`](Self::create_piece) wrote, can be copied into this
    /// output: same codec, and every parameter set (for AV1, the sequence
    /// header) its pictures refer to is in this output's header,
    /// byte for byte. Pieces are encoded apart, so this holds only because
    /// the same settings give the same header; a difference would decode
    /// as garbage, so it is refused instead.
    pub fn check_piece(&self, piece: &crate::CopySource) -> Result<()> {
        let codec = self.video.settings.codec;
        anyhow::ensure!(
            piece.codec() == codec,
            "an encoded piece is {}, not {codec}",
            piece.codec()
        );
        let units = piece.header();
        let fits = match codec {
            // The output's header also holds the sources' sets.
            VideoCodec::H264 => units.iter().all(|unit| self.header.contains(unit)),
            _ => *units == self.header,
        };
        anyhow::ensure!(
            fits,
            "an encoded {codec} piece has a header of its own, so the pieces cannot be joined; \
             this is a bug: render with an .mkv output to write the file in one pass"
        );
        Ok(())
    }

    /// Appends one video frame that `draw` paints straight into the encoder's
    /// YUV 4:2:0 planes (`[y, u, v]` with their strides), with no extra copy.
    /// The planes hold leftovers from earlier frames until painted.
    pub fn write_video(
        &mut self,
        draw: impl FnOnce([&mut [u8]; 3], [usize; 3]) -> Result<()>,
    ) -> Result<()> {
        anyhow::ensure!(
            !self.video.settings.options.alpha,
            "this output keeps transparency: write its frames with write_video_with_alpha"
        );
        self.write_planes(|[y, u, v, _], [sy, su, sv, _]| draw([y, u, v], [sy, su, sv]))
    }

    /// Like [`write_video`](Self::write_video), for an output made with
    /// [`EncodeOptions::alpha`]: `draw` also paints the alpha plane (full
    /// size, straight alpha) given after the colour planes.
    pub fn write_video_with_alpha(
        &mut self,
        draw: impl FnOnce([&mut [u8]; 3], [usize; 3], &mut [u8], usize) -> Result<()>,
    ) -> Result<()> {
        anyhow::ensure!(
            self.video.settings.options.alpha,
            "this output is opaque: write its frames with write_video"
        );
        self.write_planes(|[y, u, v, a], [sy, su, sv, sa]| draw([y, u, v], [sy, su, sv], a, sa))
    }

    /// Lets `draw` paint the planes of the next picture (the fourth is
    /// empty without alpha), then encodes it.
    fn write_planes(
        &mut self,
        draw: impl FnOnce([&mut [u8]; 4], [usize; 4]) -> Result<()>,
    ) -> Result<()> {
        let height = self.picture.height() as usize;
        let alpha = self.picture.planes() > 3;
        let strides = [0, 1, 2, 3].map(|i| match i < 3 || alpha {
            true => self.picture.stride(i),
            false => 0,
        });
        // SAFETY: the frame is made exclusively writable first, and the
        // planes are distinct allocations of at least `stride * rows` bytes.
        let planes = unsafe {
            let frame = self.picture.as_mut_ptr();
            let status = ffmpeg::ffi::av_frame_make_writable(frame);
            anyhow::ensure!(
                status >= 0,
                "could not get a writable frame: {}",
                ffmpeg::Error::from(status)
            );
            let rows = [height, height.div_ceil(2), height.div_ceil(2), height];
            [0, 1, 2, 3].map(|i| match strides[i] {
                0 => &mut [][..],
                _ => std::slice::from_raw_parts_mut((*frame).data[i], strides[i] * rows[i]),
            })
        };
        draw(planes, strides)?;

        let video = &mut self.video;
        if video.encoder.is_none() {
            video.encoder = Some(video.settings.open()?);
        }
        let picture = match &mut self.converted {
            Some(converted) => {
                convert(&self.picture, converted)?;
                converted
            }
            None => &mut self.picture,
        };
        picture.set_pts(Some(video.next_frame));
        video.next_frame += 1;
        video.encoder.as_mut().unwrap().send_frame(picture)?;
        video.drain(&mut self.output)
    }

    /// Appends a video packet read from a [`CopySource`](crate::CopySource)
    /// as the picture for output frame `frame`. Packets must arrive in the
    /// source's decode order, starting at a keyframe, one per output frame,
    /// and together cover a contiguous run of frames.
    pub fn copy_video(&mut self, mut packet: ffmpeg::Packet, frame: i64) -> Result<()> {
        self.video.finish_encoding(&mut self.output)?;
        // The muxer takes H.264 and HEVC as the encoder writes them, with
        // start codes; AV1 packets go back as they were read.
        if self.video.settings.codec != VideoCodec::Av1 {
            copy::to_annex_b(&mut packet)?;
        }
        packet.set_pts(Some(frame));
        packet.set_duration(1);
        self.video.next_frame += 1;
        self.video.send(packet, &mut self.output)
    }

    /// Appends interleaved stereo samples. Requires an audio stream.
    pub fn write_audio(&mut self, samples: &[f32]) -> Result<()> {
        self.audio
            .as_mut()
            .context("this writer has no audio stream")?
            .write(samples, &mut self.output)
    }

    /// Appends a packet of the [`SoundPackets`](crate::SoundPackets) the
    /// writer was made with, in their order.
    pub fn copy_audio(&mut self, mut packet: ffmpeg::Packet) -> Result<()> {
        let route = self.copied_audio.context("this writer copies no sound")?;
        packet.set_stream(route.stream);
        packet.set_position(-1);
        packet.rescale_ts(route.encoder_time_base, route.stream_time_base);
        packet.write_interleaved(&mut self.output)?;
        Ok(())
    }

    /// Flushes the encoders and finalizes the file.
    pub fn finish(mut self) -> Result<()> {
        self.video.finish_encoding(&mut self.output)?;
        if let Some(audio) = &mut self.audio {
            audio.finish(&mut self.output)?;
        }
        self.output.write_trailer()?;
        Ok(())
    }
}

/// Writes a file that holds only stereo sound: WAV, FLAC, M4A and the like.
pub struct AudioWriter {
    output: ffmpeg::format::context::Output,
    audio: AudioLane,
}

impl AudioWriter {
    /// The codec follows from the file name (see [`output_format`]).
    pub fn create(path: impl AsRef<Path>, rate: u32, options: &EncodeOptions) -> Result<Self> {
        Self::create_labelled(path, rate, options, &Labels::default())
    }

    /// Like [`create`](Self::create), with `labels` written into the file
    /// as far as its container holds them.
    pub fn create_labelled(
        path: impl AsRef<Path>,
        rate: u32,
        options: &EncodeOptions,
        labels: &Labels,
    ) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let OutputFormat::Audio(codec) = output_format(path, options)? else {
            anyhow::bail!("{} is not an audio-only file", path.display());
        };
        let mut output = ffmpeg::format::output(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let (encoder, stream, time_base) = AudioLane::add(
            &mut output,
            codec,
            rate,
            options.audio_bitrate,
            options.mono,
        )?;
        labels.apply(&mut output)?;
        output.write_header()?;
        let route = Route {
            stream,
            encoder_time_base: time_base,
            stream_time_base: output.stream(stream).unwrap().time_base(),
        };
        Ok(AudioWriter {
            audio: AudioLane::new(encoder, route),
            output,
        })
    }

    /// Appends interleaved stereo samples.
    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.audio.write(samples, &mut self.output)
    }

    pub fn finish(mut self) -> Result<()> {
        self.audio.finish(&mut self.output)?;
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
        // x265 3.5 gives the first packets of a stream shorter than its
        // reorder delay decode times from memory it never set, which would
        // leave a short piece with bytes of its own each time; so its decode
        // times are counted here too.
        if (self.settings.codec == VideoCodec::H264
            || self.assembled
            || self.settings.encoder == "libx265")
            && self.settings.hardware.is_none()
        {
            let dts = self.packets - self.reorder_delay;
            anyhow::ensure!(
                packet.pts().is_some_and(|pts| pts >= dts),
                "video packet is reordered further than planned"
            );
            packet.set_dts(Some(dts));
        } else if packet.dts().is_none() {
            // Nothing else is mixed in (hardware video never is), so the
            // encoder's own timestamps hold.
            packet.set_dts(packet.pts());
        }
        self.packets += 1;
        packet.set_stream(self.route.stream);
        packet.rescale_ts(self.route.encoder_time_base, self.route.stream_time_base);
        packet.write_interleaved(output)?;
        Ok(())
    }
}

impl AudioLane {
    /// Opens an encoder for `codec` and adds its stream to `output`.
    fn add(
        output: &mut ffmpeg::format::context::Output,
        codec: AudioCodec,
        rate: u32,
        bitrate: usize,
        mono: bool,
    ) -> Result<(ffmpeg::encoder::Audio, usize, Rational)> {
        let name = codec.encoder().context("no audio encoder")?;
        let found = ffmpeg::encoder::find_by_name(name)
            .with_context(|| format!("this FFmpeg build has no {name} encoder"))?;
        if let Some(mut rates) = found.audio()?.rates() {
            let rates: Vec<i32> = rates.by_ref().collect();
            anyhow::ensure!(
                rates.contains(&(rate as i32)),
                "{} takes a sample rate of {}, not {rate}; set output.sample_rate",
                codec.name(),
                rates
                    .iter()
                    .map(|r| r.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);
        let mut encoder = ffmpeg::codec::Context::new_with_codec(found)
            .encoder()
            .audio()?;
        let time_base = Rational::new(1, rate as i32);
        encoder.set_rate(rate as i32);
        encoder.set_channel_layout(match mono {
            true => ChannelLayout::MONO,
            false => ChannelLayout::STEREO,
        });
        let format = match codec {
            AudioCodec::Opus => Sample::F32(SampleType::Packed),
            AudioCodec::Flac | AudioCodec::Pcm => Sample::I32(SampleType::Packed),
            AudioCodec::Aac | AudioCodec::Vorbis | AudioCodec::Mp3 => {
                Sample::F32(SampleType::Planar)
            }
        };
        encoder.set_format(format);
        match codec {
            // 24 significant bits in 32-bit samples.
            AudioCodec::Flac | AudioCodec::Pcm => unsafe {
                (*encoder.as_mut_ptr()).bits_per_raw_sample = 24;
            },
            _ => encoder.set_bit_rate(bitrate),
        }
        encoder.set_time_base(time_base);
        if global_header {
            encoder.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        let encoder = encoder
            .open_as(found)
            .with_context(|| format!("could not start the {name} encoder"))?;
        let mut stream = output.add_stream(found)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        Ok((encoder, stream.index(), time_base))
    }

    fn new(encoder: ffmpeg::encoder::Audio, route: Route) -> Self {
        AudioLane {
            rate: encoder.rate(),
            channels: encoder.channels() as usize,
            format: encoder.format(),
            // PCM takes frames of any size.
            frame_size: match encoder.frame_size() {
                0 => 4096,
                size => size as usize,
            },
            route,
            encoder,
            next_pts: 0,
            pending: Vec::new(),
        }
    }

    /// Encodes whole encoder frames of `samples`, keeping the rest for later.
    fn write(
        &mut self,
        samples: &[f32],
        output: &mut ffmpeg::format::context::Output,
    ) -> Result<()> {
        self.pending.extend_from_slice(samples);
        let chunk = self.frame_size * 2;
        let whole = self.pending.len() / chunk * chunk;
        let pending = std::mem::take(&mut self.pending);
        for samples in pending[..whole].chunks_exact(chunk) {
            self.encode(samples, output)?;
        }
        self.pending.extend_from_slice(&pending[whole..]);
        Ok(())
    }

    fn finish(&mut self, output: &mut ffmpeg::format::context::Output) -> Result<()> {
        let rest = std::mem::take(&mut self.pending);
        if !rest.is_empty() {
            self.encode(&rest, output)?;
        }
        self.encoder.send_eof()?;
        self.drain(output)
    }

    fn encode(
        &mut self,
        interleaved: &[f32],
        output: &mut ffmpeg::format::context::Output,
    ) -> Result<()> {
        let count = interleaved.len() / 2;
        let (layout, step) = match self.channels {
            1 => (ChannelLayout::MONO, 2),
            _ => (ChannelLayout::STEREO, 1),
        };
        let mut samples = frame::Audio::new(self.format, count, layout);
        samples.set_rate(self.rate);
        // The samples written, interleaved: every one, or the left ones.
        let written = interleaved.iter().step_by(step);
        match self.format {
            Sample::F32(SampleType::Planar) => {
                for channel in 0..self.channels {
                    for (out, pair) in samples
                        .plane_mut::<f32>(channel)
                        .iter_mut()
                        .zip(interleaved.as_chunks::<2>().0)
                    {
                        *out = pair[channel];
                    }
                }
            }
            Sample::F32(SampleType::Packed) => {
                for (out, sample) in samples
                    .data_mut(0)
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(written)
                {
                    out.copy_from_slice(&sample.to_ne_bytes());
                }
            }
            Sample::I32(SampleType::Packed) => {
                for (out, sample) in samples
                    .data_mut(0)
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(written)
                {
                    out.copy_from_slice(&pcm24(*sample).to_ne_bytes());
                }
            }
            other => anyhow::bail!("unexpected sample format {other:?}"),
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

/// A sample in `-1..=1` as 24-bit PCM, in the top bits of 32: what WAV and
/// FLAC output store.
pub fn pcm24(sample: f32) -> i32 {
    let scaled = (sample as f64 * 8_388_608.0).round();
    (scaled.clamp(-8_388_608.0, 8_388_607.0) as i32) << 8
}

/// Fills `target`, in the encoder's pixel format, from the compositor's
/// YUV 4:2:0 picture.
fn convert(source: &frame::Video, target: &mut frame::Video) -> Result<()> {
    match target.format() {
        Pixel::YUV422P10LE => to_yuv422p10(source, target),
        Pixel::YUV444P10LE | Pixel::YUVA444P10LE => to_yuv444p10(source, target),
        Pixel::NV12 => to_nv12(source, target),
        other => anyhow::bail!("no conversion to {other:?}"),
    }
}

/// Copies the luma plane and interleaves the two chroma planes.
fn to_nv12(source: &frame::Video, target: &mut frame::Video) -> Result<()> {
    let status = unsafe { ffmpeg::ffi::av_frame_make_writable(target.as_mut_ptr()) };
    anyhow::ensure!(status >= 0, "could not get a writable frame");
    let (width, height) = (source.width() as usize, source.height() as usize);
    let (luma, source_stride, stride) = (source.data(0), source.stride(0), target.stride(0));
    let out = target.data_mut(0);
    for y in 0..height {
        out[y * stride..][..width].copy_from_slice(&luma[y * source_stride..][..width]);
    }
    let (chroma_width, chroma_rows) = (width.div_ceil(2), height.div_ceil(2));
    let (u, v) = (source.data(1), source.data(2));
    let (u_stride, v_stride) = (source.stride(1), source.stride(2));
    let stride = target.stride(1);
    let out = target.data_mut(1);
    for y in 0..chroma_rows {
        let row = &mut out[y * stride..][..chroma_width * 2];
        let (u, v) = (
            &u[y * u_stride..][..chroma_width],
            &v[y * v_stride..][..chroma_width],
        );
        for ((pair, u), v) in row.as_chunks_mut::<2>().0.iter_mut().zip(u).zip(v) {
            *pair = [*u, *v];
        }
    }
    Ok(())
}

/// What a hardware encoder is told, besides size, rate and color.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct HardwareSettings {
    /// Private and generic options, as FFmpeg's command line names them.
    pub options: Vec<(&'static str, String)>,
    /// Set `AV_CODEC_FLAG_QSCALE`, so `global_quality` is a constant quality.
    pub qscale: bool,
    /// Clear the bit rate, so the encoder does not aim for one.
    pub no_bit_rate: bool,
}

/// Maps dukcut's quality (`crf`, on the codec's own scale, lower is better;
/// `None` for ProRes) and preset rank (0 ultrafast … 9 placebo) onto each
/// family's constant-quality controls.
pub(crate) fn hardware_settings(
    hardware: Hardware,
    codec: VideoCodec,
    crf: Option<u8>,
    rank: usize,
    options: &EncodeOptions,
) -> HardwareSettings {
    let mut chosen = HardwareSettings::default();
    // The same place on a 0–51 scale whatever the codec's own range: AV1's
    // CRF goes to 63, the hardware encoders' quality to 51.
    let on_51 = |crf: u8| (crf as u32 * 51).div_ceil(codec.max_crf() as u32).max(1);
    match hardware {
        Hardware::VideoToolbox => {
            match crf {
                Some(crf) => {
                    // -q:v goes 1–100, higher is better; CRF 23 lands on 66.
                    let q = (100.0 - on_51(crf) as f64 * 1.5).round().clamp(1.0, 100.0) as u32;
                    chosen.qscale = true;
                    // FF_QP2LAMBDA: what -q:v multiplies its value by.
                    chosen
                        .options
                        .push(("global_quality", (q * 118).to_string()));
                }
                None => {
                    let profile = options.profile.unwrap_or_default();
                    chosen.options.push(("profile", profile.name().to_string()));
                }
            }
            // Never quietly fall back to Apple's software encoder.
            chosen.options.push(("allow_sw", "0".into()));
        }
        Hardware::Nvenc => {
            let preset = [1, 1, 2, 3, 4, 5, 6, 7, 7, 7][rank];
            chosen.options.push(("preset", format!("p{preset}")));
            chosen.options.push(("rc", "vbr".into()));
            if let Some(crf) = crf {
                chosen.options.push(("cq", on_51(crf).to_string()));
            }
            chosen.no_bit_rate = true;
        }
        Hardware::Qsv => {
            const NAMES: [&str; 10] = [
                "veryfast", "veryfast", "veryfast", "faster", "fast", "medium", "slow", "slower",
                "veryslow", "veryslow",
            ];
            chosen.options.push(("preset", NAMES[rank].into()));
            if let Some(crf) = crf {
                // A global_quality with no bit rate is Quick Sync's ICQ mode.
                chosen
                    .options
                    .push(("global_quality", on_51(crf).to_string()));
            }
            chosen.no_bit_rate = true;
        }
    }
    chosen
}

/// Encodes one black frame of this size with `hardware`'s encoder for
/// `codec`: whether it works here, which only trying tells.
pub(crate) fn try_encode(
    codec: VideoCodec,
    hardware: Hardware,
    width: u32,
    height: u32,
) -> Result<()> {
    let options = EncodeOptions {
        codec: Some(codec),
        hardware: Some(hardware),
        ..Default::default()
    };
    let settings = VideoSettings::new(
        codec,
        width,
        height,
        FrameRate::new(30, 1),
        &options,
        true,
        None,
    )?;
    // FFmpeg logs each failure as an error; the caller reports it instead.
    ffmpeg::log::set_level(ffmpeg::log::Level::Quiet);
    let result = (|| {
        let mut encoder = settings.open()?;
        let mut picture = frame::Video::new(settings.pixel(), width, height);
        for plane in 0..picture.planes() {
            let fill = if plane == 0 { 16 } else { 128 };
            picture.data_mut(plane).fill(fill);
        }
        picture.set_pts(Some(0));
        encoder.send_frame(&picture)?;
        encoder.send_eof()?;
        let mut packet = ffmpeg::Packet::empty();
        encoder
            .receive_packet(&mut packet)
            .context("it took the frame but gave nothing back")
    })();
    ffmpeg::log::set_level(ffmpeg::log::Level::Error);
    result
}

/// Converts 8-bit YUV 4:2:0 to 10-bit 4:2:2 of the same range and matrix.
///
/// Luma only gains two bits. Chroma sits between pairs of lines (MPEG-2
/// siting), so each output line takes 3/4 of the chroma line it shares and
/// 1/4 of the next nearest; in 10-bit units that sum needs no rounding.
fn to_yuv422p10(source: &frame::Video, target: &mut frame::Video) -> Result<()> {
    let status = unsafe { ffmpeg::ffi::av_frame_make_writable(target.as_mut_ptr()) };
    anyhow::ensure!(status >= 0, "could not get a writable frame");
    let (width, height) = (source.width() as usize, source.height() as usize);
    let put = |row: &mut [u8], values: &mut dyn Iterator<Item = u16>| {
        for (out, value) in row.as_chunks_mut::<2>().0.iter_mut().zip(values) {
            out.copy_from_slice(&value.to_le_bytes());
        }
    };
    let (luma, source_stride, stride) = (source.data(0), source.stride(0), target.stride(0));
    let out = target.data_mut(0);
    for y in 0..height {
        let row = &luma[y * source_stride..][..width];
        put(
            &mut out[y * stride..][..width * 2],
            &mut row.iter().map(|value| (*value as u16) << 2),
        );
    }
    let chroma_width = width.div_ceil(2);
    let chroma_rows = height.div_ceil(2);
    for plane in 1..3 {
        let (chroma, source_stride) = (source.data(plane), source.stride(plane));
        let stride = target.stride(plane);
        let line = |row: usize| &chroma[row.min(chroma_rows - 1) * source_stride..][..chroma_width];
        let out = target.data_mut(plane);
        for y in 0..height {
            let near = line(y / 2);
            // Even lines sit above their chroma sample, odd ones below.
            let far = match y % 2 {
                0 => line((y / 2).saturating_sub(1)),
                _ => line(y / 2 + 1),
            };
            put(
                &mut out[y * stride..][..chroma_width * 2],
                &mut near.iter().zip(far).map(|(n, f)| 3 * *n as u16 + *f as u16),
            );
        }
    }
    Ok(())
}

/// Converts 8-bit YUV 4:2:0 (with or without alpha) to 10-bit 4:4:4 of the
/// same range and matrix, with alpha when `target` has it (opaque when
/// `source` has none).
///
/// Chroma is upsampled bilinearly from where it sits (MPEG-2 siting: on
/// even columns, between pairs of lines), each sample weighted by how much
/// of its 2×2 block is covered, so the colour of clear pixels does not
/// tint the visible ones at an edge.
fn to_yuv444p10(source: &frame::Video, target: &mut frame::Video) -> Result<()> {
    let status = unsafe { ffmpeg::ffi::av_frame_make_writable(target.as_mut_ptr()) };
    anyhow::ensure!(status >= 0, "could not get a writable frame");
    let (width, height) = (source.width() as usize, source.height() as usize);
    let alpha = (source.planes() > 3).then(|| (source.data(3), source.stride(3)));
    let put = |row: &mut [u8], values: &mut dyn Iterator<Item = u16>| {
        for (out, value) in row.as_chunks_mut::<2>().0.iter_mut().zip(values) {
            out.copy_from_slice(&value.to_le_bytes());
        }
    };
    let ten = |value: u8| ((value as u16) << 2) | (value as u16 >> 6);
    let (luma, source_stride, stride) = (source.data(0), source.stride(0), target.stride(0));
    let out = target.data_mut(0);
    for y in 0..height {
        let row = &luma[y * source_stride..][..width];
        put(
            &mut out[y * stride..][..width * 2],
            &mut row.iter().map(|value| (*value as u16) << 2),
        );
    }
    if target.planes() > 3 {
        let stride = target.stride(3);
        let out = target.data_mut(3);
        for y in 0..height {
            let row = &mut out[y * stride..][..width * 2];
            match alpha {
                Some((plane, from)) => {
                    put(row, &mut plane[y * from..][..width].iter().map(|&a| ten(a)))
                }
                None => put(row, &mut std::iter::repeat(1023)),
            }
        }
    }
    let (chroma_width, chroma_rows) = (width.div_ceil(2), height.div_ceil(2));
    // How much of each 2×2 block is covered, 0 to 1020; 1 when opaque.
    let cover: Vec<u32> = (0..chroma_rows * chroma_width)
        .map(|at| {
            let (cx, cy) = (at % chroma_width, at / chroma_width);
            alpha.map_or(1, |(plane, from)| {
                [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .into_iter()
                    .map(|(x, y)| {
                        let (x, y) = ((2 * cx + x).min(width - 1), (2 * cy + y).min(height - 1));
                        plane[y * from + x] as u32
                    })
                    .sum()
            })
        })
        .collect();
    for plane in 1..3 {
        let (chroma, source_stride) = (source.data(plane), source.stride(plane));
        let stride = target.stride(plane);
        let out = target.data_mut(plane);
        for y in 0..height {
            // Even lines sit above their chroma sample, odd ones below.
            let near = y / 2;
            let far = match y % 2 {
                0 => near.saturating_sub(1),
                _ => (near + 1).min(chroma_rows - 1),
            };
            let values = (0..width).map(|x| {
                let columns: [(usize, u32); 2] = match x % 2 {
                    0 => [(x / 2, 2), (x / 2, 0)],
                    _ => [(x / 2, 1), ((x / 2 + 1).min(chroma_width - 1), 1)],
                };
                let (mut weighted, mut weights, mut plain) = (0u32, 0u32, 0u32);
                for (row, vertical) in [(near, 3), (far, 1)] {
                    for (column, horizontal) in columns {
                        let weight = vertical * horizontal;
                        let value = chroma[row * source_stride + column] as u32;
                        let covered = cover[row * chroma_width + column];
                        weighted += weight * covered * value;
                        weights += weight * covered;
                        plain += weight * value;
                    }
                }
                // Weights add up to 8; in 10-bit units, values times 4.
                match weights {
                    0 => plain.div_ceil(2) as u16,
                    _ => ((4 * weighted + weights / 2) / weights) as u16,
                }
            });
            put(&mut out[y * stride..][..width * 2], &mut values.into_iter());
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_read_as_before_the_hardware_field_so_cached_pieces_stay_valid() {
        // The render's piece keys hold this text; it is what the derived
        // Debug wrote before `hardware` existed.
        assert_eq!(
            format!("{:?}", EncodeOptions::default()),
            "EncodeOptions { codec: None, preset: None, crf: None, keyframe_interval: None, \
             threads: None, audio_bitrate: 192000, profile: None, width: None, fps: None }"
        );
        let hardware = EncodeOptions {
            hardware: Some(Hardware::Nvenc),
            ..Default::default()
        };
        assert!(format!("{hardware:?}").ends_with("fps: None, hardware: Nvenc }"));
    }

    #[test]
    fn quality_and_speed_map_onto_each_family() {
        let options = EncodeOptions::default();
        let set = |hardware, codec, crf, rank| {
            let chosen = hardware_settings(hardware, codec, crf, rank, &options);
            let options: Vec<String> = chosen
                .options
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            (options.join(" "), chosen.qscale, chosen.no_bit_rate)
        };
        use Hardware::*;
        use VideoCodec::*;
        // CRF 23 at veryfast, the defaults.
        assert_eq!(
            set(VideoToolbox, H264, Some(23), 2),
            ("global_quality=7788 allow_sw=0".into(), true, false),
            "-q:v 66"
        );
        assert_eq!(
            set(Nvenc, H264, Some(23), 2),
            ("preset=p2 rc=vbr cq=23".into(), false, true)
        );
        assert_eq!(
            set(Qsv, Hevc, Some(28), 6),
            ("preset=slow global_quality=28".into(), false, true)
        );
        // AV1's CRF goes to 63, the hardware scales to 51.
        assert_eq!(set(Nvenc, Av1, Some(63), 9).0, "preset=p7 rc=vbr cq=51");
        assert_eq!(
            set(Qsv, Av1, Some(35), 0).0,
            "preset=veryfast global_quality=29"
        );
        // Best quality is never 0, which NVENC reads as "automatic".
        assert_eq!(set(Nvenc, H264, Some(0), 5).0, "preset=p5 rc=vbr cq=1");
        assert_eq!(
            set(VideoToolbox, H264, Some(0), 5).0,
            "global_quality=11682 allow_sw=0"
        );
        // ProRes has a profile, not a quality.
        assert_eq!(
            set(VideoToolbox, ProRes, None, 2).0,
            "profile=hq allow_sw=0"
        );
    }

    #[test]
    fn nv12_interleaves_the_chroma_planes() {
        let mut source = frame::Video::new(Pixel::YUV420P, 4, 2);
        let mut target = frame::Video::new(Pixel::NV12, 4, 2);
        for x in 0..4 {
            source.data_mut(0)[x] = x as u8;
            let stride = source.stride(0);
            source.data_mut(0)[stride + x] = 10 + x as u8;
        }
        source.data_mut(1)[..2].copy_from_slice(&[100, 101]);
        source.data_mut(2)[..2].copy_from_slice(&[200, 201]);
        convert(&source, &mut target).unwrap();
        assert_eq!(&target.data(0)[..4], &[0, 1, 2, 3]);
        assert_eq!(&target.data(0)[target.stride(0)..][..4], &[10, 11, 12, 13]);
        assert_eq!(&target.data(1)[..4], &[100, 200, 101, 201]);
    }
}
