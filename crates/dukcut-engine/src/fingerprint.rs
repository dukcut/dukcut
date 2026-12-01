//! An asset's `fingerprint`: what a file is, cheaply, so that `dukcut
//! relink` can recognize it after it moved or was renamed.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::project::Fingerprint;
use dukcut_core::sha256::Sha256;

/// How much of each end of a file its fingerprint hashes.
const END: u64 = 1 << 20;

/// The SHA-256 of the first and last megabyte of the file at `path` (of
/// all of it when it is smaller than two), and its size.
pub fn ends(path: &Path) -> Result<(u64, String)> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    let size = file.metadata()?.len();
    let mut sha = Sha256::default();
    let mut buffer = vec![0; END as usize];
    let mut hash = |file: &mut std::fs::File, from: u64, length: u64| -> Result<()> {
        file.seek(SeekFrom::Start(from))?;
        let piece = &mut buffer[..length as usize];
        file.read_exact(piece)
            .with_context(|| format!("cannot read {}", path.display()))?;
        sha.update(piece);
        Ok(())
    };
    if size <= 2 * END {
        hash(&mut file, 0, size)?;
    } else {
        hash(&mut file, 0, END)?;
        hash(&mut file, size - END, END)?;
    }
    Ok((size, sha.hex()))
}

/// The fingerprint of the media file at `path`: its size, the hash of its
/// ends, and, when it can be probed, its length and streams.
pub fn of(path: &Path) -> Result<Fingerprint> {
    let (size, ends) = ends(path)?;
    let info = dukcut_media::probe(path).ok();
    let streams = info.as_ref().map(|info| {
        let mut parts = Vec::new();
        if let Some(video) = &info.video {
            parts.push(format!(
                "{} {}x{}",
                if info.still { "image" } else { "video" },
                video.width,
                video.height
            ));
        }
        let audio = match info.audio_streams.is_empty() {
            true => info.audio.iter().collect::<Vec<_>>(),
            false => info.audio_streams.iter().collect(),
        };
        parts.extend(
            audio
                .iter()
                .map(|audio| format!("audio {}ch", audio.channels)),
        );
        parts.join(", ")
    });
    Ok(Fingerprint {
        size,
        ends,
        duration_ms: info
            .as_ref()
            .filter(|info| !info.still)
            .map(|info| (info.duration.as_secs_f64() * 1000.0).round() as u64),
        streams: streams.filter(|streams| !streams.is_empty()),
    })
}
