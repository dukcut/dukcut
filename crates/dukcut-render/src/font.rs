//! Fonts: the one a text names, the system's, and those that stand in for
//! characters it lacks; and their glyphs as pictures, kept once drawn.
//!
//! Fallback fonts are looked for among the installed ones in a fixed order
//! (see [`candidates`]), so the same machine always picks the same font.
//! The system's fonts are only listed when a text needs one: the first
//! time a text names no font, or has a character its font lacks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use read_fonts::model::glyph::color::{Brush, ColorStop, PaintSink};
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::tables::colr::{CompositeMode, Extend};
use read_fonts::types::{BoundingBox, GlyphId, Matrix, Tag};
use read_fonts::{FontRef, TableProvider};

/// One font, ready to shape with and to draw glyphs from.
pub(crate) struct Face {
    /// Its place among the faces loaded so far, which glyphs are kept by.
    pub(crate) id: usize,
    pub(crate) font: harfrust::Font,
    /// Its family name, for messages.
    pub(crate) name: String,
    /// Whether it has glyphs in color (`CBDT`, `sbix` or `COLR`).
    pub(crate) color: bool,
    /// Its outlines as `fontdue` draws them, parsed the first time a glyph
    /// is drawn from it (a large font takes a while).
    outlines: OnceLock<Option<fontdue::Font>>,
    data: Arc<Vec<u8>>,
    index: u32,
    upem: f32,
}

impl Face {
    /// Pixels per font unit at `size` pixels to the em.
    pub(crate) fn scale(&self, size: f32) -> f32 {
        size / self.upem
    }

    fn outlines(&self) -> Option<&fontdue::Font> {
        self.outlines
            .get_or_init(|| parse(&self.data, self.index).ok())
            .as_ref()
    }

    /// Ascent, descent (negative) and the distance from one baseline to
    /// the next at `size`, each rounded up to a whole pixel.
    pub(crate) fn line_metrics(&self, size: f32) -> [f32; 3] {
        if let Some(metrics) = self
            .outlines()
            .and_then(|f| f.horizontal_line_metrics(size))
        {
            return [
                metrics.ascent.ceil(),
                metrics.descent.ceil(),
                metrics.new_line_size.ceil(),
            ];
        }
        let metrics = self.font.metrics();
        let line = metrics.typo_line.filter(|_| metrics.use_typo_metrics);
        let (ascent, descent, gap) = match line.or(metrics.hhea_line) {
            Some(line) => (
                line.ascender.to_f32(),
                line.descender.to_f32(),
                line.line_gap.to_f32(),
            ),
            None => (self.upem * 0.8, -self.upem * 0.2, 0.0),
        };
        let scale = self.scale(size);
        [
            (ascent * scale).ceil(),
            (descent * scale).ceil(),
            ((ascent - descent + gap) * scale).ceil(),
        ]
    }
}

fn parse(data: &[u8], index: u32) -> Result<fontdue::Font> {
    let settings = fontdue::FontSettings {
        collection_index: index,
        ..Default::default()
    };
    fontdue::Font::from_bytes(data, settings)
        .map_err(|error| anyhow::anyhow!("unusable font: {error}"))
}

/// Where a face comes from: a file and the font's index in it.
type Origin = (PathBuf, u32);

#[derive(Default)]
struct Loaded {
    faces: Vec<Arc<Face>>,
    by_origin: HashMap<Origin, usize>,
    /// The font each text with no font of its own uses.
    default: Option<usize>,
}

fn loaded() -> &'static Mutex<Loaded> {
    static LOADED: OnceLock<Mutex<Loaded>> = OnceLock::new();
    LOADED.get_or_init(Default::default)
}

