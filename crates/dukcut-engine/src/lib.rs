//! Ties the crates together: load a project from disk, look at it, render it.

pub mod analyze;
pub mod beats;
pub mod bench;
pub mod check;
mod compose;
mod denoise;
mod dynamics;
pub mod edits;
pub mod fingerprint;
pub mod history;
pub mod image;
mod interpolate;
mod listen;
pub mod mix;
pub mod motion;
mod pieces;
mod plan;
pub mod preset;
pub mod preview;
pub mod progress;
mod render;
mod sound;
mod space;
pub mod speakers;
mod speed;
pub mod stills;
pub mod sync;
pub mod transcribe;

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::Context;

use dukcut_core::{Font, Issue, Project, Source, Timeline};

pub use compose::ClipTime;
pub use dukcut_media::{
    AudioCodec, ChosenEncoder, EncodeOptions, EncoderChoice, EncoderStatus, HARDWARE, Hardware,
    OutputFormat, ProresProfile, VIDEO_CODECS, VideoCodec, available_codecs, hardware_encoders,
    output_format,
};
/// Fonts named by family: how a name is found, and those there are.
pub use dukcut_render::family as fonts;
pub use render::{RenderOptions, RenderStats, Timings, render, render_with};

/// Reads and parses the project file at `path`.
pub fn read(path: &Path) -> Result<Project, Vec<Issue>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        vec![Issue::new(
            "unreadable_project",
            "",
            format!("cannot read {}: {error}", path.display()),
        )]
    })?;
    Project::read_json(&text).map_err(|issue| vec![issue])
}

