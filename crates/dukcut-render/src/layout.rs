//! Lays text out: shaped by script (kerning, ligatures, joined Arabic,
//! Indic clusters, marks over their letters), each paragraph ordered by
//! the Unicode bidirectional algorithm, broken into lines where Unicode
//! allows, with characters the font lacks drawn from fallback fonts and
//! emoji from a color font.

use std::ops::Range;
use std::sync::Arc;

use unicode_bidi::{BidiInfo, Level};

use crate::font::{self, Face, Raster};
use crate::text::Align;

/// A part of the content laid out at its own size, carrying `user`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece<U> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// Multiple of the text's size.
    pub(crate) scale: f32,
    pub(crate) user: U,
}

pub(crate) struct Settings<'a> {
    pub(crate) size: f32,
    /// Lines wrap when wider; never when `None`.
    pub(crate) max_width: Option<f32>,
    pub(crate) align: Align,
    /// Multiple of the font's own distance between lines.
    pub(crate) line_height: f32,
    /// Bytes where a line must start.
    pub(crate) breaks: &'a [usize],
}

/// A glyph in its place: the top-left corner of its picture, in whole pixels.
#[derive(Clone)]
pub(crate) struct Placed<U> {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) raster: Arc<Raster>,
    pub(crate) user: U,
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    /// Its glyphs, left to right.
    pub(crate) glyphs: Range<usize>,
    pub(crate) baseline_y: f32,
    pub(crate) max_ascent: f32,
    pub(crate) min_descent: f32,
}

pub(crate) struct Laid<U> {
    pub(crate) glyphs: Vec<Placed<U>>,
    pub(crate) lines: Vec<Line>,
    pub(crate) height: f32,
}

/// A shaped glyph, before it has a place.
#[derive(Clone)]
pub(crate) struct Shaped {
    pub(crate) face: Arc<Face>,
    pub(crate) glyph: u32,
    /// First byte of the characters it stands for.
    pub(crate) cluster: usize,
    /// In font units of `face`.
    pub(crate) advance: f32,
    pub(crate) offset: [f32; 2],
    pub(crate) piece: usize,
}

/// Shapes `text[range]` with `face` as one run of one direction, the text
/// around it given as context. Glyphs come in logical order (characters
/// first to last); a character `face` lacks is shaped again with a
/// fallback font, unless it has been tried.
fn shape_run(
    text: &str,
    range: Range<usize>,
    face: &Arc<Face>,
    rtl: bool,
    piece: usize,
    tried: &mut Vec<usize>,
    out: &mut Vec<Shaped>,
) {
    let mut buffer = harfrust::Buffer::new();
    buffer.push_str(&text[range.clone()]);
    buffer.set_pre_context(&text[..range.start]);
    buffer.set_post_context(&text[range.end..]);
    buffer.set_direction(match rtl {
        true => harfrust::Direction::RightToLeft,
        false => harfrust::Direction::LeftToRight,
    });
    buffer.guess_segment_properties();
    let shaper = harfrust::ShaperFont::new(&face.font);
    if harfrust::shape(&shaper, &mut buffer, harfrust::ShapeOptions::new()).is_err() {
        return;
    }
    let mut glyphs: Vec<Shaped> = buffer
        .glyph_infos()
        .iter()
        .zip(buffer.glyph_positions())
        .map(|(info, position)| Shaped {
            face: face.clone(),
            glyph: info.glyph_id,
            cluster: range.start + info.cluster as usize,
            advance: position.x_advance as f32,
            offset: [position.x_offset as f32, position.y_offset as f32],
            piece,
        })
        .collect();
    if rtl {
        glyphs.reverse();
    }
    // Clusters with a missing glyph, as byte ranges, in order.
    let mut starts: Vec<usize> = glyphs.iter().map(|g| g.cluster).collect();
    starts.dedup();
    let end_of = |cluster: usize| {
        starts
            .iter()
            .find(|&&s| s > cluster)
            .copied()
            .unwrap_or(range.end)
    };
    let mut missing: Vec<Range<usize>> = Vec::new();
    for g in glyphs.iter().filter(|g| g.glyph == 0) {
        let cluster = g.cluster..end_of(g.cluster);
        let visible = text[cluster.clone()].chars().any(|c| !font::invisible(c));
        if !visible {
            continue;
        }
        match missing.last_mut() {
            Some(last) if last.end >= cluster.start => last.end = last.end.max(cluster.end),
            _ => missing.push(cluster),
        }
    }
    tried.push(face.id);
    let mut next = 0;
    for gap in missing {
        let Some(other) = font::fallback(&text[gap.clone()], false, tried) else {
            continue;
        };
        while next < glyphs.len() && glyphs[next].cluster < gap.start {
            out.push(glyphs[next].clone());
            next += 1;
        }
        while next < glyphs.len() && glyphs[next].cluster < gap.end {
            next += 1;
        }
        shape_run(text, gap, &other, rtl, piece, &mut tried.clone(), out);
    }
    tried.pop();
    out.extend(glyphs.drain(next..));
}

