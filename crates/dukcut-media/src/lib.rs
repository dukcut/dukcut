//! Media I/O on top of the FFmpeg libraries.

mod reader;
mod writer;

pub use ffmpeg_next::frame::Video as VideoFrame;
pub use reader::{VideoInfo, VideoReader};
pub use writer::{EncodeOptions, VideoWriter};

fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        ffmpeg_next::init().expect("FFmpeg failed to initialize");
        ffmpeg_next::log::set_level(ffmpeg_next::log::Level::Error);
    });
}
