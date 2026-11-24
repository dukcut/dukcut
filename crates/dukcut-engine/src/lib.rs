//! Ties the crates together: load a project from disk, look at it, render it.

pub mod analyze;
pub mod check;
mod compose;
mod dynamics;
pub mod history;
pub mod image;
pub mod mix;
mod pieces;
mod plan;
mod render;
mod speed;
pub mod stills;

use std::path::Path;

use dukcut_core::{Issue, Project, Source, Timeline};

pub use dukcut_media::{
    AudioCodec, EncodeOptions, OutputFormat, ProresProfile, VideoCodec, available_codecs,
    output_format,
};
pub use render::{RenderOptions, RenderStats, render};

/// Reads and parses the project file at `path`.
pub fn read(path: &Path) -> Result<Project, Vec<Issue>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        vec![Issue::new(
            "unreadable_project",
            "",
            format!("cannot read {}: {error}", path.display()),
        )]
    })?;
    Project::parse(&text).map_err(|error| vec![Issue::new("invalid_json", "", error.to_string())])
}

/// Validates `project` against the media it refers to. `path` is where the
/// project file lives (or will live): asset paths are relative to it.
pub fn resolve(project: &Project, path: &Path) -> Result<Timeline, Vec<Issue>> {
    let base = path.parent().unwrap_or(Path::new(""));
    let timeline = dukcut_core::resolve(project, base, &mut |media| {
        dukcut_media::probe(media).map_err(|error| format!("{error:#}"))
    })?;
    let needs_system_font = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .any(|clip| matches!(&clip.source, Source::Text { font: None, .. }));
    if needs_system_font && !dukcut_render::text::has_system_font() {
        let issue = Issue::new(
            "no_font",
            "/tracks",
            "text clips need a font, and this machine has none installed",
        );
        return Err(vec![Issue {
            hint: Some("set \"font\" in each text to a .ttf or .otf file".into()),
            ..issue
        }]);
    }
    Ok(timeline)
}

/// Reads, validates and resolves the project file at `path`.
pub fn load(path: &Path) -> Result<Timeline, Vec<Issue>> {
    resolve(&read(path)?, path)
}
