//! Turns text into a picture layer with an alpha mask.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use fontdue::layout::{CoordinateSystem, HorizontalAlign, Layout, LayoutSettings, TextStyle};

use crate::Yuv420;
use crate::cpu::rgb_to_yuv709;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// What to draw and how. Sizes are in canvas pixels.
#[derive(Clone, Debug)]
pub struct Style<'a> {
    pub content: &'a str,
    /// Font size (the height of the em square).
    pub size: f32,
    /// R'G'B'.
    pub color: [u8; 3],
    pub align: Align,
    /// Lines wrap when they would be wider than this.
    pub max_width: f32,
    /// A box behind the text: its color and opacity (0–1).
    pub background: Option<([u8; 3], f32)>,
    /// A font file; a system sans-serif font when `None`.
    pub font: Option<&'a Path>,
}

/// A rendered piece of text or a shape: YUV 4:2:0 planes plus per-pixel opacity.
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    planes: [Vec<u8>; 3],
    alpha: Vec<u8>,
}

impl Sprite {
    /// A sprite of one color whose shape is given by `alpha`, one value per pixel.
    pub(crate) fn solid(width: u32, height: u32, color: [u8; 3], alpha: Vec<u8>) -> Sprite {
        let [y, u, v] = rgb_to_yuv709(color);
        let (pixels, quarter) = ((width * height) as usize, (width * height / 4) as usize);
        debug_assert_eq!(alpha.len(), pixels);
        Sprite {
            width,
            height,
            planes: [vec![y; pixels], vec![u; quarter], vec![v; quarter]],
            alpha,
        }
    }

    pub fn layer(&self) -> Yuv420<'_> {
        let [y, u, v] = &self.planes;
        Yuv420 {
            width: self.width,
            height: self.height,
            planes: [y, u, v],
            strides: [self.width, self.width / 2, self.width / 2],
            alpha: Some((&self.alpha, self.width)),
        }
    }

    /// Opacity of the pixel at `(x, y)`, from 0 to 255.
    pub fn alpha_at(&self, x: u32, y: u32) -> u8 {
        self.alpha[(y * self.width + x) as usize]
    }
}

/// Fonts already loaded, by file (`None` is the system default).
fn fonts() -> &'static Mutex<HashMap<Option<PathBuf>, Arc<fontdue::Font>>> {
    static FONTS: OnceLock<Mutex<HashMap<Option<PathBuf>, Arc<fontdue::Font>>>> = OnceLock::new();
    FONTS.get_or_init(Default::default)
}

fn parse(data: &[u8], index: u32) -> Result<fontdue::Font> {
    let settings = fontdue::FontSettings {
        collection_index: index,
        ..Default::default()
    };
    fontdue::Font::from_bytes(data, settings)
        .map_err(|error| anyhow::anyhow!("unusable font: {error}"))
}

fn system_font() -> Result<fontdue::Font> {
    let mut database = fontdb::Database::new();
    database.load_system_fonts();
    // Common sans-serif families first, then whatever the system has.
    let preferred = [
        "DejaVu Sans",
        "Liberation Sans",
        "Noto Sans",
        "Arial",
        "Helvetica",
        "FreeSans",
    ];
    let named = preferred.iter().find_map(|name| {
        database.query(&fontdb::Query {
            families: &[fontdb::Family::Name(name)],
            ..Default::default()
        })
    });
    let id = named
        .or_else(|| database.faces().next().map(|face| face.id))
        .context("no fonts are installed; set the text's font to a .ttf or .otf file")?;
    database
        .with_face_data(id, parse)
        .context("system font could not be read")?
}

fn load(path: Option<&Path>) -> Result<Arc<fontdue::Font>> {
    let mut fonts = fonts().lock().unwrap();
    let key = path.map(Path::to_path_buf);
    if let Some(font) = fonts.get(&key) {
        return Ok(font.clone());
    }
    let font = match path {
        Some(path) => {
            let data = std::fs::read(path)
                .with_context(|| format!("cannot read font {}", path.display()))?;
            parse(&data, 0).with_context(|| format!("font {}", path.display()))?
        }
        None => system_font()?,
    };
    let font = Arc::new(font);
    fonts.insert(key, font.clone());
    Ok(font)
}

/// Whether text can be drawn without naming a font file.
pub fn has_system_font() -> bool {
    load(None).is_ok()
}

