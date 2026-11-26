//! Draws SVG files as PNG pictures, which are then read like any other image.

use std::path::Path;

use anyhow::{Context, Result, bail};
use resvg::{tiny_skia, usvg};

/// The longest side a drawn SVG may have, in pixels.
const LONGEST: f32 = 8192.0;

/// Whether `path` names an SVG file, by its extension.
pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("svg") || extension.eq_ignore_ascii_case("svgz")
        })
}

/// Draws the SVG document `data` into the PNG file `png`, transparent
/// where it draws nothing, at the smallest size that covers a `cover`
/// canvas in both directions: sharp at any `fit` up to scale 1.
/// Files it refers to are looked up in `folder`.
pub fn rasterize(data: &[u8], folder: Option<&Path>, png: &Path, cover: (u32, u32)) -> Result<()> {
    let mut options = usvg::Options {
        resources_dir: folder.map(Path::to_path_buf),
        ..Default::default()
    };
    // Finding the system's fonts takes a while, and most files have no text.
    if data.windows(5).any(|window| window == b"<text") || data.starts_with(&[0x1f, 0x8b]) {
        options.fontdb_mut().load_system_fonts();
    }
    let tree = usvg::Tree::from_data(data, &options).context("not a valid SVG")?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let by = (cover.0 as f32 / width)
        .max(cover.1 as f32 / height)
        .min(LONGEST / width.max(height));
    let even = |pixels: f32| (pixels.round().max(2.0) as u32).div_ceil(2) * 2;
    let (w, h) = (even(width * by), even(height * by));
    let Some(mut pixmap) = tiny_skia::Pixmap::new(w, h) else {
        bail!("an SVG of {width}×{height} cannot be drawn");
    };
    let onto = tiny_skia::Transform::from_scale(w as f32 / width, h as f32 / height);
    resvg::render(&tree, onto, &mut pixmap.as_mut());
    // Written under another name first, so no one reads half a file.
    let partial = png.with_extension(format!("{}.part", std::process::id()));
    pixmap
        .save_png(&partial)
        .and_then(|()| std::fs::rename(&partial, png).map_err(Into::into))
        .with_context(|| format!("cannot write {}", png.display()))
}
