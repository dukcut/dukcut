//! What dukcut needs to know about a media file. Filled in by `dukcut-media`.

use serde::Serialize;

use crate::{FrameRate, Time};

#[derive(Clone, Debug, Serialize)]
pub struct MediaInfo {
    pub duration: Time,
    /// A single image rather than moving video.
    pub still: bool,
    pub video: Option<VideoStreamInfo>,
    pub audio: Option<AudioStreamInfo>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VideoStreamInfo {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub pixel_format: String,
    pub color: VideoColor,
}

/// What a video stream's numbers mean, as dukcut reads them. Names are
/// FFmpeg's (`bt709`, `smpte170m`, `bt2020nc`, `smpte2084`, ...).
#[derive(Clone, Debug, Default, Serialize)]
pub struct VideoColor {
    /// Y'CbCr matrix, or `gbr` for R'G'B' pictures.
    pub matrix: String,
    /// `limited` or `full`.
    pub range: String,
    pub primaries: String,
    pub transfer: String,
    pub bit_depth: u32,
    /// `pq` or `hlg` for HDR, which is tone mapped to SDR when rendered.
    pub hdr: Option<String>,
    /// Which of `matrix`, `range`, `primaries` and `transfer` the file does
    /// not say and dukcut assumed.
    pub assumed: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AudioStreamInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
}
