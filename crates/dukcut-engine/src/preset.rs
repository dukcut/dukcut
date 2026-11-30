//! Export presets: where a video goes, the encoder settings that suit it
//! and the limits of the platform.
//!
//! A preset only chooses values of settings that exist already (codec,
//! quality, audio bit rate, loudness target). Explicit flags win over it,
//! and so does the project's own `output.loudness`.

use std::path::Path;

use dukcut_core::Timeline;
use dukcut_core::project::Limiter;
use dukcut_media::{EncodeOptions, VideoCodec};
use schemars::JsonSchema;
use serde::Serialize;

/// Where a video goes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Preset {
    /// What `--for` takes.
    pub name: &'static str,
    pub description: &'static str,
    /// Video codec.
    #[schemars(with = "String")]
    #[serde(serialize_with = "codec_name")]
    pub codec: VideoCodec,
    /// File extensions the platform takes the codec in.
    pub extensions: &'static [&'static str],
    /// Constant quality of the encoder, lower is better.
    pub crf: u8,
    /// Bit rate of the AAC sound, in bits per second.
    pub audio_bitrate: usize,
    /// Integrated loudness the mix is brought to when the project sets
    /// none, in LUFS.
    pub loudness: f64,
    /// Width and height of the picture the platform shows, as a ratio;
    /// `None` when it shows any.
    pub aspect: Option<[u32; 2]>,
    /// Longest video it takes, in seconds.
    pub max_duration: Option<f64>,
    /// Highest frame rate it plays.
    pub max_fps: Option<f64>,
    /// Largest picture it keeps, `[width, height]` in either orientation;
    /// larger is scaled down on upload.
    pub max_size: Option<[u32; 2]>,
}

fn codec_name<S: serde::Serializer>(codec: &VideoCodec, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(codec.name())
}

const MP4: &[&str] = &["mp4", "mov", "m4v"];

/// Every preset, in the order they are listed.
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "youtube",
        description: "YouTube: 16:9, high quality since YouTube encodes it again",
        codec: VideoCodec::H264,
        extensions: MP4,
        crf: 18,
        audio_bitrate: 384_000,
        loudness: -14.0,
        aspect: Some([16, 9]),
        max_duration: Some(12.0 * 3600.0),
        max_fps: Some(60.0),
        max_size: Some([7680, 4320]),
    },
    Preset {
        name: "shorts",
        description: "YouTube Shorts: 9:16, up to 3 minutes",
        codec: VideoCodec::H264,
        extensions: MP4,
        crf: 20,
        audio_bitrate: 192_000,
        loudness: -14.0,
        aspect: Some([9, 16]),
        max_duration: Some(180.0),
        max_fps: Some(60.0),
        max_size: None,
    },
    Preset {
        name: "tiktok",
        description: "TikTok: 9:16, up to 10 minutes",
        codec: VideoCodec::H264,
        extensions: MP4,
        crf: 20,
        audio_bitrate: 192_000,
        loudness: -14.0,
        aspect: Some([9, 16]),
        max_duration: Some(600.0),
        max_fps: Some(60.0),
        max_size: None,
    },
    Preset {
        name: "reels",
        description: "Instagram Reels: 9:16 at 1080x1920, up to 3 minutes",
        codec: VideoCodec::H264,
        extensions: MP4,
        crf: 20,
        audio_bitrate: 192_000,
        loudness: -14.0,
        aspect: Some([9, 16]),
        max_duration: Some(180.0),
        max_fps: Some(60.0),
        max_size: Some([1080, 1920]),
    },
    Preset {
        name: "x",
        description: "X (Twitter): any aspect, up to 2 minutes 20 seconds",
        codec: VideoCodec::H264,
        extensions: MP4,
        crf: 20,
        audio_bitrate: 192_000,
        loudness: -14.0,
        aspect: None,
        max_duration: Some(140.0),
        max_fps: Some(60.0),
        max_size: Some([1920, 1200]),
    },
];

/// The preset named `name`.
pub fn find(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.name == name)
}

/// The names of every preset, comma-separated, for messages that list them.
pub fn names() -> String {
    let names: Vec<&str> = PRESETS.iter().map(|preset| preset.name).collect();
    names.join(", ")
}

impl Preset {
    /// `encode` with the preset's settings where it leaves them open: its
    /// codec unless one is given, its quality unless `crf` is given, and
    /// its sound bit rate. Fails when `output` is not a file the preset's
    /// codec goes into and no codec was given.
    pub fn encode(&self, output: &Path, encode: &EncodeOptions) -> Result<EncodeOptions, String> {
        let mut encode = encode.clone();
        if encode.codec.is_none() {
            let extension = output
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_lowercase)
                .unwrap_or_default();
            if !self.extensions.contains(&extension.as_str()) {
                return Err(format!(
                    "--for {} renders {} into .{}; {} is not one",
                    self.name,
                    self.codec.name(),
                    self.extensions.join(", ."),
                    output.display()
                ));
            }
            encode.codec = Some(self.codec);
        }
        // Quality is on each codec's own scale.
        if encode.codec == Some(self.codec) {
            encode.crf = encode.crf.or(Some(self.crf));
        }
        encode.audio_bitrate = self.audio_bitrate;
        Ok(encode)
    }

    /// `timeline` with the preset's loudness target, when the project
    /// sets none, and the limiter that goes with one.
    pub fn apply(&self, timeline: &mut Timeline) {
        if timeline.loudness.is_none() {
            timeline.loudness = Some(self.loudness);
            timeline.limiter.get_or_insert_with(Limiter::default);
        }
    }
}
