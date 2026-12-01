//! Media I/O on top of the FFmpeg libraries.

mod alpha;
mod audio;
mod color;
mod copy;
mod format;
mod gif;
mod hardware;
mod labels;
mod orient;
mod probe;
mod rate;
mod sequence;
pub mod svg;
#[doc(hidden)]
pub mod testing;
mod video;
mod webp;
mod writer;

pub use audio::{AudioReader, ReverseAudioReader, Tap};
pub use copy::{CopySource, PacketInfo, ParameterSets, SoundPackets};
pub use ffmpeg_next::Packet;
pub use ffmpeg_next::frame::Video as VideoFrame;
pub use format::{
    AudioCodec, OutputFormat, ProresProfile, VIDEO_CODECS, VideoCodec, available_codecs,
    output_format,
};
pub use gif::GifWriter;
pub use hardware::{
    ChosenEncoder, EncoderChoice, EncoderStatus, HARDWARE, Hardware, choose_encoder,
    hardware_encoders, probe_hardware,
};
pub use labels::{Chapter, Labels, labels};
pub use orient::Orientation;
pub use probe::probe;
pub use sequence::{ReadError, identity as sequence_identity};
pub use video::{Around, VideoReader, alpha_plane};
pub use writer::{AudioWriter, EncodeOptions, Writer, pcm24};

use dukcut_core::Time;
use ffmpeg_next as ffmpeg;

fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        ffmpeg::init().expect("FFmpeg failed to initialize");
        ffmpeg::log::set_level(ffmpeg::log::Level::Error);
    });
}

/// Opens `path` for reading: a file, or the numbered image sequence it
/// names (`frames/shot_%04d.png`) from file number `first`, at `rate`
/// frames per second, when `sequence` is given.
fn open_input(
    path: &std::path::Path,
    sequence: Option<(u64, dukcut_core::FrameRate)>,
) -> Result<ffmpeg::format::context::Input, ffmpeg::Error> {
    match sequence {
        None => ffmpeg::format::input(path),
        Some((first, rate)) => {
            let mut options = ffmpeg::Dictionary::new();
            options.set("pattern_type", "sequence");
            options.set("start_number", &first.to_string());
            options.set("framerate", &format!("{}/{}", rate.num, rate.den));
            ffmpeg::format::input_with_dictionary(path, options)
        }
    }
}

/// Timeline of one stream: converts its timestamps to time since the stream began.
#[derive(Clone, Copy)]
struct Clock {
    time_base: ffmpeg::Rational,
    start: i64,
}

impl Clock {
    fn of(stream: &ffmpeg::Stream) -> Self {
        let start = stream.start_time();
        Clock {
            time_base: stream.time_base(),
            start: if start == ffmpeg::ffi::AV_NOPTS_VALUE {
                0
            } else {
                start
            },
        }
    }

    fn time(&self, timestamp: Option<i64>) -> Option<Time> {
        Some(Time::from_timebase(
            timestamp? - self.start,
            self.time_base.numerator(),
            self.time_base.denominator(),
        ))
    }
}

/// Moves `input` to the last keyframe at or before `time`.
fn seek(input: &mut ffmpeg::format::context::Input, time: Time) -> Result<(), ffmpeg::Error> {
    let container_start = unsafe { (*input.as_ptr()).start_time };
    let offset = if container_start == ffmpeg::ffi::AV_NOPTS_VALUE {
        0
    } else {
        container_start
    };
    let target = (time.as_secs_f64() * ffmpeg::ffi::AV_TIME_BASE as f64) as i64 + offset;
    input.seek(target, ..target)
}
