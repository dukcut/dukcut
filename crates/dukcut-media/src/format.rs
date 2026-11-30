//! What an output file holds, chosen from its extension and `--codec`, and
//! which encoders this FFmpeg build has to write it.

use std::fmt;
use std::path::Path;

use anyhow::Result;
use ffmpeg_next as ffmpeg;

use crate::EncodeOptions;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    H264,
    Hevc,
    ProRes,
    Vp9,
    Av1,
    Gif,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    Aac,
    Opus,
    Vorbis,
    Mp3,
    Flac,
    /// 24-bit PCM (WAV, and ProRes in QuickTime).
    Pcm,
}

/// ProRes flavours, from smallest to best: four of ProRes 422, then 4444.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProresProfile {
    Proxy,
    Lt,
    Standard,
    #[default]
    Hq,
    /// ProRes 4444: full-resolution chroma, and the only profile that
    /// holds transparency, which it does for a transparent project.
    P4444,
}

/// What [`output_format`] decided an output file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    /// Video, with `audio` when the timeline has sound.
    Video {
        codec: VideoCodec,
        audio: Option<AudioCodec>,
    },
    /// Only the mix.
    Audio(AudioCodec),
}

/// Every video codec, in the order `--codec` lists them.
pub const VIDEO_CODECS: [VideoCodec; 6] = [
    VideoCodec::H264,
    VideoCodec::Hevc,
    VideoCodec::ProRes,
    VideoCodec::Vp9,
    VideoCodec::Av1,
    VideoCodec::Gif,
];

impl VideoCodec {
    /// The name `--codec` takes.
    pub fn name(self) -> &'static str {
        match self {
            VideoCodec::H264 => "h264",
            VideoCodec::Hevc => "hevc",
            VideoCodec::ProRes => "prores",
            VideoCodec::Vp9 => "vp9",
            VideoCodec::Av1 => "av1",
            VideoCodec::Gif => "gif",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let name = match name.as_str() {
            "h265" | "x265" => "hevc",
            "x264" | "avc" => "h264",
            other => other,
        };
        VIDEO_CODECS.into_iter().find(|codec| codec.name() == name)
    }

    /// FFmpeg encoders that can write it, in order of preference.
    fn encoders(self) -> &'static [&'static str] {
        match self {
            VideoCodec::H264 => &["libx264"],
            VideoCodec::Hevc => &["libx265"],
            VideoCodec::ProRes => &["prores_ks"],
            VideoCodec::Vp9 => &["libvpx-vp9"],
            VideoCodec::Av1 => &["libsvtav1", "libaom-av1"],
            VideoCodec::Gif => &["gif"],
        }
    }

    /// The software encoders dukcut looks for, in order of preference.
    pub fn software_encoders(self) -> &'static [&'static str] {
        self.encoders()
    }

    /// The encoder this build uses for it, if it has one.
    pub fn encoder(self) -> Option<&'static str> {
        find_encoder(self.encoders())
    }

    /// Whether it can hold transparency: ProRes (4444) and VP9.
    pub fn holds_alpha(self) -> bool {
        matches!(self, VideoCodec::ProRes | VideoCodec::Vp9)
    }

    /// CRF when `--crf` is not given; `None` for codecs without one.
    pub(crate) fn default_crf(self) -> Option<u8> {
        match self {
            VideoCodec::H264 => Some(23),
            VideoCodec::Hevc => Some(28),
            VideoCodec::Vp9 => Some(33),
            VideoCodec::Av1 => Some(35),
            VideoCodec::ProRes | VideoCodec::Gif => None,
        }
    }

    /// Highest CRF the encoder takes.
    pub(crate) fn max_crf(self) -> u8 {
        match self {
            VideoCodec::H264 | VideoCodec::Hevc => 51,
            _ => 63,
        }
    }
}

impl fmt::Display for VideoCodec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl AudioCodec {
    pub fn name(self) -> &'static str {
        match self {
            AudioCodec::Aac => "aac",
            AudioCodec::Opus => "opus",
            AudioCodec::Vorbis => "vorbis",
            AudioCodec::Mp3 => "mp3",
            AudioCodec::Flac => "flac",
            AudioCodec::Pcm => "pcm",
        }
    }

    fn encoders(self) -> &'static [&'static str] {
        match self {
            AudioCodec::Aac => &["aac"],
            AudioCodec::Opus => &["libopus"],
            AudioCodec::Vorbis => &["libvorbis"],
            AudioCodec::Mp3 => &["libmp3lame"],
            AudioCodec::Flac => &["flac"],
            AudioCodec::Pcm => &["pcm_s24le"],
        }
    }

    pub fn encoder(self) -> Option<&'static str> {
        find_encoder(self.encoders())
    }
}

