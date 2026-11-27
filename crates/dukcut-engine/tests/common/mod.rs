//! What the engine tests share: sources whose content is known exactly,
//! small projects, and reading pictures and sound back.
#![allow(dead_code)]

pub mod media;
pub mod picture;
pub mod project;
pub mod sound;

use std::path::{Path, PathBuf};

use dukcut_engine::EncodeOptions;

pub const RATE: u32 = 48_000;

/// A fresh directory for one test.
pub fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Near-lossless and fast, so decoded pixels match what was written.
pub fn options() -> EncodeOptions {
    EncodeOptions {
        preset: Some("ultrafast".into()),
        crf: Some(8),
        ..Default::default()
    }
}

/// Whether a system font is installed for text; says the test is skipped
/// when there is none.
pub fn has_font() -> bool {
    let found = dukcut_render::text::has_system_font();
    if !found {
        eprintln!("skipped: no system font installed");
    }
    found
}
