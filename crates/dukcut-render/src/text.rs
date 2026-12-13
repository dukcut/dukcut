//! Turns text into a picture layer with an alpha mask.

use std::path::Path;

use anyhow::Result;

use crate::font::Face;
use crate::layout::{Piece, Settings};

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
    /// A contour around the letters: its color and width in pixels.
    pub outline: Option<([u8; 3], f32)>,
    /// Part of `content` drawn in another R'G'B' color.
    pub highlight: Option<(&'a str, [u8; 3])>,
    /// Distance between lines as a multiple of `size`; the font's own when `None`.
    pub line_height: Option<f32>,
    /// A font file and the index of the face in it (0 but in a
    /// collection); a system sans-serif font when `None`.
    pub font: Option<(&'a Path, u32)>,
    /// Extra space between letters, in pixels at `size`: not inside a
    /// cluster, not after a line's last, not between joined letters.
    pub letter_spacing: f32,
    /// A shadow under the letters and their outline.
    pub shadow: Option<Shadow>,
    /// Every digit 0-9 as wide as the widest, and the picture as wide as
    /// the advances of its letters (not just their ink), so a changing
    /// number keeps the rest of the text still.
    pub tabular: bool,
}

impl Default for Style<'_> {
    /// No text, 40 pixels, white, centered, 600 pixels wide, nothing else.
    fn default() -> Self {
        Style {
            content: "",
            size: 40.0,
            color: [255; 3],
            align: Align::Center,
            max_width: 600.0,
            background: None,
            outline: None,
            highlight: None,
            line_height: None,
            font: None,
            letter_spacing: 0.0,
            shadow: None,
            tabular: false,
        }
    }
}

/// A shadow under text. Lengths are in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// R'G'B'.
    pub color: [u8; 3],
    /// From 0 to 1.
    pub opacity: f32,
    /// Right and down; rounded to whole pixels.
    pub offset: [f32; 2],
    /// Like the blur radius of a CSS shadow; 0 is a hard edge.
    pub blur: f32,
}

impl Shadow {
    /// The offset in whole pixels and the radius of the box blurs.
    fn steps(&self) -> ([i32; 2], usize) {
        (
            self.offset.map(|v| v.round() as i32),
            (self.blur.max(0.0) / 2.0).round() as usize,
        )
    }

    /// How far past the letters it reaches, across and down, in whole pixels.
    pub(crate) fn reach(&self) -> [usize; 2] {
        let (offset, radius) = self.steps();
        // Three box blurs of `radius` spread 3 × radius each way.
        offset.map(|v| v.unsigned_abs() as usize + 3 * radius)
    }

    /// How much shadow each pixel of a `w`×`h` picture gets, from 0 to 1,
    /// from how much of it `cover` covers (0 to 1): moved, then blurred.
    /// Nothing is lost at the edges as long as the picture leaves
    /// [`Shadow::reach`] around what it covers.
    pub(crate) fn cast(&self, cover: &[f32], w: usize, h: usize) -> Vec<f32> {
        let ([dx, dy], radius) = self.steps();
        let mut out = vec![0f32; w * h];
        for y in 0..h {
            let from = y as i64 - dy as i64;
            if !(0..h as i64).contains(&from) {
                continue;
            }
            for x in 0..w {
                let source = x as i64 - dx as i64;
                if (0..w as i64).contains(&source) {
                    out[y * w + x] = cover[from as usize * w + source as usize];
                }
            }
        }
        if radius == 0 {
            return out;
        }
        let (mut lines, mut spare) = (Vec::new(), Vec::new());
        for y in 0..h {
            lines.clear();
            lines.extend(out[y * w..][..w].iter().map(|&v| [v]));
            crate::cpu::blur_lanes(&mut lines, &mut spare, radius);
            for (slot, line) in out[y * w..][..w].iter_mut().zip(&lines) {
                *slot = line[0];
            }
        }
        for x in 0..w {
            lines.clear();
            lines.extend((0..h).map(|y| [out[y * w + x]]));
            crate::cpu::blur_lanes(&mut lines, &mut spare, radius);
            for (y, line) in lines.iter().enumerate() {
                out[y * w + x] = line[0];
            }
        }
        out
    }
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

    /// A sprite with a Y'CbCr color and an opacity per pixel. Chroma is
    /// averaged over each 2×2 block, weighted by opacity so transparent
    /// pixels do not tint the edges; `fallback` fills fully clear blocks.
    pub(crate) fn from_colors(
        width: u32,
        height: u32,
        color: &[[f32; 3]],
        alpha: Vec<u8>,
        fallback: [f32; 3],
    ) -> Sprite {
        Self::build(width, height, color, alpha, fallback, false)
    }

