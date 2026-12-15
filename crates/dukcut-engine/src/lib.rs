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
mod scene;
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

/// Dimensions in output pixels of each top-level text sprite before placement.
/// Use the same fallback fonts, wrapping and widest counter as the compositor.
pub fn measure_text(timeline: &Timeline) -> anyhow::Result<Vec<(&str, u32, u32)>> {
    let mut sizes = Vec::new();
    for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
        if let Source::Text {
            text,
            font,
            word_fonts,
        } = &clip.source
        {
            let sprite = compose::text_picture(
                text,
                [255; 3],
                &compose::Fonts::of(font, word_fonts),
                (timeline.width, timeline.height),
                timeline.fps,
            )
            .with_context(|| format!("cannot measure text {}", clip.id))?;
            sizes.push((clip.id.as_str(), sprite.width, sprite.height));
        }
    }
    Ok(sizes)
}

/// Reads and parses the project file at `path`.
pub fn read(path: &Path) -> Result<Project, Vec<Issue>> {
    Project::read_json(&read_text(path)?).map_err(|issue| vec![issue])
}

fn read_text(path: &Path) -> Result<String, Vec<Issue>> {
    std::fs::read_to_string(path).map_err(|error| {
        vec![Issue::new(
            "unreadable_project",
            "",
            format!("cannot read {}: {error}", path.display()),
        )]
    })
}

/// Validates `project` against the media it refers to. `path` is where the
/// project file lives (or will live): asset paths are relative to it.
pub fn resolve(project: &Project, path: &Path) -> Result<Timeline, Vec<Issue>> {
    let base = path.parent().unwrap_or(Path::new(""));
    let canvas = (project.output.width, project.output.height);
    let (mut timeline, drawn) = resolve_raw(project, path)?;
    play_drawn(
        &mut timeline,
        base,
        canvas,
        project,
        &drawn,
        1.0,
        compose::BUDGET,
    )
    .map_err(|error| {
        vec![Issue::new(
            "asset_unreadable",
            "/assets",
            format!("{error:#}"),
        )]
    })?;
    Ok(timeline)
}

