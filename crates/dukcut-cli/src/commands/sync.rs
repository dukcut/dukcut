//! `sync`: how recordings of the same moment line up, by their sound.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use dukcut_core::Issue;
use dukcut_core::sync::MIN_CONFIDENCE;
use dukcut_engine::sync;

use crate::common::Invalid;
use crate::output::{self, SyncAnswer, SyncedFile, Yes};

/// `dukcut sync`.
pub fn sync_command(files: &[PathBuf], as_json: bool) -> Result<()> {
    let started = Instant::now();
    for file in files {
        let info =
            dukcut_media::probe(file).with_context(|| format!("cannot read {}", file.display()))?;
        if info.audio.is_none() {
            let mut issue = Issue::new(
                "no_sound",
                "",
                format!("{} has no audio stream", file.display()),
            );
            issue.hint = Some(
                "sync lines files up by their sound: give it recordings that have sound (a camera's own track counts, however poor)".into(),
            );
            return Err(Invalid::from(issue).into());
        }
    }
    let reference = &files[0];
    let mut found = Vec::new();
    for file in &files[1..] {
        let matched = sync::align(reference, file)?;
        found.push(SyncedFile {
            path: file.display().to_string(),
            offset: (matched.offset * 1e6).round() / 1e6,
            confidence: (matched.confidence * 100.0).round() / 100.0,
            matched: matched.confidence >= MIN_CONFIDENCE,
            drift_ppm: matched.drift_ppm.map(|ppm| (ppm * 10.0).round() / 10.0),
            overlap: (matched.overlap * 1000.0).round() / 1000.0,
            duration: (matched.duration * 1000.0).round() / 1000.0,
        });
    }
    if as_json {
        output::print(&SyncAnswer {
            ok: Yes,
            reference: reference.display().to_string(),
            files: found,
            seconds: (started.elapsed().as_secs_f64() * 100.0).round() / 100.0,
        });
        return Ok(());
    }
    for file in &found {
        if !file.matched {
            println!(
                "{}  no match with {} (confidence {:.2}; best guess {:+.4} s)",
                file.path,
                reference.display(),
                file.confidence,
                file.offset
            );
            continue;
        }
        let when = match file.offset >= 0.0 {
            true => format!("starts {:.4} s after", file.offset),
            false => format!("starts {:.4} s before", -file.offset),
        };
        let drift = file
            .drift_ppm
            .map_or(String::new(), |ppm| format!(", drift {ppm:+.1} ppm"));
        println!(
            "{}  {when} {} (confidence {:.2}{drift}, {:.1} s shared)",
            file.path,
            reference.display(),
            file.confidence,
            file.overlap
        );
    }
    Ok(())
}
