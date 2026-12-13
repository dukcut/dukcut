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

/// Keep the selected subtree, its ancestors and shared definitions. Removing
/// siblings by XML byte ranges preserves inherited styles, transforms and the
/// document viewport, so separately animated layers still register exactly.
pub fn layer(data: &[u8], id: &str) -> Result<Vec<u8>> {
    anyhow::ensure!(!id.is_empty(), "empty SVG layer id");
    let xml =
        std::str::from_utf8(data).context("layer selection requires uncompressed UTF-8 SVG")?;
    let doc = usvg::roxmltree::Document::parse(xml).context("invalid SVG XML")?;
    let mut matches = doc.descendants().filter(|n| n.attribute("id") == Some(id));
    let target = matches.next().context("SVG layer not found")?;
    anyhow::ensure!(matches.next().is_none(), "ambiguous SVG layer id");
    let mut skip = Vec::new();
    for child in target.ancestors().take_while(|n| n.is_element()) {
        anyhow::ensure!(
            !matches!(child.tag_name().name(), "defs" | "style" | "symbol"),
            "select a visible element, not a definition"
        );
        for sibling in child
            .parent_element()
            .into_iter()
            .flat_map(|p| p.children())
        {
            if sibling != child
                && sibling.is_element()
                && !matches!(
                    sibling.tag_name().name(),
                    "defs"
                        | "style"
                        | "clipPath"
                        | "mask"
                        | "filter"
                        | "linearGradient"
                        | "radialGradient"
                        | "pattern"
                        | "marker"
                        | "symbol"
                )
            {
                skip.push(sibling.range());
            }
        }
    }
    skip.sort_unstable_by_key(|r| r.start);
    let mut out = Vec::new();
    let mut at = 0;
    for range in skip {
        out.extend_from_slice(&data[at..range.start]);
        at = range.end;
    }
    out.extend_from_slice(&data[at..]);
    Ok(out)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_missing_ambiguous_and_definition_ids() {
        let svg = br#"<svg><defs><g id="paint"/></defs><g id="a"/><g id="a"/></svg>"#;
        for id in ["", "no", "paint", "a"] {
            assert!(layer(svg, id).is_err());
        }
    }
}
