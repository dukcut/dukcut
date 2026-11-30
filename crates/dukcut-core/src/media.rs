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
    pub audio: Option<AudioStreamInfo>,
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

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AudioStreamInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
}