/// The face at `index` of the font file `path`, read once.
fn open(path: &Path, index: u32) -> Result<Arc<Face>> {
    let origin = (path.to_path_buf(), index);
    {
        let loaded = loaded().lock().unwrap();
        if let Some(&at) = loaded.by_origin.get(&origin) {
            return Ok(loaded.faces[at].clone());
        }
    }
    let data =
        std::fs::read(path).with_context(|| format!("cannot read font {}", path.display()))?;
    let data = Arc::new(data);
    let probe = FontRef::from_index(&data, index)
        .map_err(|error| anyhow::anyhow!("unusable font: {error}"))
        .with_context(|| format!("font {}", path.display()))?;
    let color = [b"CBDT", b"sbix", b"COLR"]
        .iter()
        .any(|tag| probe.table_data(Tag::new(tag)).is_some());
    let font = harfrust::Font::new(data.as_ref().clone(), index)
        .with_context(|| format!("font {} is not a font that can be read", path.display()))?;
    let name = family(&probe).unwrap_or_else(|| {
        path.file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
    });
    let upem = font.units_per_em().max(1) as f32;
    let mut loaded = loaded().lock().unwrap();
    if let Some(&at) = loaded.by_origin.get(&origin) {
        return Ok(loaded.faces[at].clone());
    }
    let face = Arc::new(Face {
        id: loaded.faces.len(),
        font,
        name,
        color,
        outlines: OnceLock::new(),
        data,
        index,
        upem,
    });
    // A font that names itself as a font file must draw letters.
    if !color && face.outlines().is_none() {
        anyhow::bail!("font {}: unusable font, it has no outlines", path.display());
    }
    loaded.by_origin.insert(origin, face.id);
    loaded.faces.push(face.clone());
    Ok(face)
}

/// The family name a font gives itself.
fn family(font: &FontRef<'_>) -> Option<String> {
    let name = font.name().ok()?;
    let data = name.string_data();
    [16u16, 1].iter().find_map(|&id| {
        let records = name.name_record().iter();
        let found: Vec<_> = records.filter(|r| r.name_id().to_u16() == id).collect();
        let pick = found
            .iter()
            .find(|r| r.platform_id() == 3 && r.language_id() == 0x409)
            .or(found.first())?;
        let text: String = pick.string(data).ok()?.chars().collect();
        (!text.is_empty()).then_some(text)
    })
}

/// The font a text uses: the face at an index of a file, or a common
/// system sans-serif font when `None`.
pub(crate) fn load(file: Option<(&Path, u32)>) -> Result<Arc<Face>> {
    if let Some((path, index)) = file {
        return open(path, index);
    }
    {
        let loaded = loaded().lock().unwrap();
        if let Some(at) = loaded.default {
            return Ok(loaded.faces[at].clone());
        }
    }
    let database = system();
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
    let first = || candidates().iter().find(|c| !c.color).map(|c| c.id);
    let id = named
        .or_else(first)
        .context("no fonts are installed; set the text's font to a .ttf or .otf file")?;
    let (path, index) = origin_of(id).context("system font could not be read")?;
    let face = open(&path, index).context("system font could not be read")?;
    loaded().lock().unwrap().default = Some(face.id);
    Ok(face)
}

/// The fonts installed on this machine, listed once.
pub(crate) fn system() -> &'static fontdb::Database {
    static SYSTEM: OnceLock<fontdb::Database> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        database
    })
}

fn origin_of(id: fontdb::ID) -> Option<Origin> {
    match system().face_source(id)? {
        (fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _), index) => {
            Some((path, index))
        }
        (fontdb::Source::Binary(_), _) => None,
    }
}

/// An installed font that may stand in for another.
struct Candidate {
    id: fontdb::ID,
    origin: Origin,
    color: bool,
}

