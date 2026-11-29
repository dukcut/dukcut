//! Writes and loads the small 320×180 projects several test files share.

use std::path::{Path, PathBuf};

use dukcut_core::Timeline;

/// Writes `project.json`: 30 fps on black, with `compositions` and `tracks`.
pub fn write_with_compositions(dir: &Path, compositions: &str, tracks: &str) -> PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

/// [`write_with_compositions`], loaded.
pub fn load_with_compositions(dir: &Path, compositions: &str, tracks: &str) -> Timeline {
    dukcut_engine::load(&write_with_compositions(dir, compositions, tracks)).unwrap()
}

/// Writes and loads `project.json`: 30 fps on black, with `assets` and
/// `tracks`.
pub fn load_with_assets(dir: &Path, assets: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "assets": {{{assets}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// Writes and loads `project.json` at `fps` (a JSON value), with `assets`
/// and `tracks`.
pub fn load_at_fps(dir: &Path, fps: &str, assets: &str, tracks: &str) -> Timeline {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": {fps}}},
            "assets": {{{assets}}}, "tracks": [{tracks}]}}"#
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}
