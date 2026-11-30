//! Chapters and tags of a media file: written into an output before its
//! header, read back from any file.

use std::path::Path;

use anyhow::Result;
use dukcut_core::Time;
use dukcut_core::time::FLICKS_PER_SECOND;
use ffmpeg_next as ffmpeg;

/// What a file says about itself besides its streams. Empty labels write
/// nothing, so a file without them is byte for byte what it was before
/// they existed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Labels {
    pub chapters: Vec<Chapter>,
    /// Container tags by FFmpeg's names (`title`, `artist`, …), in the
    /// order they are written.
    pub tags: Vec<(String, String)>,
}

impl Labels {
    pub fn is_empty(&self) -> bool {
        self.chapters.is_empty() && self.tags.is_empty()
    }

    /// Puts the labels into `output`, which must not have written its
    /// header yet. A container that cannot hold chapters or tags leaves
    /// them out.
    pub(crate) fn apply(&self, output: &mut ffmpeg::format::context::Output) -> Result<()> {
        if !self.tags.is_empty() {
            let mut tags = ffmpeg::Dictionary::new();
            for (name, value) in &self.tags {
                tags.set(name, value);
            }
            output.set_metadata(tags);
        }
        for (index, chapter) in self.chapters.iter().enumerate() {
            output.add_chapter(
                index as i64 + 1,
                ffmpeg::Rational::new(1, FLICKS_PER_SECOND as i32),
                chapter.start.0,
                chapter.end.0,
                &chapter.title,
            )?;
        }
        Ok(())
    }
}

/// A chapter of a file: from `start` to `end`, titled.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// From the start of the file.
    pub start: Time,
    pub end: Time,
    pub title: String,
}

/// The chapters and container tags of the file at `path`, in the file's
/// order. Tags FFmpeg itself writes (`encoder`, the brands of an MP4) are
/// among them.
pub fn labels(path: impl AsRef<Path>) -> Result<Labels> {
    crate::init();
    let input = ffmpeg::format::input(path.as_ref())?;
    let chapters = input
        .chapters()
        .map(|chapter| {
            let base = chapter.time_base();
            let time = |ts| Time::from_timebase(ts, base.numerator(), base.denominator());
            Chapter {
                start: time(chapter.start()),
                end: time(chapter.end()),
                title: chapter.metadata().get("title").unwrap_or("").to_string(),
            }
        })
        .collect();
    let tags = input
        .metadata()
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    Ok(Labels { chapters, tags })
}
