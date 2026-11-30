//! Numbered image sequences (`frames/shot_%04d.png`) read as video.
//!
//! The files are found here, from the directory listing: the sequence
//! starts at the lowest number present and must go on without a gap, and
//! every file must have the size of the first (read from its header, so
//! checking a long 4K sequence stays cheap). They are then read through
//! FFmpeg's `image2` demuxer at the sequence's rate, so each frame goes
//! through the same decoders and colour and alpha conversion as a single
//! picture: one decode per frame, read in order, which is what a piece
//! worker does anyway.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dukcut_core::sequence::Pattern;

/// The files of a sequence, in order.
pub struct Sequence {
    /// The number of the first file.
    pub first: u64,
    pub files: Vec<PathBuf>,
}

/// Why a sequence or an animation cannot be read: an issue code with a
/// message and a hint, which `resolve` reports as they are.
#[derive(Debug)]
pub struct ReadError {
    /// `sequence_gap`, `sequence_unreadable` or `animation_undecodable`.
    pub code: &'static str,
    pub message: String,
    pub hint: String,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ReadError {}

fn unreadable(message: String, hint: &str) -> ReadError {
    ReadError {
        code: "sequence_unreadable",
        message,
        hint: hint.to_string(),
    }
}

/// The pattern of `path`, when it names a sequence.
pub(crate) fn pattern(path: &Path) -> Option<Pattern> {
    Pattern::parse(path.file_name()?.to_str()?)
}

/// The files the sequence `path` names, checked to run on without a gap
/// and to share one size.
pub fn find(path: &Path) -> Result<Sequence, ReadError> {
    let pattern = pattern(path).ok_or_else(|| {
        unreadable(
            format!("{} names no sequence", path.display()),
            "write the frame number as %d, or %04d for 4 padded digits",
        )
    })?;
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let entries = std::fs::read_dir(&directory).map_err(|error| {
        unreadable(
            format!("cannot list {}: {error}", directory.display()),
            "paths are relative to the project file",
        )
    })?;
    let mut numbers: Vec<u64> = entries
        .filter_map(|entry| pattern.number(entry.ok()?.file_name().to_str()?))
        .collect();
    numbers.sort_unstable();
    let (Some(&first), Some(&last)) = (numbers.first(), numbers.last()) else {
        return Err(unreadable(
            format!(
                "no file in {} is named like {}",
                directory.display(),
                pattern.name(1)
            ),
            "check the folder and the padding: %04d names shot_0001.png, %d names shot_1.png",
        ));
    };
    if let Some(pair) = numbers.windows(2).find(|pair| pair[1] != pair[0] + 1) {
        return Err(ReadError {
            code: "sequence_gap",
            message: format!(
                "{} is missing: the files run from {} to {}, with a gap after {}",
                pattern.name(pair[0] + 1),
                pattern.name(first),
                pattern.name(last),
                pattern.name(pair[0])
            ),
            hint: "export the missing frames again, or move the frames after the gap to a sequence of their own".into(),
        });
    }
    let files: Vec<PathBuf> = numbers
        .iter()
        .map(|&number| directory.join(pattern.name(number)))
        .collect();
    let size = |file: &Path| {
        imagesize::size(file)
            .map(|size| (size.width, size.height))
            .map_err(|error| {
                unreadable(
                    format!("cannot read {}: {error}", file.display()),
                    "every frame must be a picture dukcut reads (PNG, JPEG, WebP, TIFF, EXR, ...)",
                )
            })
    };
    let wanted = size(&files[0])?;
    for file in &files[1..] {
        let found = size(file)?;
        if found != wanted {
            return Err(unreadable(
                format!(
                    "{} is {}x{} but {} is {}x{}: the frames of a sequence share one size",
                    file.display(),
                    found.0,
                    found.1,
                    files[0].display(),
                    wanted.0,
                    wanted.1
                ),
                "export every frame at the same size",
            ));
        }
    }
    Ok(Sequence { first, files })
}

/// What identifies the content of the sequence `path`: how many files,
/// from which number, their total size and the newest modification time,
/// so replacing any one of them changes it.
pub fn identity(path: &Path) -> Option<String> {
    let pattern = pattern(path)?;
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let (mut count, mut first, mut bytes, mut newest) = (0u64, u64::MAX, 0u64, 0u128);
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        let Some(number) = entry.file_name().to_str().and_then(|n| pattern.number(n)) else {
            continue;
        };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        count += 1;
        first = first.min(number);
        bytes += metadata.len();
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        newest = newest.max(modified);
    }
    Some(format!(
        "{} sequence {count} from {first} {bytes} {newest}",
        path.display()
    ))
}