/// Validates and resolves `project` before substituting each SVG clip's path
/// with its rasterized picture, so `resolve` and `resolve_variant` can
/// rasterize scaled or nested SVGs at their effective display scale.
fn resolve_raw(
    project: &Project,
    path: &Path,
) -> Result<(Timeline, HashMap<PathBuf, PathBuf>), Vec<Issue>> {
    let base = path.parent().unwrap_or(Path::new(""));
    // SVG assets are drawn once at the output canvas size for probing, and
    // re-rasterized larger only for clips shown past `compose::SHARP`.
    let canvas = (project.output.width, project.output.height);
    let mut drawn: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut timeline = dukcut_core::resolve(project, base, &mut |media| {
        let picture = match dukcut_media::svg::is_svg(media) {
            true => {
                Some(svg_picture(media, base, canvas, None).map_err(|error| format!("{error:#}"))?)
            }
            false => None,
        };
        let info = dukcut_media::probe(picture.as_deref().unwrap_or(media)).map_err(unreadable)?;
        drawn.extend(picture.map(|picture| (media.to_path_buf(), picture)));
        Ok(info)
    })
    .map_err(|issues| missing_files(project, path, issues))?;
    scene::load(&mut timeline, base)?;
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
    Ok((timeline, drawn))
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
/// `timeline` and in the compositions its clips play. Clips shown larger than
/// their base raster (by their own scale/crop/fit or by surrounding enlarged
/// compositions) get a raster drawn for their effective scale.
fn play_drawn(
    timeline: &mut Timeline,
    base: &Path,
    base_canvas: (u32, u32),
    project: &Project,
    drawn: &HashMap<PathBuf, PathBuf>,
    outer_scale: f32,
    budget: f32,
) -> anyhow::Result<()> {
    let canvas = (timeline.width, timeline.height);
    for clip in timeline
        .tracks
        .iter_mut()
        .flat_map(|track| &mut track.clips)
    {
        let scale = (clip
            .scale
            .swept()
            .into_iter()
            .map(dukcut_core::Scale::max_abs)
            .fold(0.0, f64::max)
            * clip.shake.as_ref().map_or(1.0, |shake| shake.peaks().scale))
            as f32;
        let crops = match &clip.crop {
            Some(crop) => crop.swept(),
            None => vec![[0.0, 0.0, 1.0, 1.0]],
        };
        let shown = |source: (u32, u32)| {
            crops
                .iter()
                .map(|crop| {
                    let (_, _, w, h) = compose::crop_rect(Some(*crop), source.0, source.1);
                    let rect =
                        compose::placement(clip.fit, [scale, scale], [0.0, 0.0], (w, h), canvas);
                    (rect.width / w as f32).max(rect.height / h as f32)
                })
                .fold(0.0, f32::max)
        };
        match &mut clip.source {
            Source::Media(media) => {
                let layer = project
                    .assets
                    .get(&media.asset)
                    .and_then(|asset| asset.svg_layer.as_deref());
                if let Some(base_png) = drawn.get(&media.path) {
                    let source_size = media.picture.unwrap_or(base_canvas);
                    let steps = compose::steps(shown(source_size) * outer_scale);
                    if steps == 0 && layer.is_none() {
                        media.path = base_png.clone();
                    } else {
                        let by = compose::enlargement(steps);
                        let target = (
                            (base_canvas.0 as f32 * by).round() as u32,
                            (base_canvas.1 as f32 * by).round() as u32,
                        );
                        let picture = svg_picture(&media.path, base, target, layer)?;
                        let info = dukcut_media::probe(&picture)?;
                        media.picture = info.video.map(|v| (v.width, v.height));
                        media.path = picture;
                    }
                } else if layer.is_some() {
                    anyhow::bail!("asset {}: svg_layer requires an SVG file", media.asset);
                }
            }
            Source::Composition(nested) => {
                if nested.fitted && !nested.sharp {
                    play_drawn(
                        &mut nested.timeline,
                        base,
                        base_canvas,
                        project,
                        drawn,
                        1.0,
                        budget,
                    )?;
                } else {
                    let comp_size = match nested.fitted {
                        true => (nested.timeline.width, nested.timeline.height),
                        false => canvas,
                    };
                    let comp_steps = compose::steps_within(shown(comp_size), budget);
                    let comp_by = compose::enlargement(comp_steps);
                    play_drawn(
                        &mut nested.timeline,
                        base,
                        base_canvas,
                        project,
                        drawn,
                        outer_scale * comp_by,
                        budget / 2f32.powi(comp_steps),
                    )?;
                }
            }
            Source::Text { .. }
            | Source::Scene(_)
            | Source::Shape(_)
            | Source::Visualizer(_)
            | Source::Adjustment => {}
        }
    }
    Ok(())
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
fn svg_picture(
    svg: &Path,
    base: &Path,
    canvas: (u32, u32),
    layer: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let data = std::fs::read(svg).with_context(|| format!("cannot read {}", svg.display()))?;
    let data = match layer {
        Some(id) => dukcut_media::svg::layer(&data, id)
            .with_context(|| format!("cannot select {id:?} in {}", svg.display()))?,
        None => data,
    };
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
    let base = path.parent().unwrap_or(Path::new(""));
    let changed = variant::project(project, name, &edits::Media::new(path))?;
    let base_canvas = (changed.output.width, changed.output.height);
    let (timeline, drawn) =
        resolve_raw(&changed, path).map_err(|issues| variant::own_issues(name, issues))?;
    let sharp = std::env::var(SHARP_VARIANTS).is_ok_and(|value| value == "1");
    let mut fitted = variant::fit(timeline, &project.variants[name], sharp);
    play_drawn(
        &mut fitted,
        base,
        base_canvas,
        &changed,
        &drawn,
        1.0,
        compose::BUDGET,
    )
    .map_err(|error| {
        variant::own_issues(
            name,
            vec![Issue::new(
                "asset_unreadable",
                "/assets",
                format!("{error:#}"),
            )],
        )
    })?;
    Ok(fitted)
}

/// The environment variable that, set to `1`, draws variants sharp (see
/// [`resolve_variant`]): for a final render, where drafts stay fast.
pub const SHARP_VARIANTS: &str = "DUKCUT_SHARP_VARIANTS";

/// Like [`load`], for the variant `name` when there is one.
pub fn load_variant(path: &Path, name: Option<&str>) -> Result<Timeline, Vec<Issue>> {
    resolve_named(&read(path)?, path, name)
}

/// Resolve and fingerprint the same snapshot, even if another editor saves
/// the project while media is being resolved.
pub fn load_with_revision(
    path: &Path,
    name: Option<&str>,
) -> Result<(Timeline, String), Vec<Issue>> {
    let (project, revision) = read_with_revision(path)?;
    let timeline = resolve_named(&project, path, name)?;
    Ok((timeline, revision))
}

/// Read and fingerprint the same project snapshot without resolving media.
pub fn read_with_revision(path: &Path) -> Result<(Project, String), Vec<Issue>> {
    let text = read_text(path)?;
    let project = Project::read_json(&text).map_err(|issue| vec![issue])?;
    Ok((project, dukcut_core::sha256::hex(text.as_bytes())))
}

fn resolve_named(
    project: &Project,
    path: &Path,
    name: Option<&str>,
) -> Result<Timeline, Vec<Issue>> {
    match name {
        Some(name) => resolve_variant(project, path, name),
        None => resolve(project, path),
    }
}
