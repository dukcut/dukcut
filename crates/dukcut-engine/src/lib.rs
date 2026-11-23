//! Ties the crates together: load a project from disk and render it.

mod plan;
mod render;

use std::path::Path;

use dukcut_core::{Issue, Project, Timeline};

pub use dukcut_media::EncodeOptions;
pub use render::{RenderOptions, RenderStats, render};

/// Reads, validates and resolves the project file at `path`.
pub fn load(path: &Path) -> Result<Timeline, Vec<Issue>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        vec![Issue::new(
            "unreadable_project",
            "",
            format!("cannot read {}: {error}", path.display()),
        )]
    })?;
    let project: Project = serde_json::from_str(&text)
        .map_err(|error| vec![Issue::new("invalid_json", "", error.to_string())])?;
    let base = path.parent().unwrap_or(Path::new(""));
    dukcut_core::resolve(&project, base, &mut |media| {
        dukcut_media::probe(media).map_err(|error| format!("{error:#}"))
    })
}