impl ProresProfile {
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "proxy" => Some(ProresProfile::Proxy),
            "lt" => Some(ProresProfile::Lt),
            "standard" => Some(ProresProfile::Standard),
            "hq" => Some(ProresProfile::Hq),
            "4444" => Some(ProresProfile::P4444),
            _ => None,
        }
    }

    /// The name `prores_ks` takes for its `profile` option.
    pub(crate) fn name(self) -> &'static str {
        match self {
            ProresProfile::Proxy => "proxy",
            ProresProfile::Lt => "lt",
            ProresProfile::Standard => "standard",
            ProresProfile::Hq => "hq",
            ProresProfile::P4444 => "4444",
        }
    }
}

fn find_encoder(names: &[&'static str]) -> Option<&'static str> {
    crate::init();
    names
        .iter()
        .copied()
        .find(|name| ffmpeg::encoder::find_by_name(name).is_some())
}

/// The `--codec` names and audio formats this build can write, e.g.
/// `"video: h264, prores, gif; audio only: .wav, .flac, .m4a"`.
pub fn available_codecs() -> String {
    let video: Vec<&str> = VIDEO_CODECS
        .into_iter()
        .filter(|codec| codec.encoder().is_some())
        .map(VideoCodec::name)
        .collect();
    let audio: Vec<&str> = AUDIO_ONLY
        .iter()
        .filter(|(_, codec)| codec.encoder().is_some())
        .map(|(extension, _)| *extension)
        .collect();
    let audio: Vec<String> = audio.iter().map(|e| format!(".{e}")).collect();
    format!(
        "video: {}; audio only: {}",
        video.join(", "),
        audio.join(", ")
    )
}

/// Extensions that make an audio-only file.
const AUDIO_ONLY: [(&str, AudioCodec); 6] = [
    ("wav", AudioCodec::Pcm),
    ("flac", AudioCodec::Flac),
    ("m4a", AudioCodec::Aac),
    ("mp3", AudioCodec::Mp3),
    ("opus", AudioCodec::Opus),
    ("ogg", AudioCodec::Vorbis),
];

/// Video containers: the codecs each takes, the first being the default.
fn container(extension: &str) -> Option<&'static [VideoCodec]> {
    use VideoCodec::*;
    Some(match extension {
        "mp4" => &[H264, Hevc, Av1],
        "m4v" => &[H264],
        "mov" => &[H264, Hevc, ProRes],
        "mkv" => &[H264, Hevc, ProRes, Vp9, Av1],
        "webm" => &[Vp9, Av1],
        "gif" => &[Gif],
        _ => return None,
    })
}

/// Decides what to write to `path`, from its extension and the codec asked
/// for in `options`, and checks that this build can write it and that the
/// options make sense for it. Nothing is created.
pub fn output_format(path: &Path, options: &EncodeOptions) -> Result<OutputFormat> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let missing = |what: String| {
        anyhow::anyhow!(
            "this dukcut's FFmpeg has no {what}; it can write {}",
            available_codecs()
        )
    };

    if let Some((_, audio)) = AUDIO_ONLY.iter().find(|(e, _)| *e == extension) {
        anyhow::ensure!(
            options.codec.is_none(),
            ".{extension} holds only sound; --codec picks a video codec"
        );
        anyhow::ensure!(
            options.crf.is_none()
                && options.preset.is_none()
                && options.keyframe_interval.is_none()
                && options.profile.is_none()
                && options.width.is_none()
                && options.fps.is_none(),
            ".{extension} holds only sound; video options do not apply to it"
        );
        audio.encoder().ok_or_else(|| {
            missing(format!(
                "{} encoder ({})",
                audio.name(),
                audio.encoders().join(" or ")
            ))
        })?;
        return Ok(OutputFormat::Audio(*audio));
    }

    // Any other extension is left to FFmpeg's guess, with H.264 as before.
    let codecs = container(&extension).unwrap_or(&[VideoCodec::H264]);
    // A transparent picture goes into the first codec of the container
    // that keeps transparency.
    let codec = match options.alpha {
        true => options
            .codec
            .or_else(|| codecs.iter().copied().find(|codec| codec.holds_alpha())),
        false => options.codec,
    }
    .unwrap_or(codecs[0]);
    if options.alpha && !codec.holds_alpha() {
        anyhow::bail!(
            "the project's background is transparent, which {codec} in a .{extension} file cannot hold; render to a .mov (ProRes 4444), a .webm (VP9 with alpha) or a PNG with dukcut frame, or give output.background a color"
        );
    }
    if options.alpha && options.profile.is_some_and(|p| p != ProresProfile::P4444) {
        anyhow::bail!(
            "the project's background is transparent, which only ProRes 4444 holds; leave out --profile, or give output.background a color"
        );
    }
    if !codecs.contains(&codec) {
        let fits: Vec<String> = ["mp4", "mov", "mkv", "webm", "gif"]
            .into_iter()
            .filter(|e| container(e).is_some_and(|c| c.contains(&codec)))
            .map(|e| format!(".{e}"))
            .collect();
        let here: Vec<&str> = codecs.iter().map(|c| c.name()).collect();
        anyhow::bail!(
            "{codec} cannot go in a .{extension} file, which takes {}; use {} for {codec}",
            here.join(", "),
            fits.join(" or ")
        );
    }
    codec.encoder().ok_or_else(|| {
        missing(format!(
            "{codec} encoder ({})",
            codec.encoders().join(" or ")
        ))
    })?;
    check_options(codec, options)?;

    let audio = match (codec, extension.as_str()) {
        (VideoCodec::Gif, _) => None,
        (VideoCodec::ProRes, "mov") => Some(AudioCodec::Pcm),
        (_, "webm") => Some(
            [AudioCodec::Opus, AudioCodec::Vorbis]
                .into_iter()
                .find(|codec| codec.encoder().is_some())
                .ok_or_else(|| missing("Opus or Vorbis encoder for WebM sound".into()))?,
        ),
        _ => Some(AudioCodec::Aac),
    };
    Ok(OutputFormat::Video { codec, audio })
}