    /// Like [`Self::from_colors`], with each value dithered before it is
    /// rounded (see [`crate::gradient::dither`]), so smooth changes of
    /// color show no bands.
    pub(crate) fn from_colors_dithered(
        width: u32,
        height: u32,
        color: &[[f32; 3]],
        alpha: Vec<u8>,
        fallback: [f32; 3],
    ) -> Sprite {
        Self::build(width, height, color, alpha, fallback, true)
    }

    fn build(
        width: u32,
        height: u32,
        color: &[[f32; 3]],
        alpha: Vec<u8>,
        fallback: [f32; 3],
        dither: bool,
    ) -> Sprite {
        let (w, h) = (width as usize, height as usize);
        debug_assert_eq!((color.len(), alpha.len()), (w * h, w * h));
        // Chroma takes the pattern transposed, so it does not line up with luma's.
        let offset = |x: usize, y: usize, chroma: bool| match (dither, chroma) {
            (false, _) => 0.0,
            (true, false) => crate::gradient::dither(x as u32, y as u32),
            (true, true) => crate::gradient::dither(y as u32, x as u32),
        };
        let luma = color
            .iter()
            .enumerate()
            .map(|(at, yuv)| {
                (yuv[0] + offset(at % w, at / w, false))
                    .round()
                    .clamp(0.0, 255.0) as u8
            })
            .collect();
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
                    let weight: f32 = block.iter().map(|&at| alpha[at] as f32).sum();
                    let value = match weight > 0.0 {
                        true => {
                            block
                                .iter()
                                .map(|&at| color[at][channel] * alpha[at] as f32)
                                .sum::<f32>()
                                / weight
                        }
                        false => fallback[channel],
                    };
                    let value = value + offset(column / 2, row / 2, true);
                    plane.push(value.round().clamp(0.0, 255.0) as u8);
                }
            }
            plane
        };
        Sprite {
            width,
            height,
            planes: [luma, chroma(1), chroma(2)],
            alpha,
        }
    }

    /// A sprite of the given planes, chroma at half size, and opacity.
    pub(crate) fn from_planes(
        width: u32,
        height: u32,
        planes: [Vec<u8>; 3],
        alpha: Vec<u8>,
    ) -> Sprite {
        debug_assert_eq!(alpha.len(), (width * height) as usize);
        Sprite {
            width,
            height,
            planes,
            alpha,
        }
    }

    /// Restore tightly packed YUV420 planes and a full-size alpha plane.
    pub fn try_from_planes(
        width: u32,
        height: u32,
        planes: [Vec<u8>; 3],
        alpha: Vec<u8>,
    ) -> Option<Self> {
        let n = width.checked_mul(height)? as usize;
        (n > 0
            && width.is_multiple_of(2)
            && height.is_multiple_of(2)
            && alpha.len() == n
            && planes[0].len() == n
            && planes[1].len() == n / 4
            && planes[2].len() == n / 4)
            .then(|| Self::from_planes(width, height, planes, alpha))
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

/// Whether text can be drawn without naming a font file.
pub fn has_system_font() -> bool {
    crate::font::load(None).is_ok()
}

/// The family of the font a text with no font of its own is drawn with;
/// `None` when no font is installed.
pub fn default_font_name() -> Option<String> {
    crate::font::load(None).ok().map(|face| face.name.clone())
}

/// The settings of `style` that `layout` takes, but for its breaks.
pub(crate) fn settings<'a>(style: &Style<'_>, face: &Face, max_width: Option<f32>) -> Settings<'a> {
    Settings {
        size: style.size,
        max_width,
        align: style.align,
        line_height: line_factor(face, style.size, style.line_height),
        breaks: &[],
        letter_spacing: match style.size > 0.0 {
            true => style.letter_spacing / style.size,
            false => 0.0,
        },
        tabular: style.tabular,
    }
}

/// Bumped whenever the same text is drawn differently, so that video
/// pieces cached with text drawn before are not reused.
pub const VERSION: u32 = 2;

/// The distance between lines as a multiple of the font's own, for a
/// `line_height` that is a multiple of the size.
pub(crate) fn line_factor(face: &Face, size: f32, line_height: Option<f32>) -> f32 {
    let natural = face.line_metrics(size)[2];
    match line_height {
        Some(multiple) if natural > 0.0 => multiple * size / natural,
        _ => 1.0,
    }
}