/// Every installed font, in the order fallback tries them: common sans-serif
/// families first, then other Noto Sans fonts, then the rest; fonts drawn
/// in color and catch-all fonts of rough bitmaps (Unifont) last; upright
/// regular faces before others; then by family name and file, so the order
/// is the same every time on the same machine.
fn candidates() -> &'static [Candidate] {
    static CANDIDATES: OnceLock<Vec<Candidate>> = OnceLock::new();
    CANDIDATES.get_or_init(|| {
        let database = system();
        let mut found: Vec<(_, Candidate)> = database
            .faces()
            .filter_map(|info| {
                let origin = origin_of(info.id)?;
                let color = database
                    .with_face_data(info.id, |data, index| {
                        FontRef::from_index(data, index).is_ok_and(|font| {
                            [b"CBDT", b"sbix", b"COLR"]
                                .iter()
                                .any(|tag| font.table_data(Tag::new(tag)).is_some())
                        })
                    })
                    .unwrap_or(false);
                let family = info
                    .families
                    .first()
                    .map_or_else(String::new, |(name, _)| name.clone());
                let tier = match family.as_str() {
                    _ if color => 3,
                    "DejaVu Sans" | "Noto Sans" | "Liberation Sans" | "Arial" | "Helvetica"
                    | "FreeSans" => 0,
                    name if name.starts_with("Noto Sans") => 1,
                    name if name.contains("Unifont") || name.contains("Last Resort") => 4,
                    _ => 2,
                };
                let key = (
                    tier,
                    info.monospaced,
                    info.style != fontdb::Style::Normal,
                    (info.weight.0 as i32 - 400).abs(),
                    family,
                    origin.clone(),
                );
                Some((
                    key,
                    Candidate {
                        id: info.id,
                        origin,
                        color,
                    },
                ))
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.dedup_by(|a, b| a.1.origin == b.1.origin);
        found.into_iter().map(|(_, candidate)| candidate).collect()
    })
}

/// Whether a character is left out when asking if a font has a text:
/// spaces, joiners and selectors, which a font may leave unmapped.
pub(crate) fn invisible(c: char) -> bool {
    c.is_whitespace()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0000}'..='\u{E007F}' | '\u{E0100}'..='\u{E01EF}' | '\u{20E3}')
}

/// The installed font that best stands in for `text`, which the fonts in
/// `tried` could not draw: the first in [`candidates`] order that has all
/// of it, else the first that has its first character. Fonts in color
/// come first when `emoji`.
pub(crate) fn fallback(text: &str, emoji: bool, tried: &[usize]) -> Option<Arc<Face>> {
    type Key = (String, bool, Vec<usize>);
    static CHOSEN: OnceLock<Mutex<HashMap<Key, Option<Origin>>>> = OnceLock::new();
    let key = (text.to_string(), emoji, tried.to_vec());
    let chosen = CHOSEN.get_or_init(Default::default);
    let known = chosen.lock().unwrap().get(&key).cloned();
    let origin = match known {
        Some(origin) => origin,
        None => {
            let origin = choose(text, emoji, tried);
            chosen.lock().unwrap().insert(key, origin.clone());
            origin
        }
    };
    let (path, index) = origin?;
    open(&path, index).ok()
}

fn choose(text: &str, emoji: bool, tried: &[usize]) -> Option<Origin> {
    let wanted: Vec<char> = text.chars().filter(|&c| !invisible(c)).collect();
    let first = *wanted.first()?;
    let tried: Vec<Origin> = {
        let loaded = loaded().lock().unwrap();
        tried
            .iter()
            .filter_map(|&id| {
                loaded
                    .by_origin
                    .iter()
                    .find(|(_, at)| **at == id)
                    .map(|(origin, _)| origin.clone())
            })
            .collect()
    };
    let order = candidates()
        .iter()
        .filter(|c| c.color)
        .filter(|_| emoji)
        .chain(candidates().iter().filter(|c| !emoji || !c.color))
        .filter(|c| !tried.contains(&c.origin));
    let mut partial = None;
    for candidate in order {
        let covers = system()
            .with_face_data(candidate.id, |data, index| {
                let Ok(cmap) = FontRef::from_index(data, index).and_then(|font| font.cmap()) else {
                    return (false, false);
                };
                let has = |c: char| cmap.map_codepoint(c).is_some_and(|g| g.to_u32() != 0);
                (wanted.iter().all(|&c| has(c)), has(first))
            })
            .unwrap_or((false, false));
        match covers {
            (true, _) => return Some(candidate.origin.clone()),
            (false, true) if partial.is_none() => partial = Some(candidate.origin.clone()),
            _ => {}
        }
    }
    partial
}