/// Validates `project` against the media it refers to. `path` is where the
/// project file lives (or will live): asset paths are relative to it.
pub fn resolve(project: &Project, path: &Path) -> Result<Timeline, Vec<Issue>> {
    let base = path.parent().unwrap_or(Path::new(""));
    // SVG assets are drawn once as pictures, and those are what is played.
    let canvas = (project.output.width, project.output.height);
    let mut drawn: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut timeline = dukcut_core::resolve(project, base, &mut |media| {
        let picture = match dukcut_media::svg::is_svg(media) {
            true => Some(svg_picture(media, base, canvas).map_err(|error| format!("{error:#}"))?),
            false => None,
        };
        let info = dukcut_media::probe(picture.as_deref().unwrap_or(media)).map_err(unreadable)?;
        drawn.extend(picture.map(|picture| (media.to_path_buf(), picture)));
        Ok(info)
    })
    .map_err(|issues| missing_files(project, path, issues))?;
    play_drawn(&mut timeline, &drawn);
    find_fonts(&mut timeline);
    let needs_system_font = timeline
        .all_clips()
        .into_iter()
        .any(|(_, clip)| matches!(&clip.source, Source::Text { font, .. } if font.as_ref().and_then(Font::face).is_none()));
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

/// `issues` with the command that repairs each file that is not there: an
/// asset not yet downloaded names `dukcut fetch`, and one whose file is
/// missing names `dukcut relink` (and `dukcut fetch` when it has a `url`).
fn missing_files(project: &Project, path: &Path, mut issues: Vec<Issue>) -> Vec<Issue> {
    let base = path.parent().unwrap_or(Path::new(""));
    let shown = path.display();
    for issue in &mut issues {
        let Some(id) = issue
            .path
            .strip_prefix("/assets/")
            .and_then(|rest| rest.rsplit_once('/'))
            .map(|(id, _)| id.replace("~1", "/").replace("~0", "~"))
        else {
            continue;
        };
        let Some(asset) = project.assets.get(&id) else {
            continue;
        };
        match issue.code {
            "asset_not_fetched" => {
                issue.hint = Some(format!(
                    "run `dukcut fetch {shown}` to download every asset that has a url (or `--asset {id}` for this one); a render never downloads"
                ));
            }
            "asset_unreadable"
                if !dukcut_core::sequence::is_sequence(&asset.path)
                    && !base.join(&asset.path).exists() =>
            {
                let fetch = match &asset.url {
                    Some(_) => {
                        format!(", or download it again with `dukcut fetch {shown} --asset {id}`")
                    }
                    None => String::new(),
                };
                issue.message = format!("asset {id}: no file at {}", asset.path);
                issue.hint = Some(format!(
                    "if it moved or was renamed, `dukcut relink {shown}` finds every missing file under the project's folder (add `--search DIR` to look elsewhere){fetch}; paths are relative to the project file"
                ));
            }
            _ => {}
        }
    }
    issues
}

/// How `resolve` reports a media file that `dukcut_media::probe` could
/// not read: with the code and hint of a problem with an image sequence.
fn unreadable(error: anyhow::Error) -> dukcut_core::Unreadable {
    match error.downcast_ref::<dukcut_media::ReadError>() {
        Some(sequence) => dukcut_core::Unreadable {
            code: Some(sequence.code),
            message: sequence.message.clone(),
            hint: Some(sequence.hint.clone()),
        },
        None => format!("{error:#}").into(),
    }
}

/// Makes every clip of an SVG asset play the picture drawn of it, in
/// `timeline` and in the compositions its clips play.
fn play_drawn(timeline: &mut Timeline, drawn: &HashMap<PathBuf, PathBuf>) {
    for clip in timeline
        .tracks
        .iter_mut()
        .flat_map(|track| &mut track.clips)
    {
        match &mut clip.source {
            Source::Media(media) => {
                if let Some(picture) = drawn.get(&media.path) {
                    media.path = picture.clone();
                }
            }
            Source::Composition(nested) => play_drawn(&mut nested.timeline, drawn),
            Source::Text { .. } | Source::Shape(_) | Source::Visualizer(_) | Source::Adjustment => {
            }
        }
    }
}

/// Finds the file of each font named by family: the nearest face of the
/// project's fonts or of the installed ones. A name no font has is drawn
/// with the default font (a word's, with its text's), and `dukcut check`
/// says so.
fn find_fonts(timeline: &mut Timeline) {
    let find = |font: &mut Option<Font>| {
        if let Some(Font::Named { query, dirs, found }) = font {
            *found = match dukcut_render::family::find(query, dirs) {
                dukcut_render::family::Lookup::Found(it) => Some((it.face.path, it.face.index)),
                dukcut_render::family::Lookup::NotFound { .. } => None,
            };
        }
    };
    for clip in timeline
        .tracks
        .iter_mut()
        .flat_map(|track| &mut track.clips)
    {
        match &mut clip.source {
            Source::Text {
                font, word_fonts, ..
            } => {
                find(font);
                word_fonts.iter_mut().for_each(find);
            }
            Source::Composition(nested) => find_fonts(&mut nested.timeline),
            _ => {}
        }
    }
}

/// The picture of the SVG file `svg`, drawn for a canvas of the given size
/// into `.dukcut/svg` under `base` unless it is already there. Its name
/// comes from the file's content, so an edited SVG is drawn again.
fn svg_picture(svg: &Path, base: &Path, canvas: (u32, u32)) -> anyhow::Result<PathBuf> {
    let data = std::fs::read(svg).with_context(|| format!("cannot read {}", svg.display()))?;
    let mut hasher = DefaultHasher::new();
    (&data, canvas).hash(&mut hasher);
    let folder = base.join(".dukcut").join("svg");
    let picture = folder.join(format!("{:016x}.png", hasher.finish()));
    if !picture.exists() {
        std::fs::create_dir_all(&folder)
            .with_context(|| format!("cannot create {}", folder.display()))?;
        dukcut_media::svg::rasterize(&data, svg.parent(), &picture, canvas)?;
    }
    Ok(picture)
}

/// Reads, validates and resolves the project file at `path`.
pub fn load(path: &Path) -> Result<Timeline, Vec<Issue>> {
    resolve(&read(path)?, path)
}

/// The timeline of the variant `name` of `project` (see
/// [`dukcut_core::timeline::variant`]): the project changed by the
/// variant's operations, with the media at hand for those that need it,
/// resolved, and fitted into the variant's canvas.
///
/// A fit that enlarges the project draws it at its own size and enlarges
/// it, unless [`SHARP_VARIANTS`] is set to `1`: then it is drawn for the
/// size it is shown at, so its text and shapes stay sharp, at several
/// times the cost (see [`dukcut_core::timeline::Nested::sharp`]).
pub fn resolve_variant(project: &Project, path: &Path, name: &str) -> Result<Timeline, Vec<Issue>> {
    use dukcut_core::timeline::variant;
    let changed = variant::project(project, name, &edits::Media::new(path))?;
    let timeline = resolve(&changed, path).map_err(|issues| variant::own_issues(name, issues))?;
    let sharp = std::env::var(SHARP_VARIANTS).is_ok_and(|value| value == "1");
    Ok(variant::fit(timeline, &project.variants[name], sharp))
}

/// The environment variable that, set to `1`, draws variants sharp (see
/// [`resolve_variant`]): for a final render, where drafts stay fast.
pub const SHARP_VARIANTS: &str = "DUKCUT_SHARP_VARIANTS";

/// Like [`load`], for the variant `name` when there is one.
pub fn load_variant(path: &Path, name: Option<&str>) -> Result<Timeline, Vec<Issue>> {
    let project = read(path)?;
    match name {
        Some(name) => resolve_variant(&project, path, name),
        None => resolve(&project, path),
    }
}