/// Characters of a text that its font lacks and are drawn from another,
/// and those no installed font has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    /// The text's font.
    pub font: String,
    /// The characters each other font draws, by font, in order of use.
    pub fallbacks: Vec<(String, String)>,
    /// Characters drawn as empty boxes.
    pub missing: String,
}

/// Which fonts draw `content` with `font`, a file and the index of the
/// face in it (the system's when `None`).
pub fn coverage(content: &str, font: Option<(&Path, u32)>) -> Result<Coverage> {
    let main = crate::font::load(font)?;
    let mut found = Coverage {
        font: main.name.clone(),
        ..Default::default()
    };
    for paragraph in content.split('\n') {
        let shaped = crate::layout::shape(paragraph, &main, &|_| 0, Default::default());
        let mut starts: Vec<usize> = shaped.glyphs.iter().map(|g| g.cluster).collect();
        starts.sort_unstable();
        starts.dedup();
        let end_of = |at: usize| {
            starts
                .iter()
                .find(|&&s| s > at)
                .copied()
                .unwrap_or(paragraph.len())
        };
        let mut seen = std::collections::HashSet::new();
        for glyph in &shaped.glyphs {
            if !seen.insert(glyph.cluster) {
                continue;
            }
            let chars: String = paragraph[glyph.cluster..end_of(glyph.cluster)]
                .chars()
                .filter(|&c| !crate::font::invisible(c) || c == '\u{200D}' || c == '\u{FE0F}')
                .collect();
            if chars.trim().is_empty() {
                continue;
            }
            if glyph.glyph == 0 {
                if !found.missing.contains(&chars) {
                    found.missing.push_str(&chars);
                }
            } else if glyph.face.id != main.id {
                match found
                    .fallbacks
                    .iter_mut()
                    .find(|(name, _)| *name == glyph.face.name)
                {
                    Some((_, had)) if !had.contains(&chars) => had.push_str(&chars),
                    Some(_) => {}
                    None => found.fallbacks.push((glyph.face.name.clone(), chars)),
                }
            }
        }
    }
    Ok(found)
}

/// Draws `style` into a sprite just large enough to hold it.
pub fn rasterize(style: &Style<'_>) -> Result<Sprite> {
    let drawing = Drawing::new(style)?;
    Ok(drawing.paint(drawing.whole(), &|_| true, true))
}

/// A part of a text's picture: its top-left corner and its size, in
/// pixels of the whole picture, all even so its chroma lines up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) w: usize,
    pub(crate) h: usize,
}

/// A text laid out, with the size of its picture and where its letters
/// go in it: what [`rasterize`] draws, whole or a part at a time.
pub(crate) struct Drawing<'s, 'a> {
    style: &'s Style<'a>,
    pub(crate) layout: crate::layout::Laid<bool>,
    marked: bool,
    left: f32,
    padding: f32,
    /// Room for the shadow on each side, across and down.
    margin: [usize; 2],
    pub(crate) width: u32,
    pub(crate) height: u32,
    outline: Option<([u8; 3], f32)>,
    shadow: Option<Shadow>,
}

impl<'s, 'a> Drawing<'s, 'a> {
    pub(crate) fn new(style: &'s Style<'a>) -> Result<Self> {
        let face = crate::font::load(style.font)?;
        // The highlighted part is laid out with the rest, marked so its glyphs
        // can be colored apart.
        let content = style.content;
        let marked = style
            .highlight
            .and_then(|(part, _)| content.find(part).map(|at| at..at + part.len()))
            .filter(|range| !range.is_empty());
        let pieces: Vec<Piece<bool>> = marked
            .iter()
            .map(|range| Piece {
                start: range.start,
                end: range.end,
                scale: 1.0,
                user: true,
            })
            .collect();
        let layout = crate::layout::lay_out(
            &face,
            content,
            &pieces,
            false,
            &settings(style, &face, Some(style.max_width.max(style.size))),
        );

        // Lines are laid out inside the full wrapping width; keep only the part
        // that has ink, plus room for the background box.
        let inked = || layout.glyphs.iter().filter(|glyph| glyph.width > 0);
        let mut left = inked().map(|glyph| glyph.x).fold(f32::INFINITY, f32::min);
        let mut right = inked()
            .map(|glyph| glyph.x + glyph.width as f32)
            .fold(f32::NEG_INFINITY, f32::max);
        anyhow::ensure!(left <= right, "text has nothing to draw");
        if style.tabular {
            // As wide as the advances too, which do not change with the digits.
            for line in layout.lines.iter().filter(|line| !line.glyphs.is_empty()) {
                (left, right) = (left.min(line.left), right.max(line.right));
            }
        }
        let outline = style.outline.filter(|(_, width)| *width > 0.0);
        let reach = outline.map_or(0.0, |(_, width)| width.ceil());
        let padding = if style.background.is_some() {
            (style.size * 0.3).ceil().max(reach + 2.0)
        } else {
            reach + 2.0
        };
        // Room for the shadow on every side, so the letters stay in the middle.
        let shadow = style.shadow.filter(|shadow| shadow.opacity > 0.0);
        let margin = shadow.map_or([0, 0], |shadow| shadow.reach());
        let even = |pixels: f32| (pixels.ceil() as u32).div_ceil(2) * 2;
        let (width, height) = (
            even(right - left + 2.0 * padding) + 2 * margin[0] as u32,
            even(layout.height + 2.0 * padding) + 2 * margin[1] as u32,
        );
        Ok(Drawing {
            style,
            layout,
            marked: marked.is_some(),
            left,
            padding,
            margin,
            width,
            height,
            outline,
            shadow,
        })
    }

