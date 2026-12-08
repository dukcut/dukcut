//! Timeline model shared by every dukcut crate.

pub mod beats;
pub mod caption;
pub mod cube;
pub mod cues;
pub mod describe;
pub mod diff;
pub mod edit;
pub mod marker;
pub mod media;
pub mod motion;
pub mod path;
pub mod project;
pub mod remote;
pub mod sequence;
pub mod sha256;
pub mod speakers;
pub mod srt;
pub mod sync;
pub mod template;
pub mod templates;
pub mod time;
pub mod timeline;
pub mod transcript;
pub mod words;

pub use media::{
    AudioStreamInfo, MediaInfo, SequenceInfo, Unreadable, VideoColor, VideoStreamInfo,
};
pub use project::{Fit, Project, Scale, TrackKind};
pub use time::{FrameRate, Time};
pub use timeline::{
    Clip, Entering, Font, Hears, Issue, Media, Playing, SoundShape, Source, Timeline, Track,
    Visualizer, font_dirs, font_is_path, resolve,
};