/// Whether `c` is drawn as an emoji even without a variation selector
/// (Unicode's `Emoji_Presentation`).
pub(crate) fn emoji_presentation(c: char) -> bool {
    const RANGES: &[(u32, u32)] = &[
        (0x231A, 0x231B),
        (0x23E9, 0x23EC),
        (0x23F0, 0x23F0),
        (0x23F3, 0x23F3),
        (0x25FD, 0x25FE),
        (0x2614, 0x2615),
        (0x2648, 0x2653),
        (0x267F, 0x267F),
        (0x2693, 0x2693),
        (0x26A1, 0x26A1),
        (0x26AA, 0x26AB),
        (0x26BD, 0x26BE),
        (0x26C4, 0x26C5),
        (0x26CE, 0x26CE),
        (0x26D4, 0x26D4),
        (0x26EA, 0x26EA),
        (0x26F2, 0x26F3),
        (0x26F5, 0x26F5),
        (0x26FA, 0x26FA),
        (0x26FD, 0x26FD),
        (0x2705, 0x2705),
        (0x270A, 0x270B),
        (0x2728, 0x2728),
        (0x274C, 0x274C),
        (0x274E, 0x274E),
        (0x2753, 0x2755),
        (0x2757, 0x2757),
        (0x2795, 0x2797),
        (0x27B0, 0x27B0),
        (0x27BF, 0x27BF),
        (0x2B1B, 0x2B1C),
        (0x2B50, 0x2B50),
        (0x2B55, 0x2B55),
        (0x1F004, 0x1F004),
        (0x1F0CF, 0x1F0CF),
        (0x1F18E, 0x1F18E),
        (0x1F191, 0x1F19A),
        (0x1F1E6, 0x1F1FF),
        (0x1F201, 0x1F201),
        (0x1F21A, 0x1F21A),
        (0x1F22F, 0x1F22F),
        (0x1F232, 0x1F236),
        (0x1F238, 0x1F23A),
        (0x1F250, 0x1F251),
        (0x1F300, 0x1F320),
        (0x1F32D, 0x1F335),
        (0x1F337, 0x1F37C),
        (0x1F37E, 0x1F393),
        (0x1F3A0, 0x1F3CA),
        (0x1F3CF, 0x1F3D3),
        (0x1F3E0, 0x1F3F0),
        (0x1F3F4, 0x1F3F4),
        (0x1F3F8, 0x1F43E),
        (0x1F440, 0x1F440),
        (0x1F442, 0x1F4FC),
        (0x1F4FF, 0x1F53D),
        (0x1F54B, 0x1F54E),
        (0x1F550, 0x1F567),
        (0x1F57A, 0x1F57A),
        (0x1F595, 0x1F596),
        (0x1F5A4, 0x1F5A4),
        (0x1F5FB, 0x1F64F),
        (0x1F680, 0x1F6C5),
        (0x1F6CC, 0x1F6CC),
        (0x1F6D0, 0x1F6D2),
        (0x1F6D5, 0x1F6D7),
        (0x1F6DC, 0x1F6DF),
        (0x1F6EB, 0x1F6EC),
        (0x1F6F4, 0x1F6FC),
        (0x1F7E0, 0x1F7EB),
        (0x1F7F0, 0x1F7F0),
        (0x1F90C, 0x1F93A),
        (0x1F93C, 0x1F945),
        (0x1F947, 0x1F9FF),
        (0x1FA70, 0x1FAFF),
    ];
    let c = c as u32;
    RANGES
        .binary_search_by(|&(low, high)| {
            if high < c {
                std::cmp::Ordering::Less
            } else if low > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The emoji in `text`, as byte ranges: each a whole sequence (a ZWJ
/// family, a skin tone, a flag, a keycap, a character followed by
/// variation selector 16), to be drawn from a color font.
pub(crate) fn emoji(text: &str) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |i: usize| chars.get(i).map(|&(_, c)| c);
    let byte = |i: usize| chars.get(i).map_or(text.len(), |&(b, _)| b);
    let regional = |c: Option<char>| matches!(c, Some('\u{1F1E6}'..='\u{1F1FF}'));
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(c) = at(i) {
        let next = at(i + 1);
        let starts = (emoji_presentation(c) && next != Some('\u{FE0E}'))
            || next == Some('\u{FE0F}')
            || (matches!(c, '0'..='9' | '#' | '*') && next == Some('\u{20E3}'));
        if !starts {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if regional(Some(c)) && regional(at(j)) {
            j += 1;
        }
        loop {
            while matches!(
                at(j),
                Some(
                    '\u{FE0F}' | '\u{20E3}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}',
                )
            ) {
                j += 1;
            }
            if at(j) == Some('\u{200D}') && at(j + 1).is_some() {
                j += 2;
                continue;
            }
            break;
        }
        found.push(byte(i)..byte(j));
        i = j;
    }
    found
}

/// A glyph drawn at one size: its opacity, and its own colors when it has
/// them, placed relative to the pen on the baseline (y grows down).
pub(crate) struct Raster {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) alpha: Vec<u8>,
    /// R'G'B' of each pixel, for a glyph in color.
    pub(crate) color: Option<Vec<[u8; 3]>>,
}

/// `glyph` of `face` drawn `size` pixels to the em, drawn once and kept.
pub(crate) fn raster(face: &Face, glyph: u32, size: f32) -> Arc<Raster> {
    type Key = (usize, u32, u32);
    static DRAWN: OnceLock<Mutex<HashMap<Key, Arc<Raster>>>> = OnceLock::new();
    let key = (face.id, glyph, size.to_bits());
    let drawn = DRAWN.get_or_init(Default::default);
    if let Some(found) = drawn.lock().unwrap().get(&key) {
        return found.clone();
    }
    let made = Arc::new(draw(face, glyph, size));
    let mut drawn = drawn.lock().unwrap();
    // Bounded, for long renders with text of many sizes.
    if drawn.len() > 20_000 {
        drawn.clear();
    }
    drawn.insert(key, made.clone());
    made
}

fn draw(face: &Face, glyph: u32, size: f32) -> Raster {
    if face.color
        && let Some(raster) = colr(face, glyph, size).or_else(|| bitmap(face, glyph, size))
    {
        return raster;
    }
    match face.outlines() {
        Some(outlines) if glyph <= u16::MAX as u32 => {
            let (metrics, alpha) = outlines.rasterize_indexed(glyph as u16, size);
            Raster {
                left: metrics.xmin,
                top: -(metrics.height as i32) - metrics.ymin,
                width: metrics.width,
                height: metrics.height,
                alpha,
                color: None,
            }
        }
        _ => Raster {
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            alpha: Vec::new(),
            color: None,
        },
    }
}

/// A glyph drawn from the font's bitmaps (`CBDT`, `sbix`), scaled to `size`.
fn bitmap(face: &Face, glyph: u32, size: f32) -> Option<Raster> {
    use read_fonts::model::glyph::bitmap::Pixels;
    let strikes = face.font.bitmap_strikes();
    let found = strikes.select_bitmap(GlyphId::new(glyph), Some(size))?;
    let (w, h) = (found.width() as usize, found.height() as usize);
    // Premultiplied R'G'B'A of the image as stored.
    let pixels: Vec<[f32; 4]> = match found.pixels() {
        Pixels::Png(data) => png_pixels(data, w, h)?,
        Pixels::Bgra(bgra) => (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let [b, g, r, a] = bgra.pixel(x as u32, y as u32).unwrap_or([0; 4]);
                [r, g, b, a].map(f32::from)
            })
            .collect(),
        Pixels::Mask(mask) => (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let a = mask.pixel(x as u32, y as u32).unwrap_or(0);
                let full = (1u32 << mask.bits_per_pixel()) - 1;
                [0.0, 0.0, 0.0, a as f32 * 255.0 / full.max(1) as f32]
            })
            .collect(),
    };
    let scale = face.scale(size);
    let extents = found.extents();
    let left = (found.x_bearing() as f32 + extents.x_bearing) * scale;
    let top = -(found.y_bearing() as f32 + extents.y_bearing) * scale;
    let (width, height) = (
        ((extents.width * scale).round() as usize).max(1),
        ((extents.height * scale).round() as usize).max(1),
    );
    let resized = resize(&pixels, w, h, width, height);
    Some(colored(
        left.round() as i32,
        top.round() as i32,
        width,
        height,
        &resized,
    ))
}

/// The premultiplied pixels of a PNG image `w` by `h`.
fn png_pixels(data: &[u8], w: usize, h: usize) -> Option<Vec<[f32; 4]>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let (iw, ih) = (info.width as usize, info.height as usize);
    if (iw, ih) != (w, h) {
        return None;
    }
    let channels = info.color_type.samples();
    let pixel = |at: usize| -> [f32; 4] {
        let p = &buffer[at * channels..][..channels];
        let [r, g, b, a] = match channels {
            1 => [p[0], p[0], p[0], 255],
            2 => [p[0], p[0], p[0], p[1]],
            3 => [p[0], p[1], p[2], 255],
            _ => [p[0], p[1], p[2], p[3]],
        };
        let a = a as f32 / 255.0;
        [r as f32 * a, g as f32 * a, b as f32 * a, a * 255.0]
    };
    Some((0..iw * ih).map(pixel).collect())
}