/// Refuses options the codec has no use for, and values it would reject.
fn check_options(codec: VideoCodec, options: &EncodeOptions) -> Result<()> {
    let refuse =
        |option: &str, instead: &str| anyhow::anyhow!("{codec} output takes no {option}{instead}");
    if let Some(hardware) = options.hardware {
        anyhow::ensure!(
            hardware.encoder(codec).is_some(),
            "{hardware} has no {codec} encoder; leave --encoder out to encode {codec} in software"
        );
    }
    if let Some(crf) = options.crf {
        match codec.default_crf() {
            None => {
                let instead = match codec {
                    VideoCodec::ProRes => {
                        "; pick a --profile (proxy, lt, standard, hq, 4444) instead"
                    }
                    _ => "; use --width and --fps to make it smaller",
                };
                return Err(refuse("--crf", instead));
            }
            Some(_) => anyhow::ensure!(
                crf <= codec.max_crf(),
                "--crf for {codec} goes from 0 to {}",
                codec.max_crf()
            ),
        }
    }
    if let Some(preset) = &options.preset {
        anyhow::ensure!(codec.default_crf().is_some(), refuse("--preset", ""));
        anyhow::ensure!(
            PRESETS.contains(&preset.as_str()),
            "unknown --preset {preset:?}; expected one of {}",
            PRESETS.join(", ")
        );
    }
    if options.keyframe_interval.is_some() {
        anyhow::ensure!(
            codec.default_crf().is_some(),
            refuse("--keyint", " (every frame of it stands alone)")
        );
    }
    if options.profile.is_some() {
        anyhow::ensure!(
            codec == VideoCodec::ProRes,
            refuse("--profile", " (only ProRes has one)")
        );
    }
    if options.width.is_some() || options.fps.is_some() {
        anyhow::ensure!(
            codec == VideoCodec::Gif,
            "--width and --fps only apply to GIF output; a video takes its size and rate from the project's output"
        );
    }
    Ok(())
}

/// The x264 preset names, which every codec with a `--preset` takes.
pub(crate) const PRESETS: [&str; 10] = [
    "ultrafast",
    "superfast",
    "veryfast",
    "faster",
    "fast",
    "medium",
    "slow",
    "slower",
    "veryslow",
    "placebo",
];

/// How far along [`PRESETS`] a name is: 0 for `ultrafast`, 9 for `placebo`.
pub(crate) fn preset_rank(preset: &str) -> usize {
    PRESETS.iter().position(|p| *p == preset).unwrap_or(2)
}