    /// The whole picture.
    pub(crate) fn whole(&self) -> Window {
        Window {
            x: 0,
            y: 0,
            w: self.width as usize,
            h: self.height as usize,
        }
    }

    /// The top-left corner of glyph `index` in the whole picture.
    pub(crate) fn corner(&self, index: usize) -> [isize; 2] {
        let glyph = &self.layout.glyphs[index];
        [
            (glyph.x - self.left + self.padding).round() as isize + self.margin[0] as isize,
            (glyph.y + self.padding).round() as isize + self.margin[1] as isize,
        ]
    }

    /// How far past its glyphs' pictures a letter's outline and shadow
    /// reach, in whole pixels.
    pub(crate) fn reach(&self) -> usize {
        let outline = self.outline.map_or(0, |(_, width)| width.ceil() as usize);
        let shadow = self.shadow.map_or([0, 0], |shadow| shadow.reach());
        outline + shadow[0].max(shadow[1]) + 2
    }

    /// Draws `window` of the picture with the glyphs `drawn` says (by
    /// index), and the background box when `paper`. The whole picture
    /// with every glyph and the box is the text as [`rasterize`] draws it.
    pub(crate) fn paint(
        &self,
        window: Window,
        drawn: &dyn Fn(usize) -> bool,
        paper: bool,
    ) -> Sprite {
        let style = self.style;
        let margin = self.margin;
        let (w, h) = (window.w, window.h);
        let (full_w, full_h) = (self.width as usize, self.height as usize);

        let mut coverage = vec![0u8; w * h];
        let mut lit = vec![0u8; if self.marked { w * h } else { 0 }];
        // Glyphs in color (emoji): how much of each pixel they cover, and their
        // Y'CbCr there.
        let mut own: Vec<(u8, [f32; 3])> = Vec::new();
        for (index, glyph) in self.layout.glyphs.iter().enumerate() {
            if glyph.width == 0 || !drawn(index) {
                continue;
            }
            let raster = &glyph.raster;
            let [x0, y0] = self.corner(index);
            let (x0, y0) = (x0 - window.x as isize, y0 - window.y as isize);
            if raster.color.is_some() && own.is_empty() {
                own = vec![(0, [0.0; 3]); w * h];
            }
            for row in 0..raster.height {
                for column in 0..raster.width {
                    let (x, y) = (x0 + column as isize, y0 + row as isize);
                    if (0..w as isize).contains(&x) && (0..h as isize).contains(&y) {
                        let at = y as usize * w + x as usize;
                        let from = row * raster.width + column;
                        let value = raster.alpha[from];
                        coverage[at] = coverage[at].max(value);
                        if let Some(colors) = &raster.color {
                            if value >= own[at].0 {
                                own[at] = (value, rgb_to_yuv709(colors[from]).map(f32::from));
                            }
                        } else if glyph.user {
                            lit[at] = lit[at].max(value);
                        }
                    }
                }
            }
        }
        let ink = rgb_to_yuv709(style.color).map(f32::from);
        let accent = style
            .highlight
            .map_or(ink, |(_, color)| rgb_to_yuv709(color).map(f32::from));
        let (paper, paper_opacity) = match style.background.filter(|_| paper) {
            Some((color, opacity)) => {
                (rgb_to_yuv709(color).map(f32::from), opacity.clamp(0.0, 1.0))
            }
            None => (ink, 0.0),
        };
        let (line, contour) = match self.outline {
            Some((color, width)) => (
                rgb_to_yuv709(color).map(f32::from),
                dilate(&coverage, w, h, width),
            ),
            None => (ink, Vec::new()),
        };
        // The shadow of the letters and their contour.
        let shade = self.shadow.map(|shadow| {
            let cover: Vec<f32> = match contour.is_empty() {
                true => coverage.iter().map(|&v| v as f32 / 255.0).collect(),
                false => coverage
                    .iter()
                    .zip(&contour)
                    .map(|(&a, &b)| a.max(b) as f32 / 255.0)
                    .collect(),
            };
            let opacity = shadow.opacity.clamp(0.0, 1.0);
            let cast = shadow
                .cast(&cover, w, h)
                .into_iter()
                .map(|v| v * opacity)
                .collect::<Vec<f32>>();
            (rgb_to_yuv709(shadow.color).map(f32::from), cast)
        });
        // The box stays where it is without the shadow's room around it.
        let inside = |at: usize| {
            let (x, y) = (at % w + window.x, at / w + window.y);
            (margin[0]..full_w - margin[0]).contains(&x)
                && (margin[1]..full_h - margin[1]).contains(&y)
        };
        // Each pixel is ink over the contour over the shadow over paper; its
        // color is their mix and its alpha what they let through together.
        let mut alpha = vec![0u8; w * h];
        let mut color = vec![[0f32; 3]; w * h];
        for (at, &covered) in coverage.iter().enumerate() {
            let ink_share = covered as f32 / 255.0;
            // Where highlighted letters cover the pixel, the ink takes their color.
            let lit_share = match (lit.get(at), covered) {
                (Some(&value), 1..) => value as f32 / covered as f32,
                _ => 0.0,
            };
            let ink: [f32; 3] = [0, 1, 2].map(|c| ink[c] + (accent[c] - ink[c]) * lit_share);
            // Glyphs in color keep their own: the text's color and the
            // highlight's do not tint them.
            let ink: [f32; 3] = match own.get(at) {
                Some(&(value, color)) if value > 0 && covered > 0 => {
                    let share = (value as f32 / covered as f32).min(1.0);
                    [0, 1, 2].map(|c| ink[c] + (color[c] - ink[c]) * share)
                }
                _ => ink,
            };
            let line_share = contour.get(at).map_or(0.0, |&c| c as f32 / 255.0) * (1.0 - ink_share);
            let Some((shade_color, cast)) = &shade else {
                let paper_share = paper_opacity * (1.0 - ink_share - line_share);
                let total = ink_share + line_share + paper_share;
                alpha[at] = (total * 255.0).round() as u8;
                color[at] = match total > 0.0 {
                    true => [0, 1, 2].map(|c| {
                        (ink[c] * ink_share + line[c] * line_share + paper[c] * paper_share) / total
                    }),
                    false => ink,
                };
                continue;
            };
            let shade_share = cast[at] * (1.0 - ink_share - line_share);
            let paper_share = match inside(at) {
                true => paper_opacity * (1.0 - ink_share - line_share - shade_share),
                false => 0.0,
            };
            let total = ink_share + line_share + shade_share + paper_share;
            alpha[at] = (total * 255.0).round() as u8;
            color[at] = match total > 0.0 {
                true => [0, 1, 2].map(|c| {
                    (ink[c] * ink_share
                        + line[c] * line_share
                        + shade_color[c] * shade_share
                        + paper[c] * paper_share)
                        / total
                }),
                false => ink,
            };
        }
        Sprite::from_colors(w as u32, h as u32, &color, alpha, ink)
    }
}