/// Premultiplied pixels resized by averaging the area each new pixel covers.
fn resize(pixels: &[[f32; 4]], w: usize, h: usize, nw: usize, nh: usize) -> Vec<[f32; 4]> {
    let (sx, sy) = (w as f32 / nw as f32, h as f32 / nh as f32);
    let mut out = vec![[0f32; 4]; nw * nh];
    for (y, row) in out.chunks_mut(nw).enumerate() {
        let (y0, y1) = (y as f32 * sy, (y + 1) as f32 * sy);
        for (x, slot) in row.iter_mut().enumerate() {
            let (x0, x1) = (x as f32 * sx, (x + 1) as f32 * sx);
            let mut sum = [0f32; 4];
            let mut weight = 0.0;
            for py in y0.floor() as usize..(y1.ceil() as usize).min(h) {
                let wy = (y1.min(py as f32 + 1.0) - y0.max(py as f32)).max(0.0);
                for px in x0.floor() as usize..(x1.ceil() as usize).min(w) {
                    let wx = (x1.min(px as f32 + 1.0) - x0.max(px as f32)).max(0.0);
                    let p = pixels[py * w + px];
                    for c in 0..4 {
                        sum[c] += p[c] * wx * wy;
                    }
                    weight += wx * wy;
                }
            }
            if weight > 0.0 {
                *slot = sum.map(|v| v / weight);
            }
        }
    }
    out
}

