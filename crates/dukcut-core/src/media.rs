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
}

#[derive(Clone, Debug, Serialize)]
pub struct AudioStreamInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
}