/// Grows the inked area by `radius` pixels in every direction: each pixel
/// takes the strongest coverage within a disc around it.
pub(crate) fn dilate(coverage: &[u8], w: usize, h: usize, radius: f32) -> Vec<u8> {
    let reach = radius.ceil() as isize;
    // A disc is a stack of rows, each as wide as the circle is at its height.
    let widths: Vec<usize> = (-reach..=reach)
        .map(|dy| (radius * radius - (dy * dy) as f32).max(0.0).sqrt().round() as usize)
        .collect();
    // The coverage with each pixel the strongest `half` pixels either side,
    // for each `half` in turn, each from the one before: the strongest of a
    // pixel and its two neighbours there. Each goes into the rows `dy` away
    // whose part of the disc is as wide as soon as it is made, so that its
    // cost grows with the radius rather than with its square.
    let mut wide = coverage.to_vec();
    let mut next = vec![0u8; w * h];
    let mut out = vec![0u8; w * h];
    for half in 0..=widths.iter().copied().max().unwrap_or(0) {
        if half > 0 && w > 0 {
            for (from, to) in wide.chunks_exact(w).zip(next.chunks_exact_mut(w)) {
                to[0] = from[0].max(from[1.min(w - 1)]);
                to[w - 1] = from[w - 1].max(from[w.saturating_sub(2)]);
                if w > 2 {
                    for (slot, ((&a, &b), &c)) in to[1..w - 1]
                        .iter_mut()
                        .zip(from.iter().zip(&from[1..]).zip(&from[2..]))
                    {
                        *slot = a.max(b).max(c);
                    }
                }
            }
            std::mem::swap(&mut wide, &mut next);
        }
        for (dy, _) in (-reach..=reach)
            .zip(&widths)
            .filter(|&(_, &width)| width == half)
        {
            for y in 0..h {
                let from = y as isize + dy;
                if !(0..h as isize).contains(&from) {
                    continue;
                }
                let source = &wide[from as usize * w..][..w];
                for (slot, &value) in out[y * w..][..w].iter_mut().zip(source) {
                    *slot = (*slot).max(value);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod outline_tests {
    use super::*;

    #[test]
    fn dilating_a_dot_makes_a_disc() {
        let (w, h) = (21, 21);
        let mut dot = vec![0u8; w * h];
        dot[10 * w + 10] = 255;
        let disc = dilate(&dot, w, h, 5.0);
        assert_eq!(disc[10 * w + 15], 255);
        assert_eq!(disc[15 * w + 10], 255);
        // The corner of the bounding square is outside the disc.
        assert_eq!(disc[15 * w + 15], 0);
        assert_eq!(disc[10 * w + 16], 0);
    }

    #[test]
    fn dilating_takes_the_strongest_coverage_within_each_row_of_the_disc() {
        // Against each pixel's window of each row of the disc, cut at the
        // edges, on a pattern with no two pixels alike nearby.
        for (w, h, radius) in [
            (23, 17, 4.6_f32),
            (9, 30, 1.0),
            (1, 5, 2.0),
            (6, 2, 7.3),
            (40, 1, 0.4),
        ] {
            let coverage: Vec<u8> = (0..w * h)
                .map(|i| ((i * 2_654_435_761usize) >> 7) as u8)
                .collect();
            let reach = radius.ceil() as isize;
            let mut expected = vec![0u8; w * h];
            for y in 0..h as isize {
                for x in 0..w as isize {
                    for dy in -reach..=reach {
                        let half =
                            (radius * radius - (dy * dy) as f32).max(0.0).sqrt().round() as isize;
                        for dx in -half..=half {
                            let (sx, sy) = (x + dx, y + dy);
                            if (0..w as isize).contains(&sx) && (0..h as isize).contains(&sy) {
                                let at = (y as usize) * w + x as usize;
                                expected[at] =
                                    expected[at].max(coverage[sy as usize * w + sx as usize]);
                            }
                        }
                    }
                }
            }
            assert_eq!(
                dilate(&coverage, w, h, radius),
                expected,
                "{w}x{h} by {radius}"
            );
        }
    }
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
            outline: None,
            highlight: None,
            line_height: None,
            font: None,
            ..Style::default()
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
                font: Some((Path::new("/nonexistent.ttf"), 0)),
                ..style("x")
            })
            .is_err()
        );
    }

    #[test]
    fn an_outline_surrounds_the_letters_and_a_highlight_recolors_part_of_them() {
        if !has_system_font() {
            eprintln!("skipped: no system font installed");
            return;
        }
        let plain = rasterize(&style("HH")).unwrap();
        let styled = rasterize(&Style {
            outline: Some(([0, 0, 0], 4.0)),
            highlight: Some(("H", [255, 0, 0])),
            ..style("HH")
        })
        .unwrap();
        // The contour makes the sprite wider and adds opaque dark pixels.
        assert!(
            styled.width >= plain.width + 6,
            "{} vs {}",
            styled.width,
            plain.width
        );
        let pixels = || (0..styled.height).flat_map(|y| (0..styled.width).map(move |x| (x, y)));
        let luma = |x: u32, y: u32| styled.planes[0][(y * styled.width + x) as usize];
        let v = |x: u32, y: u32| styled.planes[2][((y / 2) * (styled.width / 2) + x / 2) as usize];
        let dark = pixels()
            .filter(|&(x, y)| styled.alpha_at(x, y) == 255 && luma(x, y) < 30)
            .count();
        assert!(dark > 200, "{dark} outline pixels");
        // Only the first H is red: red has a high V, white a neutral one.
        let half = styled.width / 2;
        let red = |side: std::ops::Range<u32>| {
            pixels()
                .filter(|(x, _)| side.contains(x))
                .filter(|&(x, y)| styled.alpha_at(x, y) == 255 && v(x, y) > 200)
                .count()
        };
        assert!(red(0..half) > 100, "{}", red(0..half));
        assert_eq!(red(half..styled.width), 0);
    }

    #[test]
    fn line_height_sets_the_distance_between_lines() {
        if !has_system_font() {
            eprintln!("skipped: no system font installed");
            return;
        }
        let height = |line_height| {
            rasterize(&Style {
                line_height,
                ..style("A\nA")
            })
            .unwrap()
            .height as f32
        };
        // A second line one size further down, then two sizes.
        let (one, two) = (height(Some(1.0)), height(Some(2.0)));
        assert!((two - one - 40.0).abs() <= 2.0, "{one} {two}");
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

#[cfg(test)]
mod typography_tests {
    use super::*;

    fn style(content: &str) -> Style<'_> {
        Style {
            content,
            ..Style::default()
        }
    }

    /// Columns of `sprite` with ink, from the first to the last.
    fn ink_span(sprite: &Sprite) -> u32 {
        let inked = |x: u32| (0..sprite.height).any(|y| sprite.alpha_at(x, y) > 128);
        let first = (0..sprite.width).find(|&x| inked(x)).unwrap();
        let last = (0..sprite.width).rev().find(|&x| inked(x)).unwrap();
        last - first
    }

    #[test]
    fn letter_spacing_goes_between_clusters_only() {
        if !has_system_font() {
            return;
        }
        let spaced = |content, spacing| {
            rasterize(&Style {
                letter_spacing: spacing,
                ..style(content)
            })
            .unwrap()
        };
        // Three gaps between four letters, none after the last.
        let (tight, wide) = (spaced("HHHH", 0.0), spaced("HHHH", 6.0));
        let grown = ink_span(&wide) as i32 - ink_span(&tight) as i32;
        assert!((grown - 18).abs() <= 1, "{grown}");
        // Negative tightens.
        assert!(ink_span(&spaced("HHHH", -3.0)) < ink_span(&tight));
        // A letter and its mark are one cluster: one gap between two.
        let grown =
            ink_span(&spaced("x\u{301}x", 6.0)) as i32 - ink_span(&spaced("x\u{301}x", 0.0)) as i32;
        assert!((grown - 6).abs() <= 1, "{grown}");
        // Joined Arabic letters keep their joins: the word is unchanged.
        let (plain, joined) = (spaced("بيت", 0.0), spaced("بيت", 6.0));
        assert_eq!((plain.width, plain.height), (joined.width, joined.height));
        assert_eq!(plain.alpha, joined.alpha);
        // Ligatures are turned off: "fi" becomes two clusters, spaced.
        let grown = ink_span(&spaced("fi", 6.0)) as i32 - ink_span(&spaced("fi", 0.0)) as i32;
        assert!(grown >= 5, "{grown}");
    }

    #[test]
    fn a_shadow_falls_under_the_letters_without_changing_them() {
        if !has_system_font() {
            return;
        }
        let plain = rasterize(&Style {
            outline: Some(([0, 0, 0], 2.0)),
            ..style("Hi")
        })
        .unwrap();
        let red = [255, 0, 0];
        let hard = Shadow {
            color: red,
            opacity: 1.0,
            offset: [5.0, 4.0],
            blur: 0.0,
        };
        let shadowed = rasterize(&Style {
            outline: Some(([0, 0, 0], 2.0)),
            shadow: Some(hard),
            ..style("Hi")
        })
        .unwrap();
        // It grows by the shadow's reach on every side, so the text stays
        // in the middle.
        let [mx, my] = hard.reach().map(|v| v as u32);
        assert_eq!((mx, my), (5, 4));
        assert_eq!(shadowed.width, plain.width + 2 * mx);
        assert_eq!(shadowed.height, plain.height + 2 * my);
        let luma = |s: &Sprite, x: u32, y: u32| s.planes[0][(y * s.width + x) as usize];
        let (mut letters, mut shade, mut reddish) = (0, 0, 0);
        for y in 0..plain.height {
            for x in 0..plain.width {
                let (sx, sy) = (x + mx, y + my);
                if plain.alpha_at(x, y) == 255 {
                    // The letters and their contour are drawn as before.
                    assert_eq!(shadowed.alpha_at(sx, sy), 255);
                    assert_eq!(luma(&shadowed, sx, sy), luma(&plain, x, y), "{x},{y}");
                    letters += 1;
                    // Their shadow is where they are, moved, wherever
                    // nothing else is drawn over it.
                    let (dx, dy) = (x + 5, y + 4);
                    if dx < plain.width && dy < plain.height && plain.alpha_at(dx, dy) == 0 {
                        assert_eq!(shadowed.alpha_at(dx + mx, dy + my), 255);
                        let v = shadowed.planes[2]
                            [(((dy + my) / 2) * (shadowed.width / 2) + (dx + mx) / 2) as usize];
                        assert_eq!(luma(&shadowed, dx + mx, dy + my), 63, "red luma");
                        // Chroma is shared by 2×2 pixels, some of them contour.
                        reddish += usize::from(v > 200);
                        shade += 1;
                    }
                }
            }
        }
        assert!(letters > 100 && shade > 20, "{letters} {shade}");
        assert!(reddish * 2 > shade, "{reddish} of {shade}");

        // A softer shadow spreads further and is fainter at its strongest
        // where it falls clear of the letters.
        let soft = |blur: f32| {
            let sprite = rasterize(&Style {
                shadow: Some(Shadow {
                    blur,
                    offset: [0.0, 0.0],
                    ..hard
                }),
                ..style("I")
            })
            .unwrap();
            let spread = (0..sprite.height)
                .flat_map(|y| (0..sprite.width).map(move |x| (x, y)))
                .filter(|&(x, y)| sprite.alpha_at(x, y) > 0)
                .count();
            (sprite.width, spread)
        };
        let (a, b, c) = (soft(0.0), soft(4.0), soft(10.0));
        assert!(a.0 < b.0 && b.0 < c.0, "{a:?} {b:?} {c:?}");
        assert!(a.1 < b.1 && b.1 < c.1, "{a:?} {b:?} {c:?}");
    }

    #[test]
    fn tabular_digits_keep_a_changing_number_still() {
        if !has_system_font() {
            return;
        }
        let face = crate::font::load(None).unwrap();
        // Every digit advances as far as the others.
        let tabular = crate::layout::Shaping {
            features: &[],
            tabular: true,
        };
        let shaped = crate::layout::shape("0123456789", &face, &|_| 0, tabular);
        let first = shaped.glyphs[0].advance;
        assert!(shaped.glyphs.iter().all(|g| g.advance == first));
        // Equalized by hand when the font has no tnum: narrow digits get
        // the widest one's advance, their picture centered in it.
        let mut glyphs = crate::layout::shape("1x1", &face, &|_| 0, Default::default()).glyphs;
        let one = glyphs[0].advance;
        crate::layout::tabulate("1x1", &mut glyphs, 3, one + 100.0);
        assert_eq!(glyphs[0].advance, one + 100.0);
        assert_eq!(glyphs[0].offset[0], 50.0);
        assert_eq!(glyphs[2].advance, one + 100.0);
        assert_ne!(glyphs[1].advance, one + 100.0, "x is not a digit");

        // A centered counter: the picture keeps its width and the word
        // after the number keeps its place whatever the digit.
        let drawn = |content| {
            rasterize(&Style {
                tabular: true,
                ..style(content)
            })
            .unwrap()
        };
        let pictures: Vec<Sprite> = ["1 users", "8 users", "4 users", "7 users"]
            .into_iter()
            .map(drawn)
            .collect();
        let width = pictures[0].width;
        assert!(pictures.iter().all(|p| p.width == width));
        let word = |p: &Sprite| -> Vec<u8> {
            (0..p.height)
                .flat_map(|y| (width / 2..width).map(move |x| (x, y)))
                .map(|(x, y)| p.alpha_at(x, y))
                .collect()
        };
        assert!(pictures.iter().all(|p| word(p) == word(&pictures[0])));
        // Proportional: cut to the ink, the picture's width follows the digit.
        let plain = |content| rasterize(&style(content)).unwrap().width;
        assert_ne!(plain("1 users"), plain("8 users"));
    }
}