/// A raster from premultiplied R'G'B'A pixels.
fn colored(left: i32, top: i32, width: usize, height: usize, pixels: &[[f32; 4]]) -> Raster {
    let alpha = pixels
        .iter()
        .map(|p| p[3].round().clamp(0.0, 255.0) as u8)
        .collect();
    let color = pixels
        .iter()
        .map(|p| match p[3] > 0.0 {
            true => [0, 1, 2].map(|c| (p[c] * 255.0 / p[3]).round().clamp(0.0, 255.0) as u8),
            false => [0; 3],
        })
        .collect();
    Raster {
        left,
        top,
        width,
        height,
        alpha,
        color: Some(color),
    }
}

/// A glyph painted from the font's `COLR` layers and gradients.
fn colr(face: &Face, glyph: u32, size: f32) -> Option<Raster> {
    let glyphs = face.font.color_glyphs();
    let found = glyphs.get(GlyphId::new(glyph))?;
    let bounds = found.extents().ok()?;
    let scale = face.scale(size);
    // Font units, y up, to pixels of the picture, y down.
    let left = (bounds.x_bearing * scale).floor();
    let top = (-bounds.y_bearing * scale).floor();
    let width = ((bounds.x_bearing + bounds.width) * scale).ceil() - left + 1.0;
    let height = (-(bounds.y_bearing - bounds.height) * scale).ceil() - top + 1.0;
    let (width, height) = (width.max(1.0) as u32, height.max(1.0) as u32);
    if width > 4096 || height > 4096 {
        return None;
    }
    let base = tiny_skia::Transform::from_row(scale, 0.0, 0.0, -scale, -left, -top);
    let palette = face
        .font
        .palettes()
        .get(0)
        .map_or_else(Vec::new, |p| p.colors().to_vec());
    let mut painter = Painter {
        face,
        palette,
        transforms: vec![base],
        clips: Vec::new(),
        layers: vec![(
            tiny_skia::Pixmap::new(width, height)?,
            CompositeMode::SrcOver,
        )],
        size: (width, height),
    };
    found.paint(&mut painter).ok()?;
    let (pixmap, _) = painter.layers.pop()?;
    let pixels: Vec<[f32; 4]> = pixmap
        .pixels()
        .iter()
        .map(|p| [p.red(), p.green(), p.blue(), p.alpha()].map(f32::from))
        .collect();
    Some(colored(
        left as i32,
        top as i32,
        width as usize,
        height as usize,
        &pixels,
    ))
}

