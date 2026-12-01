//! What a render tells whoever watches it while it goes: its plan, its
//! stages, the frames done, notes, and whether to stop. Watching changes
//! nothing a render makes.

use std::fmt;
use std::path::{Path, PathBuf};

/// What a render will do, settled before any frame is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Frames of the output.
    pub frames: i64,
    /// Of `frames`, those to draw and encode, taken from the cache, and
    /// copied from a source untouched.
    pub encode_frames: i64,
    pub cached_frames: i64,
    pub copied_frames: i64,
    /// Pieces to encode, and pieces the cache already holds; both 0 when
    /// the output is written in one pass.
    pub pieces: usize,
    pub cached_pieces: usize,
    /// Pieces encoded at once.
    pub workers: usize,
    /// Written in one pass rather than assembled from pieces.
    pub one_pass: bool,
    /// The sound: `None` when there is none, else whether the cache holds it.
    pub sound_cached: Option<bool>,
}

/// A part of a render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Working out what to copy, what the cache holds and what to encode.
    Preparing,
    /// Encoding the pieces the cache lacks (and the sound, alongside).
    Pieces,
    /// Writing the whole output in one pass.
    Encoding,
    /// Writing a file of sound alone.
    Sound,
    /// Putting the file together from pieces and copied stretches.
    Assembling,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Preparing => "preparing",
            Stage::Pieces => "pieces",
            Stage::Encoding => "encoding",
            Stage::Sound => "sound",
            Stage::Assembling => "assembling",
        }
    }
}

/// Whoever watches a render. Every method may be called from any of its
/// threads, the frame counts from many at once, so they must be cheap.
pub trait Watch: Send + Sync {
    fn plan(&self, _plan: &Plan) {}
    fn stage(&self, _stage: Stage) {}
    /// `frames` more output frames are done: drawn and encoded when
    /// `encoded`, else taken as they were (from the cache or a source).
    fn frames(&self, _frames: i64, _encoded: bool) {}
    /// Something worth saying now, such as which encoder was chosen.
    fn note(&self, _note: &str) {}
    /// Whether to stop as soon as it can.
    fn cancelled(&self) -> bool {
        false
    }
}

/// Watches nothing.
pub struct Unwatched;

impl Watch for Unwatched {}

/// Only asks whether to stop: for work whose frames are counted elsewhere.
pub(crate) struct StopOnly<'a>(pub &'a dyn Watch);

impl Watch for StopOnly<'_> {
    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }
}

/// The error of a render stopped because its watcher asked.
#[derive(Debug)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Fails with [`Cancelled`] when `watch` asks to stop.
pub(crate) fn check(watch: &dyn Watch) -> anyhow::Result<()> {
    match watch.cancelled() {
        true => Err(Cancelled.into()),
        false => Ok(()),
    }
}

/// Where a render writes before it is complete: beside `output`, hidden,
/// with the same extension (which picks the container), so only a finished
/// file ever carries the final name. `None` for an output that is not a
/// plain file (a device, a pipe), which is written in place.
pub(crate) fn partial(output: &Path) -> Option<PathBuf> {
    if std::fs::metadata(output).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let stem = output.file_stem()?.to_string_lossy();
    let mut name = format!(".{stem}.{}.partial", std::process::id());
    if let Some(extension) = output.extension() {
        name.push('.');
        name.push_str(&extension.to_string_lossy());
    }
    Some(output.with_file_name(name))
}