/// One paragraph shaped, in logical order, with the bidi levels of its bytes.
pub(crate) struct Paragraph<'t> {
    pub(crate) bidi: BidiInfo<'t>,
    pub(crate) glyphs: Vec<Shaped>,
}

/// Shapes the paragraph `text` (no line breaks in it). `piece_at` gives
/// the piece each byte belongs to.
pub(crate) fn shape<'t>(
    text: &'t str,
    main: &Arc<Face>,
    piece_at: &dyn Fn(usize) -> usize,
) -> Paragraph<'t> {
    let bidi = BidiInfo::new(text, None);
    let emoji = font::emoji(text);
    // Runs of one level, piece and font choice (main or a color font).
    // Each with its bytes, level, piece and color font, if any.
    type Run = (Range<usize>, Level, usize, Option<Arc<Face>>);
    let mut runs: Vec<Run> = Vec::new();
    let mut at = 0;
    for (byte, c) in text.char_indices() {
        if byte < at {
            continue;
        }
        let (end, face) = match emoji.iter().find(|r| r.start == byte) {
            Some(range) => {
                let face = font::fallback(&text[range.clone()], true, &[main.id])
                    .filter(|face| face.color && !main.color);
                (range.end, face)
            }
            None => (byte + c.len_utf8(), None),
        };
        let level = bidi.levels[byte];
        let piece = piece_at(byte);
        match runs.last_mut() {
            Some(last)
                if last.1 == level
                    && last.2 == piece
                    && last.3.as_ref().map(|f| f.id) == face.as_ref().map(|f| f.id) =>
            {
                last.0.end = end;
            }
            _ => runs.push((byte..end, level, piece, face)),
        }
        at = end;
    }
    let mut glyphs = Vec::new();
    for (range, level, piece, face) in runs {
        let face = face.unwrap_or_else(|| main.clone());
        shape_run(
            text,
            range,
            &face,
            level.is_rtl(),
            piece,
            &mut Vec::new(),
            &mut glyphs,
        );
    }
    Paragraph { bidi, glyphs }
}