/// Paints a `COLR` glyph with `tiny-skia`.
struct Painter<'a> {
    face: &'a Face,
    palette: Vec<read_fonts::model::glyph::color::Color>,
    transforms: Vec<tiny_skia::Transform>,
    clips: Vec<tiny_skia::Mask>,
    layers: Vec<(tiny_skia::Pixmap, CompositeMode)>,
    size: (u32, u32),
}

/// Collects a glyph's outline as a `tiny-skia` path.
struct Outline(tiny_skia::PathBuilder);

impl PathSink for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Painter<'_> {
    fn transform(&self) -> tiny_skia::Transform {
        *self.transforms.last().unwrap()
    }

    fn clip_to(&mut self, path: Option<tiny_skia::Path>) {
        let (w, h) = self.size;
        let mut mask = match self.clips.last() {
            Some(mask) => mask.clone(),
            None => {
                let mut mask = tiny_skia::Mask::new(w, h).unwrap();
                mask.data_mut().fill(255);
                mask
            }
        };
        match path {
            Some(path) => {
                mask.intersect_path(&path, tiny_skia::FillRule::Winding, true, self.transform())
            }
            None => mask.data_mut().fill(0),
        }
        self.clips.push(mask);
    }

    fn color(&self, index: u16, alpha: f32) -> tiny_skia::Color {
        // The text's own color (0xFFFF) is black here: emoji keep theirs.
        let found = self.palette.get(index as usize);
        let [r, g, b, a] = found.map_or([0, 0, 0, 255], |c| [c.red, c.green, c.blue, c.alpha]);
        tiny_skia::Color::from_rgba8(r, g, b, (a as f32 * alpha.clamp(0.0, 1.0)).round() as u8)
    }

    fn stops(&self, stops: &[ColorStop]) -> Vec<tiny_skia::GradientStop> {
        stops
            .iter()
            .map(|s| tiny_skia::GradientStop::new(s.offset, self.color(s.palette_index, s.alpha)))
            .collect()
    }
}

fn spread(extend: Extend) -> tiny_skia::SpreadMode {
    match extend {
        Extend::Repeat => tiny_skia::SpreadMode::Repeat,
        Extend::Reflect => tiny_skia::SpreadMode::Reflect,
        _ => tiny_skia::SpreadMode::Pad,
    }
}

