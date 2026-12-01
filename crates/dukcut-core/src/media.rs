//! What dukcut needs to know about a media file. Filled in by `dukcut-media`.

use schemars::JsonSchema;
use serde::Serialize;

use crate::{FrameRate, Time};

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MediaInfo {
    pub duration: Time,
    /// A single image rather than moving video.
    pub still: bool,
    pub video: Option<VideoStreamInfo>,
    /// The main audio stream: the one a clip plays unless its
    /// `audio.stream` names another.
    pub audio: Option<AudioStreamInfo>,
    /// Every audio stream of the file, in its order, when it has more than
    /// one (a second language, a commentary, a screen recorder's microphone
    /// apart from the desktop sound); empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_streams: Vec<AudioStreamInfo>,
    /// A numbered image sequence (a path with `%04d`) rather than one
    /// file. `duration` is its frames at `video.fps`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<SequenceInfo>,
}

/// The files of an image sequence.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SequenceInfo {
    /// The number of its first file, the lowest one present.
    pub first: u64,
    /// How many files, numbered one after the other from `first`.
    pub frames: u64,
}

impl MediaInfo {
    /// A sequence's info played at `fps`: its duration and frame rate.
    pub fn at_rate(mut self, fps: FrameRate) -> Self {
        if let (Some(sequence), Some(video)) = (&self.sequence, &mut self.video) {
            self.duration = fps.frame_time(sequence.frames as i64);
            video.fps = fps;
        }
        self
    }
}

/// Why a media file could not be read, as `resolve` reports it: an issue
/// `code` (`asset_unreadable` when `None`), what went wrong, and what to
/// do about it.
#[derive(Clone, Debug, Default)]
pub struct Unreadable {
    pub code: Option<&'static str>,
    pub message: String,
    pub hint: Option<String>,
}

impl From<String> for Unreadable {
    fn from(message: String) -> Self {
        Unreadable {
            message,
            ..Default::default()
        }
    }
}

impl From<&str> for Unreadable {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct VideoStreamInfo {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub pixel_format: String,
    pub color: VideoColor,
    /// Degrees clockwise (0, 90, 180 or 270) the stored pictures are turned
    /// to be shown upright, as the file's display matrix (or `rotate` tag)
    /// asks: phones store portrait video this way. dukcut turns them, and
    /// `width` and `height` are those of the picture shown.
    #[schemars(extend("enum" = [0, 90, 180, 270]))]
    pub rotation: u32,
    /// Whether the pictures are also mirrored left to right, before the
    /// rotation.
    pub mirrored: bool,
    /// The file asks for a turn other than quarter turns and mirrors,
    /// which dukcut does not do: the pictures are drawn as stored.
    pub rotation_ignored: bool,
    /// Frames come at irregular times (a variable frame rate), as screen
    /// recorders and phones write them; `fps` is then their average.
    /// dukcut shows each frame from its own time, so picture and sound
    /// stay in sync, repeating or dropping frames to fit the output's rate.
    /// Animated GIF, PNG and WebP are timed frame by frame by design and
    /// are not reported.
    pub variable_frame_rate: bool,
    /// The pictures have transparency (an alpha channel: ProRes 4444, PNG,
    /// QuickTime Animation, GIF, VP8 or VP9 with alpha), which dukcut
    /// keeps: what is clear shows the tracks beneath.
    pub alpha: bool,
    /// The file has transparency this dukcut cannot decode (VP8 or VP9
    /// alpha, without libvpx's decoder): the pictures are drawn opaque.
    pub alpha_undecodable: bool,
}

/// What a video stream's numbers mean, as dukcut reads them. Names are
/// FFmpeg's (`bt709`, `smpte170m`, `bt2020nc`, `smpte2084`, ...).
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct VideoColor {
    /// Y'CbCr matrix, or `gbr` for R'G'B' pictures.
    pub matrix: String,
    /// `limited` or `full`.
    #[schemars(extend("enum" = ["limited", "full"]))]
    pub range: String,
    pub primaries: String,
    pub transfer: String,
    pub bit_depth: u32,
    /// `pq` or `hlg` for HDR, which is tone mapped to SDR when rendered.
    #[schemars(extend("enum" = ["pq", "hlg", null]))]
    pub hdr: Option<String>,
    /// Which of `matrix`, `range`, `primaries` and `transfer` the file does
    /// not say and dukcut assumed.
    #[schemars(extend("items" = {"enum": ["matrix", "range", "primaries", "transfer"]}))]
    pub assumed: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct AudioStreamInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    /// Its number among the file's audio streams, from 1: what a clip's
    /// `audio.stream` names it by.
    pub stream: u32,
    /// The channel layout the file names, as FFmpeg names it (`mono`,
    /// `stereo`, `5.1`, `5.1(side)`, `7.1`, ...); `None` when the file
    /// names none, as field recorders often write channels that are each
    /// a microphone of their own.
    pub layout: Option<String>,
    /// What each channel is, in order, as FFmpeg names them (`FL`, `FR`,
    /// `FC`, `LFE`, `BL`, `BR`, `SL`, `SR`, ...); empty when the file
    /// names no layout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channel_names: Vec<String>,
}

impl MediaInfo {
    /// The audio stream `number` (from 1) of the file, or its main one.
    pub fn audio_stream(&self, number: Option<u32>) -> Option<&AudioStreamInfo> {
        match number {
            None => self.audio.as_ref(),
            Some(number) if self.audio_streams.is_empty() => {
                self.audio.as_ref().filter(|_| number == 1)
            }
            Some(number) => self.audio_streams.get((number as usize).checked_sub(1)?),
        }
    }

    /// How many audio streams the file has.
    pub fn audio_stream_count(&self) -> usize {
        self.audio_streams.len().max(self.audio.is_some() as usize)
    }
}