/// Lays out `content`, each byte at the size of the piece it is in (the
/// text's size outside every piece).
pub(crate) fn lay_out<U: Copy>(
    main: &Arc<Face>,
    content: &str,
    pieces: &[Piece<U>],
    default: U,
    settings: &Settings<'_>,
) -> Laid<U> {
    let piece_of = |byte: usize| {
        pieces
            .iter()
            .position(|p| p.start <= byte && byte < p.end)
            .unwrap_or(usize::MAX)
    };
    let scale_of = |piece: usize| pieces.get(piece).map_or(1.0, |p| p.scale);
    let user_of = |piece: usize| pieces.get(piece).map_or(default, |p| p.user);
    let mut glyphs: Vec<Placed<U>> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut y = 0.0;
    let mut last_new_line = 0.0;
    let mut start = 0;
    for paragraph_text in content.split('\n') {
        let offset = start;
        start += paragraph_text.len() + 1;
        let paragraph = shape(paragraph_text, main, &|byte| piece_of(offset + byte));
        let px = |g: &Shaped| settings.size * scale_of(g.piece) * g.face.scale(1.0);
        // Width of the glyphs of each byte, by where their clusters start.
        let mut before = vec![0f32; paragraph_text.len() + 1];
        for g in &paragraph.glyphs {
            before[g.cluster + 1] += g.advance * px(g);
        }
        for at in 1..before.len() {
            before[at] += before[at - 1];
        }
        let width = |range: Range<usize>| before[range.end] - before[range.start];
        let breaks: Vec<usize> = settings
            .breaks
            .iter()
            .filter(|&&b| b > offset && b < offset + paragraph_text.len())
            .map(|&b| b - offset)
            .collect();
        let starts: Vec<usize> = {
            let mut s: Vec<usize> = paragraph.glyphs.iter().map(|g| g.cluster).collect();
            s.sort_unstable();
            s.dedup();
            s
        };
        for range in break_lines(paragraph_text, settings.max_width, &breaks, &width, &starts) {
            let shown = trimmed(paragraph_text, range.clone());
            // Glyphs in visual order, left to right.
            let mut order: Vec<&Shaped> = Vec::new();
            if !shown.is_empty() {
                let para = &paragraph.bidi.paragraphs[0];
                let (levels, runs) = paragraph.bidi.visual_runs(para, shown.clone());
                for run in runs {
                    let mut part: Vec<&Shaped> = paragraph
                        .glyphs
                        .iter()
                        .filter(|g| run.contains(&g.cluster))
                        .collect();
                    if levels[run.start].is_rtl() {
                        part.reverse();
                    }
                    order.extend(part);
                }
            }
            // The line's sizes set its height: the text's when empty.
            let mut sizes: Vec<f32> = order
                .iter()
                .map(|g| settings.size * scale_of(g.piece))
                .collect();
            if sizes.is_empty() {
                sizes.push(settings.size * scale_of(piece_of(offset + range.start)));
            }
            let metrics: Vec<[f32; 3]> = sizes.iter().map(|&s| main.line_metrics(s)).collect();
            let max_ascent = metrics.iter().map(|m| m[0]).fold(0.0, f32::max);
            let min_descent = metrics.iter().map(|m| m[1]).fold(0.0, f32::min);
            let new_line = metrics.iter().map(|m| m[2]).fold(0.0, f32::max);
            let baseline_y = y + max_ascent;
            let line_width: f32 = order.iter().map(|g| g.advance * px(g)).sum();
            let x0 = match settings.max_width {
                Some(max) => {
                    let factor = match settings.align {
                        Align::Left => 0.0,
                        Align::Center => 0.5,
                        Align::Right => 1.0,
                    };
                    ((max - line_width) * factor).floor()
                }
                None => 0.0,
            };
            let first = glyphs.len();
            let mut pen = x0;
            for g in order {
                let scale = px(g);
                let size = settings.size * scale_of(g.piece);
                let raster = font::raster(&g.face, g.glyph, size);
                glyphs.push(Placed {
                    x: (pen + g.offset[0] * scale).round() + raster.left as f32,
                    y: (baseline_y - g.offset[1] * scale).round() + raster.top as f32,
                    width: raster.width,
                    height: raster.height,
                    raster,
                    user: user_of(g.piece),
                });
                pen += g.advance * scale;
            }
            lines.push(Line {
                glyphs: first..glyphs.len(),
                baseline_y,
                max_ascent,
                min_descent,
            });
            y += new_line * settings.line_height;
            last_new_line = new_line;
        }
    }
    let height = y - last_new_line * settings.line_height + last_new_line;
    Laid {
        glyphs,
        lines,
        height,
    }
}

/// `range` of `text` without the white space at its end.
fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let kept = text[range.clone()].trim_end().len();
    range.start..range.start + kept
}