fn blend(mode: CompositeMode) -> tiny_skia::BlendMode {
    use tiny_skia::BlendMode as B;
    match mode {
        CompositeMode::Clear => B::Clear,
        CompositeMode::Src => B::Source,
        CompositeMode::Dest => B::Destination,
        CompositeMode::DestOver => B::DestinationOver,
        CompositeMode::SrcIn => B::SourceIn,
        CompositeMode::DestIn => B::DestinationIn,
        CompositeMode::SrcOut => B::SourceOut,
        CompositeMode::DestOut => B::DestinationOut,
        CompositeMode::SrcAtop => B::SourceAtop,
        CompositeMode::DestAtop => B::DestinationAtop,
        CompositeMode::Xor => B::Xor,
        CompositeMode::Plus => B::Plus,
        CompositeMode::Screen => B::Screen,
        CompositeMode::Overlay => B::Overlay,
        CompositeMode::Darken => B::Darken,
        CompositeMode::Lighten => B::Lighten,
        CompositeMode::ColorDodge => B::ColorDodge,
        CompositeMode::ColorBurn => B::ColorBurn,
        CompositeMode::HardLight => B::HardLight,
        CompositeMode::SoftLight => B::SoftLight,
        CompositeMode::Difference => B::Difference,
        CompositeMode::Exclusion => B::Exclusion,
        CompositeMode::Multiply => B::Multiply,
        CompositeMode::HslHue => B::Hue,
        CompositeMode::HslSaturation => B::Saturation,
        CompositeMode::HslColor => B::Color,
        CompositeMode::HslLuminosity => B::Luminosity,
        _ => B::SourceOver,
    }
}

impl PaintSink for Painter<'_> {
    fn push_transform(&mut self, m: Matrix<f32>) {
        let next = tiny_skia::Transform::from_row(m.xx, m.yx, m.xy, m.yy, m.dx, m.dy);
        let combined = self.transform().pre_concat(next);
        self.transforms.push(combined);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        let mut outline = Outline(tiny_skia::PathBuilder::new());
        let drawn = self
            .face
            .font
            .outline_glyphs()
            .get(glyph)
            .map(|found| found.draw(&DrawOptions::new(), DrawMemory::default(), &mut outline));
        let path = match drawn {
            Some(Ok(_)) => outline.0.finish(),
            _ => None,
        };
        self.clip_to(path);
    }

    fn push_clip_box(&mut self, clip: BoundingBox<f32>) {
        let rect = tiny_skia::Rect::from_ltrb(clip.x_min, clip.y_min, clip.x_max, clip.y_max);
        self.clip_to(rect.map(tiny_skia::PathBuilder::from_rect));
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let transform = self.transform();
        let point = |p: read_fonts::types::Point<f32>| tiny_skia::Point::from_xy(p.x, p.y);
        let shader = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Some(tiny_skia::Shader::SolidColor(
                self.color(palette_index, alpha),
            )),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => tiny_skia::LinearGradient::new(
                point(p0),
                point(p1),
                self.stops(color_stops),
                spread(extend),
                transform,
            ),
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => tiny_skia::RadialGradient::new(
                point(c0),
                r0.max(0.0),
                point(c1),
                r1.max(0.0),
                self.stops(color_stops),
                spread(extend),
                transform,
            ),
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => tiny_skia::SweepGradient::new(
                point(c0),
                start_angle,
                end_angle,
                self.stops(color_stops),
                spread(extend),
                transform,
            ),
        };
        let Some(shader) = shader else { return };
        let paint = tiny_skia::Paint {
            shader,
            anti_alias: true,
            ..Default::default()
        };
        let (w, h) = self.size;
        let whole = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap();
        let clip = self.clips.last();
        let (layer, _) = self.layers.last_mut().unwrap();
        layer.fill_rect(whole, &paint, tiny_skia::Transform::identity(), clip);
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let (w, h) = self.size;
        self.layers
            .push((tiny_skia::Pixmap::new(w, h).unwrap(), mode));
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let (top, mode) = self.layers.pop().unwrap();
        let (below, _) = self.layers.last_mut().unwrap();
        below.draw_pixmap(
            0,
            0,
            top.as_ref(),
            &tiny_skia::PixmapPaint {
                blend_mode: blend(mode),
                ..Default::default()
            },
            tiny_skia::Transform::identity(),
            None,
        );
    }
}