/// Draws `style` into a sprite just large enough to hold it.
pub fn rasterize(style: &Style<'_>) -> Result<Sprite> {
    let font = load(style.font)?;
    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    layout.reset(&LayoutSettings {
        max_width: Some(style.max_width.max(style.size)),
        horizontal_align: match style.align {
            Align::Left => HorizontalAlign::Left,
            Align::Center => HorizontalAlign::Center,
            Align::Right => HorizontalAlign::Right,
        },
        ..Default::default()
    });
    layout.append(
        &[font.as_ref()],
        &TextStyle::new(style.content, style.size, 0),
    );

    // Lines are laid out inside the full wrapping width; keep only the part
    // that has ink, plus room for the background box.
    let inked = || layout.glyphs().iter().filter(|glyph| glyph.width > 0);
    let left = inked().map(|glyph| glyph.x).fold(f32::INFINITY, f32::min);
    let right = inked()
        .map(|glyph| glyph.x + glyph.width as f32)
        .fold(f32::NEG_INFINITY, f32::max);
    anyhow::ensure!(left <= right, "text has nothing to draw");
    let padding = if style.background.is_some() {
        (style.size * 0.3).ceil()
    } else {
        2.0
    };
    let even = |pixels: f32| (pixels.ceil() as u32).div_ceil(2) * 2;
    let (width, height) = (
        even(right - left + 2.0 * padding),
        even(layout.height() + 2.0 * padding),
    );
    let (w, h) = (width as usize, height as usize);

    let mut coverage = vec![0u8; w * h];
    for glyph in inked() {
        let (metrics, bitmap) = font.rasterize_config(glyph.key);
        let (x0, y0) = (
            (glyph.x - left + padding).round() as isize,
            (glyph.y + padding).round() as isize,
        );
        for row in 0..metrics.height {
            for column in 0..metrics.width {
                let (x, y) = (x0 + column as isize, y0 + row as isize);
                if (0..w as isize).contains(&x) && (0..h as isize).contains(&y) {
                    let at = y as usize * w + x as usize;
                    coverage[at] = coverage[at].max(bitmap[row * metrics.width + column]);
                }
            }
        }
    }

    let ink = rgb_to_yuv709(style.color).map(f32::from);
    let (paper, paper_opacity) = match style.background {
        Some((color, opacity)) => (rgb_to_yuv709(color).map(f32::from), opacity.clamp(0.0, 1.0)),
        None => (ink, 0.0),
    };
    // Each pixel is ink over paper; its color is their mix and its alpha
    // what the two let through together.
    let mut alpha = vec![0u8; w * h];
    let mut color = vec![[0f32; 3]; w * h];
    for (at, &covered) in coverage.iter().enumerate() {
        let ink_share = covered as f32 / 255.0;
        let paper_share = paper_opacity * (1.0 - ink_share);
        let total = ink_share + paper_share;
        alpha[at] = (total * 255.0).round() as u8;
        color[at] = match total > 0.0 {
            true => [0, 1, 2].map(|c| (ink[c] * ink_share + paper[c] * paper_share) / total),
            false => ink,
        };
    }
    let luma = color.iter().map(|yuv| yuv[0].round() as u8).collect();
    let chroma = |channel: usize| -> Vec<u8> {
        let mut plane = Vec::with_capacity(w * h / 4);
        for row in (0..h).step_by(2) {
            for column in (0..w).step_by(2) {
                let block = [
                    row * w + column,
                    row * w + column + 1,
                    (row + 1) * w + column,
                    (row + 1) * w + column + 1,
                ];
                // Weight by opacity so transparent pixels do not tint the edges.
                let weight: f32 = block.iter().map(|&at| alpha[at] as f32).sum();
                let value = match weight > 0.0 {
                    true => {
                        block
                            .iter()
                            .map(|&at| color[at][channel] * alpha[at] as f32)
                            .sum::<f32>()
                            / weight
                    }
                    false => ink[channel],
                };
                plane.push(value.round() as u8);
            }
        }
        plane
    };
    Ok(Sprite {
        width,
        height,
        planes: [luma, chroma(1), chroma(2)],
        alpha,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(content: &str) -> Style<'_> {
        Style {
            content,
            size: 40.0,
            color: [255, 255, 255],
            align: Align::Center,
            max_width: 600.0,
            background: None,
            font: None,
        }
    }

    fn ink(sprite: &Sprite) -> usize {
        (0..sprite.height)
            .flat_map(|y| (0..sprite.width).map(move |x| (x, y)))
            .filter(|&(x, y)| sprite.alpha_at(x, y) > 128)
            .count()
    }

    #[test]
    fn text_becomes_an_opaque_shape_on_a_transparent_sprite() {
        if !has_system_font() {
            eprintln!("skipped: no system font installed");
            return;
        }
        let word = rasterize(&style("Hello")).unwrap();
        assert!(word.width.is_multiple_of(2) && word.height.is_multiple_of(2));
        assert!(
            word.height >= 40 && word.height < 80,
            "one line of 40 px text, got {}",
            word.height
        );
        let covered = ink(&word) as f32 / (word.width * word.height) as f32;
        assert!(
            (0.1..0.6).contains(&covered),
            "letters cover part of the sprite, got {covered}"
        );
        assert_eq!(word.alpha_at(0, 0), 0, "the corner is transparent");
        assert_eq!(word.layer().planes[0][0], 235, "ink is white");

        let longer = rasterize(&style("Hello there")).unwrap();
        assert!(longer.width > word.width);
        // Wrapping and explicit line breaks both add lines.
        let wrapped = rasterize(&Style {
            max_width: 120.0,
            ..style("Hello there")
        })
        .unwrap();
        assert!(wrapped.height > word.height && wrapped.width < longer.width);
        let two_lines = rasterize(&style("Hello\nthere")).unwrap();
        assert!(two_lines.height > word.height);

        assert!(rasterize(&style("   ")).is_err());
        assert!(
            rasterize(&Style {
                font: Some(Path::new("/nonexistent.ttf")),
                ..style("x")
            })
            .is_err()
        );
    }

    #[test]
    fn a_background_box_fills_the_sprite_behind_the_letters() {
        if !has_system_font() {
            return;
        }
        let boxed = rasterize(&Style {
            background: Some(([0, 0, 0], 0.5)),
            ..style("Hi")
        })
        .unwrap();
        assert_eq!(boxed.alpha_at(0, 0), 128, "the box is half transparent");
        assert_eq!(boxed.layer().planes[0][0], 16, "and black");
        assert!(ink(&boxed) > 0, "letters are more opaque than the box");
    }
}