/// The lines of one paragraph, as byte ranges: broken at Unicode line
/// break opportunities where the next word would not fit in `max_width`
/// (white space at a line's end does not count), at each of `breaks`,
/// and inside a word wider than a line, between its characters.
fn break_lines(
    text: &str,
    max_width: Option<f32>,
    breaks: &[usize],
    width: &dyn Fn(Range<usize>) -> f32,
    clusters: &[usize],
) -> Vec<Range<usize>> {
    let mut stops: Vec<(usize, bool)> = unicode_linebreak::linebreaks(text)
        .map(|(at, _)| (at, false))
        .chain(breaks.iter().map(|&at| (at, true)))
        .filter(|&(at, _)| at > 0)
        .collect();
    stops.sort_unstable();
    stops.dedup_by(|b, a| {
        let same = a.0 == b.0;
        if same {
            a.1 |= b.1;
        }
        same
    });
    let fits = |range: Range<usize>| max_width.is_none_or(|max| width(trimmed(text, range)) <= max);
    let mut lines = Vec::new();
    let mut start = 0;
    let mut good: Option<usize> = None;
    let mut i = 0;
    while i < stops.len() {
        let (at, forced) = stops[i];
        if at <= start {
            i += 1;
            continue;
        }
        if fits(start..at) {
            good = Some(at);
            if forced && at < text.len() {
                lines.push(start..at);
                start = at;
                good = None;
            }
            i += 1;
            continue;
        }
        match good {
            Some(end) if end > start => {
                lines.push(start..end);
                start = end;
                good = None;
            }
            _ => {
                // One word wider than the line: as many characters as fit,
                // at least one.
                let inside: Vec<usize> = clusters
                    .iter()
                    .copied()
                    .filter(|&c| c > start && c < at)
                    .collect();
                let end = inside
                    .iter()
                    .copied()
                    .take_while(|&c| fits(start..c))
                    .last()
                    .or(inside.first().copied())
                    .unwrap_or(at);
                lines.push(start..end);
                start = end;
                good = None;
                if end == at {
                    i += 1;
                }
            }
        }
    }
    if start < text.len() || lines.is_empty() {
        lines.push(start..text.len());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{Style, rasterize};

    /// The system font when it is DejaVu Sans (what CI installs), whose
    /// kerning, Arabic and Hebrew these tests know.
    fn dejavu() -> Option<Arc<Face>> {
        let face = font::load(None).ok().filter(|f| f.name == "DejaVu Sans");
        if face.is_none() {
            eprintln!("skipped: DejaVu Sans is not the system font");
        }
        face
    }

    fn settings(size: f32) -> Settings<'static> {
        Settings {
            size,
            max_width: None,
            align: Align::Left,
            line_height: 1.0,
            breaks: &[],
        }
    }

    /// Each character of `text` in its own piece, so the glyphs say which
    /// character they draw; their left edges, by character.
    fn lefts(face: &Arc<Face>, text: &str) -> Vec<f32> {
        let pieces: Vec<Piece<usize>> = text
            .char_indices()
            .enumerate()
            .map(|(index, (at, c))| Piece {
                start: at,
                end: at + c.len_utf8(),
                scale: 1.0,
                user: index,
            })
            .collect();
        let laid = lay_out(face, text, &pieces, usize::MAX, &settings(40.0));
        (0..pieces.len())
            .map(|index| {
                laid.glyphs
                    .iter()
                    .filter(|g| g.user == index && g.width > 0)
                    .map(|g| g.x)
                    .fold(f32::INFINITY, f32::min)
            })
            .collect()
    }

    fn advance(face: &Arc<Face>, text: &str) -> f32 {
        let shaped = shape(text, face, &|_| 0);
        shaped.glyphs.iter().map(|g| g.advance).sum::<f32>() * face.scale(40.0)
    }

    #[test]
    fn letters_are_kerned_and_scripts_shaped_and_ordered() {
        let Some(face) = dejavu() else { return };
        // "AV" is kerned closer than its two letters on their own.
        let (pair, apart) = (
            advance(&face, "AV"),
            advance(&face, "A") + advance(&face, "V"),
        );
        assert!(pair < apart - 1.0, "AV {pair} vs {apart}");

        // Arabic letters join: in a word they take other forms (glyphs)
        // than alone, and the first is the rightmost.
        let word = "بيت";
        let joined: Vec<u32> = shape(word, &face, &|_| 0)
            .glyphs
            .iter()
            .map(|g| g.glyph)
            .collect();
        let alone: Vec<u32> = word
            .chars()
            .map(|c| shape(&c.to_string(), &face, &|_| 0).glyphs[0].glyph)
            .collect();
        assert_eq!(joined.len(), 3);
        assert!(
            joined.iter().zip(&alone).all(|(a, b)| a != b),
            "{joined:?} {alone:?}"
        );
        let x = lefts(&face, word);
        assert!(x[0] > x[1] && x[1] > x[2], "right to left: {x:?}");

        // Hebrew too, and a number inside it reads left to right.
        let x = lefts(&face, "שלום 12");
        assert!(x[0] > x[1] && x[1] > x[2] && x[2] > x[3], "{x:?}");
        assert!(x[5] < x[6] && x[6] < x[3], "12 left of the word: {x:?}");

        // A combining mark sits over its letter, adding no width.
        let style = |content| Style {
            content,
            size: 40.0,
            color: [255; 3],
            align: Align::Center,
            max_width: 600.0,
            background: None,
            outline: None,
            highlight: None,
            line_height: None,
            font: None,
        };
        let (plain, marked) = (
            rasterize(&style("x")).unwrap(),
            rasterize(&style("x\u{301}")).unwrap(),
        );
        assert!(
            marked.width <= plain.width + 2,
            "{} {}",
            marked.width,
            plain.width
        );
        let ink_rows = |sprite: &crate::text::Sprite| {
            (0..sprite.height)
                .filter(|&y| (0..sprite.width).any(|x| sprite.alpha_at(x, y) > 128))
                .count()
        };
        assert!(ink_rows(&marked) > ink_rows(&plain) + 4);
    }

    #[test]
    fn lines_break_between_words_and_inside_words_too_long() {
        let Some(face) = dejavu() else { return };
        let laid = |text: &str, max: f32| {
            let settings = Settings {
                max_width: Some(max),
                ..settings(20.0)
            };
            lay_out(&face, text, &[] as &[Piece<()>], (), &settings)
                .lines
                .len()
        };
        assert_eq!(laid("one two three", 1000.0), 1);
        assert_eq!(laid("one two three", 60.0), 3);
        // Wider than a line, a word is broken between its letters.
        assert!(laid("abcdefghijklmnopqrstuvwxyz", 60.0) >= 4);
        // Ideographs break between each other, without spaces.
        assert!(laid("漢字漢字漢字漢字", 45.0) >= 2);
    }

    #[test]
    fn missing_characters_come_from_another_font_or_are_reported() {
        if !crate::text::has_system_font() {
            return;
        }
        let coverage = crate::text::coverage("Hello", None).unwrap();
        assert!(coverage.fallbacks.is_empty() && coverage.missing.is_empty());
        // The last private-use character: no font has it.
        let coverage = crate::text::coverage("a\u{10FFFD}", None).unwrap();
        assert_eq!(coverage.missing, "\u{10FFFD}", "{coverage:?}");
        let coverage = crate::text::coverage("a漢", None).unwrap();
        match coverage.fallbacks.first() {
            Some((_, chars)) => {
                assert_eq!(chars, "漢");
                // Drawn: more ink than the letter alone.
                let style = |content| Style {
                    content,
                    size: 40.0,
                    color: [255; 3],
                    align: Align::Center,
                    max_width: 600.0,
                    background: None,
                    outline: None,
                    highlight: None,
                    line_height: None,
                    font: None,
                };
                let wide = rasterize(&style("a漢")).unwrap().width;
                assert!(wide > rasterize(&style("a")).unwrap().width + 20);
            }
            None => assert_eq!(coverage.missing, "漢", "no font with 漢 installed"),
        }
    }

    #[test]
    fn emoji_keep_their_own_colors() {
        if !crate::text::has_system_font() {
            return;
        }
        if !font::fallback("😀", true, &[]).is_some_and(|face| face.color) {
            eprintln!("skipped: no color emoji font installed");
            return;
        }
        let drawn = |color, highlight| {
            rasterize(&Style {
                content: "😀👍🏽",
                size: 40.0,
                color,
                align: Align::Center,
                max_width: 600.0,
                background: None,
                outline: None,
                highlight,
                line_height: None,
                font: None,
            })
            .unwrap()
        };
        let red = drawn([255, 0, 0], None);
        let blue = drawn([0, 0, 255], Some(("😀", [0, 255, 0])));
        let (r, b) = (red.layer(), blue.layer());
        assert_eq!((red.width, red.height), (blue.width, blue.height));
        // Neither the text's color nor the highlight tints them.
        for y in 0..red.height {
            for x in 0..red.width {
                assert_eq!(red.alpha_at(x, y), blue.alpha_at(x, y));
                let at = (y * red.width + x) as usize;
                if red.alpha_at(x, y) > 0 {
                    assert_eq!(r.planes[0][at], b.planes[0][at], "luma at {x},{y}");
                }
                let block = [
                    (x & !1, y & !1),
                    (x | 1, y & !1),
                    (x & !1, y | 1),
                    (x | 1, y | 1),
                ];
                if block.iter().all(|&(x, y)| red.alpha_at(x, y) > 0) {
                    let at = ((y / 2) * (red.width / 2) + x / 2) as usize;
                    assert_eq!(r.planes[1][at], b.planes[1][at]);
                    assert_eq!(r.planes[2][at], b.planes[2][at]);
                }
            }
        }
        // Several distinct colors: yellow face, brown hand, dark eyes.
        let mut colors: Vec<[u8; 3]> = Vec::new();
        for y in (0..red.height).step_by(2) {
            for x in (0..red.width).step_by(2) {
                if red.alpha_at(x, y) < 250 {
                    continue;
                }
                let at =
                    |plane: usize, x: u32, y: u32, w: u32| r.planes[plane][(y * w + x) as usize];
                let c = [
                    at(0, x, y, red.width),
                    at(1, x / 2, y / 2, red.width / 2),
                    at(2, x / 2, y / 2, red.width / 2),
                ];
                if colors.iter().all(|had| {
                    had.iter()
                        .zip(&c)
                        .map(|(a, b)| a.abs_diff(*b) as u32)
                        .sum::<u32>()
                        > 60
                }) {
                    colors.push(c);
                }
            }
        }
        assert!(colors.len() >= 3, "{colors:?}");
    }
}
