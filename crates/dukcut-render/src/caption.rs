//! Text whose parts are styled one by one: rich text with words in their
//! own color, size or box, and captions whose words change as they are
//! said.
//!
//! The text is laid out once, for its whole content, so wrapping and
//! every word's place are fixed: a word that grows, or gets a box behind
//! it, never moves the others. Each part's letters and contour are drawn
//! once into a small mask of its own; a picture of the whole text is then
//! put together from those masks for any combination of looks, which is
//! cheap enough to do whenever a word changes.

use std::ops::Range;

use anyhow::Result;

use crate::cpu::rgb_to_yuv709;
use crate::layout::{Piece, Placed, Settings};
use crate::text::{Align, Shadow, Sprite, Style, dilate};

type GlyphPosition<U> = Placed<U>;

/// A part of the text with a style of its own. Sizes are multiples of the
/// text's.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Bytes of the content.
    pub range: Range<usize>,
    /// R'G'B' of its letters, the text's when `None`.
    pub color: Option<[u8; 3]>,
    pub size: f32,
    /// R'G'B' of a rounded box behind it.
    pub background: Option<[u8; 3]>,
}

/// How one word of a caption looks at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// R'G'B' of its letters in place of the text's.
    pub color: Option<[u8; 3]>,
    /// Whether `color` also replaces the color of a span of its own.
    pub over_spans: bool,
    /// 0 hides it.
    pub opacity: f32,
    /// Grows it about its middle.
    pub scale: f32,
    /// R'G'B' of a rounded box behind it.
    pub pill: Option<[u8; 3]>,
    /// Drawn after, and over, the words that are not.
    pub front: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            color: None,
            over_spans: false,
            opacity: 1.0,
            scale: 1.0,
            pill: None,
            front: false,
        }
    }
}

/// How much words may grow and whether boxes may appear behind words: the
/// picture leaves room for them so its size never changes, and the words
/// are spaced so that one at its largest does not reach its neighbours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// The most any one word grows.
    pub scale: f32,
    /// The most the other words grow at the same time (popping in, say).
    pub others: f32,
    pub pills: bool,
}

impl Default for Room {
    fn default() -> Self {
        Room {
            scale: 1.0,
            others: 1.0,
            pills: false,
        }
    }
}

impl Room {
    /// What the gap between two words `a` and `b` pixels wide must widen
    /// by so that either, grown as far as it goes while the other grows as
    /// far as the others do, keeps the gap they have at rest.
    fn gap(&self, a: f32, b: f32) -> f32 {
        let (most, others) = (self.scale.max(1.0) - 1.0, self.others.max(1.0) - 1.0);
        (most * a + others * b).max(others * a + most * b) / 2.0
    }

    fn grows(&self) -> bool {
        self.scale > 1.0 || self.others > 1.0
    }
}

/// A box `[left, top, right, bottom]` in pixels of the picture.
type Rect = [f32; 4];

/// The letters of one span of one word, as masks of the picture's pixels.
struct Part {
    span: Option<usize>,
    owner: Option<usize>,
    /// Top-left corner of the masks in the picture, and their size.
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    ink: Vec<u8>,
    colored: bool,
    /// Y'CbCr of each pixel of glyphs in color (emoji), which keep their
    /// own; empty for letters.
    paint: Vec<[f32; 3]>,
    /// Empty without an outline.
    contour: Vec<u8>,
}

/// A text laid out once, ready to be drawn with any looks of its words.
pub struct Caption {
    width: u32,
    height: u32,
    parts: Vec<Part>,
    /// The letters of each word (or part it owns), where they have ink.
    owners: Vec<Option<Rect>>,
    /// The boxes behind each word, one per line it is on.
    owner_pills: Vec<Vec<Rect>>,
    spans: Vec<Span>,
    /// The word each span is part of.
    span_owners: Vec<Option<usize>>,
    span_pills: Vec<Vec<Rect>>,
    /// Corner radius of those boxes.
    radius: f32,
    color: [u8; 3],
    paper: Option<([u8; 3], f32, Rect)>,
    outline: Option<[u8; 3]>,
    shadow: Option<Shadow>,
}

const NONE: u32 = u32::MAX;

/// Lays out `style.content` with `spans` in their own style. `owners` are
/// the parts of the content each word of a caption stands for, which
/// [`Caption::draw`] takes one look each for; spans and owners may cut
/// across each other. `style.highlight` is not used.
pub fn lay_out(
    style: &Style<'_>,
    spans: &[Span],
    owners: &[Range<usize>],
    room: Room,
) -> Result<Caption> {
    lay_out_with_fonts(style, spans, &[], owners, room)
}

/// [`lay_out`] with each span in its font from `fonts`, by index of the
/// span: a font file and the index of the face in it, or `None` (as for
/// the spans past its end) for `style.font`. The text is still one
/// paragraph: it wraps, aligns and orders its scripts as a whole.
pub fn lay_out_with_fonts(
    style: &Style<'_>,
    spans: &[Span],
    fonts: &[Option<(&std::path::Path, u32)>],
    owners: &[Range<usize>],
    room: Room,
) -> Result<Caption> {
    let face = crate::font::load(style.font)?;
    let span_faces = fonts
        .iter()
        .map(|font| font.map(|font| crate::font::load(Some(font))).transpose())
        .collect::<Result<Vec<_>>>()?;
    let content = style.content;
    let max_width = style.max_width.max(style.size);
    let outline = style.outline.filter(|(_, width)| *width > 0.0);
    let reach = outline.map_or(0.0, |(_, width)| width.ceil());
    // Around the letters of a word, the box behind it.
    let pad = [
        (0.2 * style.size).max(reach + 0.08 * style.size),
        (0.04 * style.size).max(reach * 0.5),
    ];
    // The content in pieces that each have one span and one owner.
    let mut cuts: Vec<usize> = spans
        .iter()
        .flat_map(|span| [span.range.start, span.range.end])
        .chain(owners.iter().flat_map(|owner| [owner.start, owner.end]))
        .chain([0, content.len()])
        .filter(|&at| at <= content.len() && content.is_char_boundary(at))
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    // The pieces, each with its size, span and owner.
    let tag = |index: Option<usize>| index.map_or(NONE, |index| index as u32);
    let pieces: Vec<Piece<(u32, u32)>> = cuts
        .windows(2)
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let span = spans
                .iter()
                .position(|span| span.range.start <= from && to <= span.range.end);
            let owner = owners
                .iter()
                .position(|owner| owner.start <= from && to <= owner.end);
            Piece {
                start: from,
                end: to,
                scale: span.map_or(1.0, |index| spans[index].size),
                user: (tag(span), tag(owner)),
            }
        })
        .collect();
    // The face of each piece: its span's own, if it has one.
    let faces: Vec<Option<std::sync::Arc<crate::font::Face>>> = pieces
        .iter()
        .map(|piece| match piece.user.0 {
            NONE => None,
            span => span_faces.get(span as usize).cloned().flatten(),
        })
        .collect();
    // Lays the pieces out, starting a line at each byte of `breaks`.
    let fill = |max_width: Option<f32>, breaks: &[usize]| {
        crate::layout::lay_out_in(
            &face,
            &faces,
            content,
            &pieces,
            (NONE, NONE),
            &Settings {
                breaks,
                ..crate::text::settings(style, &face, max_width)
            },
        )
    };
    // How wide each word is where it grows: its letters with their
    // contour, or its box.
    let grown_width = |left: f32, right: f32| {
        right - left
            + 2.0
                * match room.pills {
                    true => pad[0],
                    false => reach,
                }
    };
    let spaced = room.grows() && !owners.is_empty();
    let breaks = match spaced {
        // Words that grow need wider gaps, so lines are broken knowing
        // them: measured on one long line, then broken where they fit.
        true => line_breaks(
            &fill(None, &[]).glyphs,
            owners,
            content,
            max_width,
            |a, b| room.gap(grown_width(a[0], a[1]), grown_width(b[0], b[1])),
        ),
        false => Vec::new(),
    };
    let layout = fill(Some(max_width), &breaks);
    let mut glyphs = layout.glyphs.clone();
    if spaced {
        for line in &layout.lines {
            widen_gaps(
                &mut glyphs[line.glyphs.clone()],
                style.align,
                max_width,
                |a, b| room.gap(grown_width(a[0], a[1]), grown_width(b[0], b[1])),
            );
        }
    }

    let inked = || glyphs.iter().filter(|glyph| glyph.width > 0);
    let left = inked().map(|glyph| glyph.x).fold(f32::INFINITY, f32::min);
    let right = inked()
        .map(|glyph| glyph.x + glyph.width as f32)
        .fold(f32::NEG_INFINITY, f32::max);
    anyhow::ensure!(left <= right, "text has nothing to draw");
    let padding = if style.background.is_some() {
        (style.size * 0.3).ceil().max(reach + 2.0)
    } else {
        reach + 2.0
    };

    // The boxes behind words and spans, line by line, in layout pixels:
    // as wide as their letters and as tall as the line.
    let lines = &layout.lines;
    let line_of = |glyph: usize| lines.iter().find(|line| line.glyphs.contains(&glyph));
    let boxes = |wanted: &dyn Fn((u32, u32)) -> bool| -> Vec<Rect> {
        let mut out: Vec<(usize, Rect)> = Vec::new();
        for (index, glyph) in glyphs.iter().enumerate() {
            if glyph.width == 0 || !wanted(glyph.user) {
                continue;
            }
            let Some(line) = line_of(index) else { continue };
            let key = line.glyphs.start;
            let (x0, x1) = (glyph.x, glyph.x + glyph.width as f32);
            match out.iter_mut().find(|(start, _)| *start == key) {
                Some((_, rect)) => {
                    rect[0] = rect[0].min(x0 - pad[0]);
                    rect[2] = rect[2].max(x1 + pad[0]);
                }
                None => out.push((
                    key,
                    [
                        x0 - pad[0],
                        line.baseline_y - line.max_ascent - pad[1],
                        x1 + pad[0],
                        line.baseline_y - line.min_descent + pad[1],
                    ],
                )),
            }
        }
        out.into_iter().map(|(_, rect)| rect).collect()
    };
    let mut owner_pills: Vec<Vec<Rect>> = (0..owners.len())
        .map(|index| boxes(&|(_, owner)| owner == index as u32))
        .collect();
    let mut span_pills: Vec<Vec<Rect>> = spans
        .iter()
        .enumerate()
        .map(|(index, span)| match span.background {
            Some(_) => boxes(&|(of, _)| of == index as u32),
            None => Vec::new(),
        })
        .collect();
    let span_owners: Vec<Option<usize>> = spans
        .iter()
        .map(|span| {
            owners
                .iter()
                .position(|owner| owner.start <= span.range.start && span.range.end <= owner.end)
        })
        .collect();
    let mut ink_boxes: Vec<Option<Rect>> = vec![None; owners.len()];
    for glyph in inked() {
        let owner = glyph.user.1;
        if owner == NONE {
            continue;
        }
        let rect = [
            glyph.x - reach,
            glyph.y - reach,
            glyph.x + glyph.width as f32 + reach,
            glyph.y + glyph.height as f32 + reach,
        ];
        let slot = &mut ink_boxes[owner as usize];
        *slot = Some(match *slot {
            Some(had) => [
                had[0].min(rect[0]),
                had[1].min(rect[1]),
                had[2].max(rect[2]),
                had[3].max(rect[3]),
            ],
            None => rect,
        });
    }

    // Room for words as large as they get, with their boxes, all around
    // so the text stays centered.
    let (inner_x, inner_y) = (
        [left - padding, right + padding],
        [-padding, layout.height + padding],
    );
    let mut extra: [f32; 2] = [0.0, 0.0];
    let mut reach_out = |rect: &Rect, center: Option<[f32; 2]>| {
        let rect = match center {
            Some(center) => scaled(rect, center, room.scale.max(1.0)),
            None => *rect,
        };
        extra[0] = extra[0].max(inner_x[0] - rect[0]).max(rect[2] - inner_x[1]);
        extra[1] = extra[1].max(inner_y[0] - rect[1]).max(rect[3] - inner_y[1]);
    };
    for (index, ink) in ink_boxes.iter().enumerate() {
        let Some(ink) = ink else { continue };
        let center = middle(ink);
        reach_out(ink, Some(center));
        if room.pills {
            owner_pills[index]
                .iter()
                .for_each(|rect| reach_out(rect, Some(center)));
        }
    }
    for (index, rects) in span_pills.iter().enumerate() {
        let center = span_owners[index]
            .and_then(|owner| ink_boxes[owner])
            .map(|ink| middle(&ink));
        rects.iter().for_each(|rect| reach_out(rect, center));
    }
    let extra = extra.map(|value| value.max(0.0).ceil());
    // And for the shadow, on every side so the text stays centered.
    let shadow = style.shadow.filter(|shadow| shadow.opacity > 0.0);
    let shade = shadow.map_or([0.0; 2], |shadow| shadow.reach().map(|v| v as f32));

    let even = |pixels: f32| (pixels.ceil() as u32).div_ceil(2) * 2;
    let (width, height) = (
        even(right - left + 2.0 * (padding + extra[0])) + 2 * shade[0] as u32,
        even(layout.height + 2.0 * (padding + extra[1])) + 2 * shade[1] as u32,
    );
    let offset = [
        -left + padding + extra[0] + shade[0],
        padding + extra[1] + shade[1],
    ];
    let moved = |rect: &Rect| {
        [
            rect[0] + offset[0],
            rect[1] + offset[1],
            rect[2] + offset[0],
            rect[3] + offset[1],
        ]
    };
    owner_pills
        .iter_mut()
        .chain(span_pills.iter_mut())
        .flatten()
        .for_each(|rect| *rect = moved(rect));
    let owner_boxes: Vec<Option<Rect>> =
        ink_boxes.iter().map(|ink| ink.map(|r| moved(&r))).collect();

    // Each part's letters, in a mask just large enough for them and their
    // contour.
    let margin = reach as i32 + 1;
    let mut parts: Vec<Part> = Vec::new();
    for glyph in inked() {
        let (span, owner) = glyph.user;
        let (x0, y0) = (
            (glyph.x + offset[0]).round() as i32,
            (glyph.y + offset[1]).round() as i32,
        );
        let (x1, y1) = (x0 + glyph.width as i32, y0 + glyph.height as i32);
        let tag = |value: u32| (value != NONE).then_some(value as usize);
        let colored = glyph.raster.color.is_some();
        let part = match parts.iter_mut().position(|part| {
            part.span == tag(span) && part.owner == tag(owner) && part.colored == colored
        }) {
            Some(index) => &mut parts[index],
            None => {
                parts.push(Part {
                    span: tag(span),
                    owner: tag(owner),
                    x: i32::MAX,
                    y: i32::MAX,
                    w: 0,
                    h: 0,
                    ink: Vec::new(),
                    paint: Vec::new(),
                    colored,
                    contour: Vec::new(),
                });
                parts.last_mut().unwrap()
            }
        };
        // `w` and `h` hold the far corner until the masks are made.
        part.x = part.x.min(x0 - margin);
        part.y = part.y.min(y0 - margin);
        part.w = part.w.max((x1 + margin) as usize);
        part.h = part.h.max((y1 + margin) as usize);
    }
    for part in &mut parts {
        part.w -= part.x as usize;
        part.h -= part.y as usize;
        part.ink = vec![0; part.w * part.h];
        if part.colored {
            part.paint = vec![[0.0; 3]; part.w * part.h];
        }
    }
    for glyph in inked() {
        let (span, owner) = glyph.user;
        let tag = |value: u32| (value != NONE).then_some(value as usize);
        let raster = &glyph.raster;
        let part = parts
            .iter_mut()
            .find(|part| {
                part.span == tag(span)
                    && part.owner == tag(owner)
                    && part.colored == raster.color.is_some()
            })
            .expect("every glyph has its part");
        let (x0, y0) = (
            (glyph.x + offset[0]).round() as i32 - part.x,
            (glyph.y + offset[1]).round() as i32 - part.y,
        );
        for row in 0..raster.height {
            for column in 0..raster.width {
                let (x, y) = (x0 + column as i32, y0 + row as i32);
                if (0..part.w as i32).contains(&x) && (0..part.h as i32).contains(&y) {
                    let at = y as usize * part.w + x as usize;
                    let from = row * raster.width + column;
                    let value = raster.alpha[from];
                    if let Some(colors) = &raster.color
                        && value >= part.ink[at]
                    {
                        part.paint[at] = rgb_to_yuv709(colors[from]).map(f32::from);
                    }
                    part.ink[at] = part.ink[at].max(value);
                }
            }
        }
    }
    if let Some((_, radius)) = outline {
        for part in &mut parts {
            part.contour = dilate(&part.ink, part.w, part.h, radius);
        }
    }

    let paper = style.background.map(|(color, opacity)| {
        (
            color,
            opacity.clamp(0.0, 1.0),
            [
                extra[0] + shade[0],
                extra[1] + shade[1],
                width as f32 - extra[0] - shade[0],
                height as f32 - extra[1] - shade[1],
            ],
        )
    });
    Ok(Caption {
        width,
        height,
        parts,
        owners: owner_boxes,
        owner_pills,
        spans: spans.to_vec(),
        span_owners,
        span_pills,
        radius: 0.3 * (style.size * 1.17 + 2.0 * pad[1]),
        color: style.color,
        paper,
        outline: outline.map(|(color, _)| color),
        shadow,
    })
}

/// The horizontal extent of the letters of each word in `glyphs` (by their
/// owner), in the order they come, each with its owner.
fn word_extents(glyphs: &[GlyphPosition<(u32, u32)>]) -> Vec<(u32, [f32; 2])> {
    let mut words: Vec<(u32, [f32; 2])> = Vec::new();
    for glyph in glyphs.iter().filter(|glyph| glyph.width > 0) {
        let owner = glyph.user.1;
        if owner == NONE {
            continue;
        }
        let (x0, x1) = (glyph.x, glyph.x + glyph.width as f32);
        match words.iter_mut().find(|(of, _)| *of == owner) {
            Some((_, extent)) => *extent = [extent[0].min(x0), extent[1].max(x1)],
            None => words.push((owner, [x0, x1])),
        }
    }
    words
}

/// Where lines must start, as bytes of `content` (the starts of words),
/// for the words laid out on one long line in `glyphs` (bar the content's
/// own line breaks) to fit in `max_width` with the gap between each two
/// words widened by `gap` of their extents.
fn line_breaks(
    glyphs: &[GlyphPosition<(u32, u32)>],
    owners: &[Range<usize>],
    content: &str,
    max_width: f32,
    gap: impl Fn([f32; 2], [f32; 2]) -> f32,
) -> Vec<usize> {
    // In the order they are said, whatever the direction of the text.
    let mut words = word_extents(glyphs);
    words.sort_by_key(|&(owner, _)| owner);
    let mut breaks = Vec::new();
    // The extent of the line so far, and how much its gaps widen it.
    let mut line: Option<([f32; 2], f32)> = None;
    let mut previous: Option<(usize, [f32; 2])> = None;
    for &(owner, extent) in &words {
        let owner = owner as usize;
        // The content breaks the line itself after the word before.
        let forced = previous.is_some_and(|(before, _)| {
            let between = owners[before].start..owners[owner].start.max(owners[before].start);
            content.get(between).is_some_and(|text| text.contains('\n'))
        });
        line = match (line, previous) {
            (Some((span, widened)), Some((_, before))) if !forced => {
                let wider = widened + gap(before, extent);
                let span = [span[0].min(extent[0]), span[1].max(extent[1])];
                if span[1] - span[0] + wider > max_width {
                    breaks.push(owners[owner].start);
                    Some((extent, 0.0))
                } else {
                    Some((span, wider))
                }
            }
            _ => Some((extent, 0.0)),
        };
        previous = Some((owner, extent));
    }
    breaks
}

/// Widens the gaps between the words of one laid out line by `gap` of
/// their extents, and aligns its letters in `max_width` (a space at the
/// end of the line does not count).
fn widen_gaps(
    line: &mut [GlyphPosition<(u32, u32)>],
    align: Align,
    max_width: f32,
    gap: impl Fn([f32; 2], [f32; 2]) -> f32,
) {
    let words = word_extents(line);
    let mut shifts: Vec<(u32, f32)> = Vec::with_capacity(words.len());
    let mut total = 0.0;
    for (index, &(owner, extent)) in words.iter().enumerate() {
        if index > 0 {
            total += gap(words[index - 1].1, extent);
        }
        shifts.push((owner, total));
    }
    let (Some(first), Some(last)) = (words.first(), words.last()) else {
        return;
    };
    let (left, right) = (first.1[0], last.1[1] + total);
    let back = match align {
        Align::Left => 0.0,
        Align::Center => (left + right - max_width) / 2.0,
        Align::Right => right - max_width,
    };
    // Glyphs of no word, and spaces, move with the word before them.
    let mut shift = 0.0;
    for glyph in line.iter_mut() {
        if let Some(&(_, own)) = shifts.iter().find(|(of, _)| *of == glyph.user.1) {
            shift = own;
        }
        glyph.x += shift - back;
    }
}

fn middle(rect: &Rect) -> [f32; 2] {
    [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0]
}

fn scaled(rect: &Rect, center: [f32; 2], scale: f32) -> Rect {
    [
        center[0] + (rect[0] - center[0]) * scale,
        center[1] + (rect[1] - center[1]) * scale,
        center[0] + (rect[2] - center[0]) * scale,
        center[1] + (rect[3] - center[1]) * scale,
    ]
}

/// Y'CbCr with opacity, premultiplied, for putting layers over each other.
struct Canvas {
    width: usize,
    height: usize,
    color: Vec<[f32; 3]>,
    alpha: Vec<f32>,
}

impl Canvas {
    fn over(&mut self, at: usize, color: [f32; 3], alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let keep = 1.0 - alpha;
        let pixel = &mut self.color[at];
        for c in 0..3 {
            pixel[c] = color[c] * alpha + pixel[c] * keep;
        }
        self.alpha[at] = alpha + self.alpha[at] * keep;
    }

    /// A rounded box, smooth at its edges.
    fn pill(&mut self, rect: &Rect, radius: f32, color: [f32; 3], opacity: f32) {
        let radius = radius
            .min((rect[2] - rect[0]) / 2.0)
            .min((rect[3] - rect[1]) / 2.0);
        let (x0, x1) = (
            (rect[0].floor().max(0.0)) as usize,
            (rect[2].ceil().min(self.width as f32)) as usize,
        );
        let (y0, y1) = (
            (rect[1].floor().max(0.0)) as usize,
            (rect[3].ceil().min(self.height as f32)) as usize,
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let dx = (rect[0] + radius - px)
                    .max(px - (rect[2] - radius))
                    .max(0.0);
                let dy = (rect[1] + radius - py)
                    .max(py - (rect[3] - radius))
                    .max(0.0);
                let distance = (dx * dx + dy * dy).sqrt() - radius;
                let cover = (0.5 - distance).clamp(0.0, 1.0);
                self.over(y * self.width + x, color, cover * opacity);
            }
        }
    }
}

/// `mask` of `part`, grown by `scale` about `center`, visited pixel by
/// pixel of a picture `size` large as `(index, value from 0 to 1)`.
fn each(
    size: (usize, usize),
    part: &Part,
    mask: &[u8],
    center: [f32; 2],
    scale: f32,
    mut visit: impl FnMut(usize, f32, usize),
) {
    let (w, h) = (size.0 as i32, size.1 as i32);
    if scale == 1.0 {
        for row in 0..part.h as i32 {
            let y = part.y + row;
            if !(0..h).contains(&y) {
                continue;
            }
            for column in 0..part.w as i32 {
                let x = part.x + column;
                let value = mask[(row * part.w as i32 + column) as usize];
                if value > 0 && (0..w).contains(&x) {
                    let from = (row * part.w as i32 + column) as usize;
                    visit((y * w + x) as usize, value as f32 / 255.0, from);
                }
            }
        }
        return;
    }
    let rect = scaled(
        &[
            part.x as f32,
            part.y as f32,
            (part.x + part.w as i32) as f32,
            (part.y + part.h as i32) as f32,
        ],
        center,
        scale,
    );
    let sample = |u: f32, v: f32| {
        let (u0, v0) = (u.floor(), v.floor());
        let (fu, fv) = (u - u0, v - v0);
        let at = |x: i32, y: i32| {
            if (0..part.w as i32).contains(&x) && (0..part.h as i32).contains(&y) {
                mask[y as usize * part.w + x as usize] as f32
            } else {
                0.0
            }
        };
        let (x, y) = (u0 as i32, v0 as i32);
        let top = at(x, y) * (1.0 - fu) + at(x + 1, y) * fu;
        let bottom = at(x, y + 1) * (1.0 - fu) + at(x + 1, y + 1) * fu;
        (top * (1.0 - fv) + bottom * fv) / 255.0
    };
    let (x0, x1) = (
        rect[0].floor().max(0.0) as i32,
        rect[2].ceil().min(w as f32) as i32,
    );
    let (y0, y1) = (
        rect[1].floor().max(0.0) as i32,
        rect[3].ceil().min(h as f32) as i32,
    );
    for y in y0..y1 {
        let v = center[1] + (y as f32 + 0.5 - center[1]) / scale - 0.5 - part.y as f32;
        for x in x0..x1 {
            let u = center[0] + (x as f32 + 0.5 - center[0]) / scale - 0.5 - part.x as f32;
            let value = sample(u, v);
            if value > 0.0 {
                let nearest = |at: f32, size: usize| (at.round().max(0.0) as usize).min(size - 1);
                let from = nearest(v, part.h) * part.w + nearest(u, part.w);
                visit((y * w + x) as usize, value, from);
            }
        }
    }
}

impl Caption {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Where the letters of each word are in the picture, `[left, top,
    /// right, bottom]` (contour included), at their own size.
    pub fn word_boxes(&self) -> Vec<Option<[f32; 4]>> {
        self.owners.clone()
    }

    /// The picture of the text in `color`, each word with its look from
    /// `looks` (in the order of the owners it was laid out with; missing
    /// ones look plain).
    pub fn draw(&self, color: [u8; 3], looks: &[Look]) -> Sprite {
        let (w, h) = (self.width as usize, self.height as usize);
        let yuv = |rgb: [u8; 3]| rgb_to_yuv709(rgb).map(f32::from);
        let base = Look::default();
        let look = |owner: Option<usize>| owner.and_then(|index| looks.get(index)).unwrap_or(&base);
        let ink_of = |part: &Part| {
            let own = part.span.and_then(|index| self.spans[index].color);
            let look = look(part.owner);
            match (look.color, own) {
                (Some(color), None) => color,
                (Some(color), Some(_)) if look.over_spans => color,
                (_, Some(own)) => own,
                (None, None) => color,
            }
        };
        let mut canvas = Canvas {
            width: w,
            height: h,
            color: vec![[0.0; 3]; w * h],
            alpha: vec![0.0; w * h],
        };
        if let Some((color, opacity, rect)) = self.paper {
            let color = yuv(color);
            let (x0, x1) = (rect[0] as usize, (rect[2] as usize).min(w));
            let (y0, y1) = (rect[1] as usize, (rect[3] as usize).min(h));
            for y in y0..y1 {
                for x in x0..x1 {
                    canvas.over(y * w + x, color, opacity);
                }
            }
        }
        let center = |owner: Option<usize>| {
            owner
                .and_then(|index| self.owners[index])
                .map_or([0.0; 2], |rect| middle(&rect))
        };
        // One shadow for the whole text as it looks now, under every word
        // and its box: the letters and contours of all the words, each as
        // large and as opaque as it is drawn.
        if let Some(shadow) = &self.shadow {
            let mut cover = vec![0f32; w * h];
            for part in &self.parts {
                let look = look(part.owner);
                if look.opacity <= 0.0 {
                    continue;
                }
                let (middle, scale) = match look.front {
                    true => (center(part.owner), look.scale),
                    false => ([0.0; 2], 1.0),
                };
                let mask = match self.outline {
                    Some(_) => &part.contour,
                    None => &part.ink,
                };
                each((w, h), part, mask, middle, scale, |at, value, _| {
                    cover[at] = cover[at].max(value * look.opacity);
                });
            }
            let color = yuv(shadow.color);
            let opacity = shadow.opacity.clamp(0.0, 1.0);
            for (at, value) in shadow.cast(&cover, w, h).into_iter().enumerate() {
                canvas.over(at, color, value * opacity);
            }
        }
        let pills = |canvas: &mut Canvas, owner: Option<usize>, look: &Look| {
            let (middle, scale) = (center(owner), look.scale);
            for (index, rects) in self.span_pills.iter().enumerate() {
                if self.span_owners[index] != owner {
                    continue;
                }
                let Some(color) = self.spans[index].background else {
                    continue;
                };
                for rect in rects {
                    let rect = scaled(rect, middle, scale);
                    canvas.pill(&rect, self.radius * scale, yuv(color), look.opacity);
                }
            }
            if let (Some(index), Some(color)) = (owner, look.pill) {
                for rect in &self.owner_pills[index] {
                    let rect = scaled(rect, middle, scale);
                    canvas.pill(&rect, self.radius * scale, yuv(color), look.opacity);
                }
            }
        };

        // The words that are not in front: boxes, then every contour, then
        // every letter, as one layer each (contours never cover letters).
        let back: Vec<Option<usize>> = std::iter::once(None)
            .chain((0..self.owners.len()).map(Some))
            .filter(|&owner| !look(owner).front)
            .collect();
        for &owner in &back {
            pills(&mut canvas, owner, look(owner));
        }
        let in_back = |part: &Part| !look(part.owner).front;
        if let Some(outline) = self.outline {
            let mut line = vec![0f32; w * h];
            for part in self.parts.iter().filter(|part| in_back(part)) {
                let look = look(part.owner);
                each(
                    (w, h),
                    part,
                    &part.contour,
                    [0.0; 2],
                    1.0,
                    |at, value, _| {
                        line[at] = line[at].max(value * look.opacity);
                    },
                );
            }
            let outline = yuv(outline);
            for (at, &value) in line.iter().enumerate() {
                canvas.over(at, outline, value);
            }
        }
        let mut ink = vec![0f32; w * h];
        let mut weighted = vec![[0f32; 3]; w * h];
        let mut weight = vec![0f32; w * h];
        for part in self.parts.iter().filter(|part| in_back(part)) {
            let look = look(part.owner);
            let color = yuv(ink_of(part));
            each((w, h), part, &part.ink, [0.0; 2], 1.0, |at, value, from| {
                let value = value * look.opacity;
                let color = part.paint.get(from).copied().unwrap_or(color);
                ink[at] = ink[at].max(value);
                weight[at] += value;
                for c in 0..3 {
                    weighted[at][c] += color[c] * value;
                }
            });
        }
        for at in 0..w * h {
            if weight[at] > 0.0 {
                let color = weighted[at].map(|value| value / weight[at]);
                canvas.over(at, color, ink[at]);
            }
        }

        // Then each word in front, whole, over everything before it.
        for owner in (0..self.owners.len()).filter(|&index| look(Some(index)).front) {
            let look = look(Some(owner));
            if look.opacity <= 0.0 {
                continue;
            }
            let (middle, scale) = (center(Some(owner)), look.scale);
            pills(&mut canvas, Some(owner), look);
            let mine: Vec<&Part> = self
                .parts
                .iter()
                .filter(|part| part.owner == Some(owner))
                .collect();
            if let Some(outline) = self.outline {
                let outline = yuv(outline);
                let mut line = vec![0f32; w * h];
                for part in &mine {
                    each(
                        (w, h),
                        part,
                        &part.contour,
                        middle,
                        scale,
                        |at, value, _| {
                            line[at] = line[at].max(value);
                        },
                    );
                }
                for (at, &value) in line.iter().enumerate() {
                    canvas.over(at, outline, value * look.opacity);
                }
            }
            for part in &mine {
                let color = yuv(ink_of(part));
                each((w, h), part, &part.ink, middle, scale, |at, value, from| {
                    let color = part.paint.get(from).copied().unwrap_or(color);
                    canvas.over(at, color, value * look.opacity);
                });
            }
        }

        let ink = yuv(self.color);
        let mut alpha = vec![0u8; w * h];
        let mut colors = vec![ink; w * h];
        for at in 0..w * h {
            let total = canvas.alpha[at];
            alpha[at] = (total * 255.0).round() as u8;
            if total > 0.0 {
                colors[at] = canvas.color[at].map(|value| value / total);
            }
        }
        Sprite::from_colors(self.width, self.height, &colors, alpha, ink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::has_system_font;

    fn style(content: &str) -> Style<'_> {
        Style {
            content,
            size: 40.0,
            color: [255, 255, 255],
            align: Align::Center,
            max_width: 600.0,
            background: None,
            outline: Some(([0, 0, 0], 3.0)),
            highlight: None,
            line_height: None,
            font: None,
            ..Style::default()
        }
    }

    /// Each word of `content` with what follows it, as captions own them.
    fn owners(content: &str) -> Vec<Range<usize>> {
        let starts: Vec<usize> = content
            .char_indices()
            .filter(|&(at, c)| {
                !c.is_whitespace() && (at == 0 || content[..at].ends_with(char::is_whitespace))
            })
            .map(|(at, _)| at)
            .collect();
        (0..starts.len())
            .map(|index| {
                let start = if index == 0 { 0 } else { starts[index] };
                start..starts.get(index + 1).copied().unwrap_or(content.len())
            })
            .collect()
    }

    const YELLOW: [u8; 3] = [255, 212, 0];

    /// Pixels of `sprite` inside `rect` that are opaque and yellow.
    fn yellow_in(sprite: &Sprite, rect: [f32; 4]) -> usize {
        let layer = sprite.layer();
        let [y, u, v] = rgb_to_yuv709(YELLOW).map(i32::from);
        let mut count = 0;
        for py in rect[1].max(0.0) as u32..(rect[3] as u32).min(sprite.height) {
            for px in rect[0].max(0.0) as u32..(rect[2] as u32).min(sprite.width) {
                let luma = layer.planes[0][(py * sprite.width + px) as usize] as i32;
                let chroma = ((py / 2) * (sprite.width / 2) + px / 2) as usize;
                let (cb, cr) = (
                    layer.planes[1][chroma] as i32,
                    layer.planes[2][chroma] as i32,
                );
                if sprite.alpha_at(px, py) > 250
                    && (luma - y).abs() < 12
                    && (cb - u).abs() < 16
                    && (cr - v).abs() < 16
                {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn words_keep_their_place_whatever_their_look() {
        if !has_system_font() {
            eprintln!("skipped: no system font installed");
            return;
        }
        let content = "one two three four five six seven";
        let owners = owners(content);
        let caption = lay_out(
            &Style {
                max_width: 330.0,
                ..style(content)
            },
            &[],
            &owners,
            Room {
                scale: 1.3,
                pills: true,
                ..Room::default()
            },
        )
        .unwrap();
        let boxes = caption.word_boxes();
        assert_eq!(boxes.len(), 7);
        // It wraps: some word starts a line below the first.
        let tops: Vec<f32> = boxes.iter().map(|rect| rect.unwrap()[1]).collect();
        assert!(tops.iter().any(|&top| top > tops[0] + 20.0), "{tops:?}");

        let plain = caption.draw([255; 3], &[]);
        assert_eq!(
            (plain.width, plain.height),
            (caption.width(), caption.height())
        );
        assert_eq!(yellow_in(&plain, [0.0, 0.0, 1e4, 1e4]), 0);
        for active in 0..owners.len() {
            let mut looks = vec![Look::default(); owners.len()];
            looks[active] = Look {
                color: Some(YELLOW),
                over_spans: true,
                scale: 1.3,
                pill: Some([120, 40, 200]),
                front: true,
                ..Look::default()
            };
            let sprite = caption.draw([255; 3], &looks);
            // The same size, the same boxes.
            assert_eq!((sprite.width, sprite.height), (plain.width, plain.height));
            assert_eq!(caption.word_boxes(), boxes);
            // Yellow only on the active word (grown a little), and the
            // other words drawn exactly as before.
            let rect = boxes[active].unwrap();
            let grown = scaled(&rect, middle(&rect), 1.35);
            assert!(yellow_in(&sprite, grown) > 50, "word {active}");
            assert_eq!(
                yellow_in(&sprite, [0.0, 0.0, 1e4, 1e4]),
                yellow_in(&sprite, grown),
                "word {active}"
            );
            let mut compared = 0;
            for (other, rect) in boxes.iter().enumerate() {
                let rect = rect.unwrap();
                // Where the grown word and its box reach, it covers what
                // is under it; everywhere else nothing changes.
                let overlaps = |a: &[f32; 4], b: &[f32; 4]| {
                    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
                };
                let center = middle(&boxes[active].unwrap());
                let covered = std::iter::once(boxes[active].unwrap())
                    .chain(caption.owner_pills[active].iter().copied())
                    .any(|reach| overlaps(&rect, &scaled(&reach, center, 1.3)));
                if other == active || covered {
                    continue;
                }
                compared += 1;
                for y in rect[1].max(0.0) as u32..(rect[3] as u32).min(plain.height) {
                    for x in rect[0].max(0.0) as u32..(rect[2] as u32).min(plain.width) {
                        assert_eq!(
                            sprite.alpha_at(x, y),
                            plain.alpha_at(x, y),
                            "word {other} at {x},{y} with {active} active"
                        );
                    }
                }
            }
            assert!(
                compared >= 2,
                "word {active}: only {compared} words compared"
            );
        }
    }

    #[test]
    fn a_grown_word_does_not_reach_its_neighbours() {
        if !has_system_font() {
            eprintln!("skipped: no system font installed");
            return;
        }
        let content = "PROPIA MALA JUGADA DE VERDAD EN EL RETO DEL AGUA";
        let owners = owners(content);
        let room = Room {
            scale: 1.3,
            others: 1.06,
            pills: false,
        };
        let style = Style {
            max_width: 420.0,
            ..style(content)
        };
        let caption = lay_out(&style, &[], &owners, room).unwrap();
        let boxes: Vec<Rect> = caption.word_boxes().into_iter().flatten().collect();
        assert_eq!(boxes.len(), owners.len());
        let overlaps =
            |a: &Rect, b: &Rect| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
        let grown = |rect: &Rect, by: f32| scaled(rect, middle(rect), by);
        let mut neighbours = 0;
        for (index, pair) in boxes.windows(2).enumerate() {
            let (a, b) = (&pair[0], &pair[1]);
            if (a[1] - b[1]).abs() > 1.0 {
                continue;
            }
            neighbours += 1;
            assert!(
                !overlaps(&grown(a, 1.3), &grown(b, 1.06)),
                "word {index} grown"
            );
            assert!(
                !overlaps(&grown(a, 1.06), &grown(b, 1.3)),
                "word {} grown",
                index + 1
            );
        }
        assert!(neighbours >= 4, "{neighbours}");
        // It wraps, and every line still fits with its words grown.
        let mut lines: Vec<(f32, f32, f32)> = Vec::new();
        for rect in &boxes {
            match lines
                .iter_mut()
                .find(|line| (line.0 - rect[1]).abs() <= 1.0)
            {
                Some(line) => {
                    line.1 = line.1.min(rect[0]);
                    line.2 = line.2.max(rect[2]);
                }
                None => lines.push((rect[1], rect[0], rect[2])),
            }
        }
        assert!(lines.len() >= 3, "{lines:?}");
        for line in &lines {
            assert!(line.2 - line.1 <= style.max_width + 8.0, "{lines:?}");
        }
        // Lines stay centered on one another.
        let centers: Vec<f32> = lines.iter().map(|line| (line.1 + line.2) / 2.0).collect();
        assert!(
            centers
                .iter()
                .all(|center| (center - centers[0]).abs() < 4.0),
            "{centers:?}"
        );

        // Without room to grow, the same words sit closer, and a grown
        // one would reach the next.
        let still = lay_out(&style, &[], &owners, Room::default()).unwrap();
        let tight: Vec<Rect> = still.word_boxes().into_iter().flatten().collect();
        let gap = |boxes: &[Rect]| -> f32 {
            let gaps: Vec<f32> = boxes
                .windows(2)
                .filter(|pair| (pair[0][1] - pair[1][1]).abs() <= 1.0)
                .map(|pair| pair[1][0] - pair[0][2])
                .collect();
            gaps.iter().sum::<f32>() / gaps.len() as f32
        };
        assert!(gap(&boxes) > gap(&tight) + 5.0);
        assert!(tight.windows(2).any(|pair| {
            (pair[0][1] - pair[1][1]).abs() <= 1.0 && overlaps(&grown(&pair[0], 1.3), &pair[1])
        }));
    }

    #[test]
    fn hidden_words_draw_nothing_and_spans_have_their_own_style() {
        if !has_system_font() {
            eprintln!("skipped: no system font installed");
            return;
        }
        let content = "red and big";
        let owners = owners(content);
        let spans = [
            Span {
                range: 0..3,
                color: Some([255, 0, 0]),
                size: 1.0,
                background: None,
            },
            Span {
                range: 8..11,
                color: None,
                size: 2.0,
                background: Some([0, 0, 255]),
            },
        ];
        let caption = lay_out(&style(content), &spans, &owners, Room::default()).unwrap();
        let boxes: Vec<[f32; 4]> = caption
            .word_boxes()
            .into_iter()
            .map(Option::unwrap)
            .collect();
        // The big word is twice as tall.
        let tall = |rect: &[f32; 4]| rect[3] - rect[1];
        assert!(tall(&boxes[2]) > 1.6 * tall(&boxes[1]), "{boxes:?}");
        let sprite = caption.draw([255; 3], &[]);
        let count = |rect: [f32; 4], wanted: fn(i32, i32, i32) -> bool| {
            let layer = sprite.layer();
            let mut count = 0;
            for y in rect[1].max(0.0) as u32..(rect[3] as u32).min(sprite.height) {
                for x in rect[0].max(0.0) as u32..(rect[2] as u32).min(sprite.width) {
                    let luma = layer.planes[0][(y * sprite.width + x) as usize] as i32;
                    let at = ((y / 2) * (sprite.width / 2) + x / 2) as usize;
                    let (u, v) = (layer.planes[1][at] as i32, layer.planes[2][at] as i32);
                    if sprite.alpha_at(x, y) > 250 && wanted(luma, u, v) {
                        count += 1;
                    }
                }
            }
            count
        };
        let red = |_: i32, _: i32, v: i32| v > 200;
        let blue = |_: i32, u: i32, _: i32| u > 200;
        assert!(count(boxes[0], red) > 50);
        assert_eq!(count(boxes[1], red) + count(boxes[2], red), 0);
        // The blue box is behind the big word only.
        assert!(count(boxes[2], blue) > 200);
        assert_eq!(count(boxes[0], blue) + count(boxes[1], blue), 0);

        // A hidden word leaves nothing at all where it is.
        let mut looks = vec![Look::default(); 3];
        looks[1].opacity = 0.0;
        let hidden = caption.draw([255; 3], &looks);
        let rect = boxes[1];
        for y in rect[1] as u32..rect[3] as u32 {
            for x in rect[0] as u32 + 2..rect[2] as u32 - 2 {
                assert_eq!(hidden.alpha_at(x, y), 0, "{x},{y}");
            }
        }
        // And all hidden is an empty picture of the same size.
        let none = caption.draw(
            [255; 3],
            &[Look {
                opacity: 0.0,
                ..Look::default()
            }; 3],
        );
        assert_eq!((none.width, none.height), (sprite.width, sprite.height));
        assert!((0..none.height).all(|y| (0..none.width).all(|x| none.alpha_at(x, y) == 0)));
    }

    #[test]
    fn a_caption_casts_one_shadow_and_keeps_its_box() {
        if !has_system_font() {
            return;
        }
        let content = "one two";
        let owners = owners(content);
        let room = Room {
            scale: 1.3,
            ..Room::default()
        };
        let boxed = Style {
            background: Some(([0, 0, 255], 1.0)),
            ..style(content)
        };
        let plain = lay_out(&boxed, &[], &owners, room).unwrap();
        let shadow = Shadow {
            color: [255, 0, 0],
            opacity: 1.0,
            offset: [4.0, 4.0],
            blur: 4.0,
        };
        let shaded = lay_out(
            &Style {
                shadow: Some(shadow),
                ..boxed.clone()
            },
            &[],
            &owners,
            room,
        )
        .unwrap();
        let [mx, my] = shadow.reach().map(|v| v as u32);
        assert_eq!(shaded.width(), plain.width() + 2 * mx);
        assert_eq!(shaded.height(), plain.height() + 2 * my);
        // The words sit where they did, moved by the room around them.
        for (a, b) in plain.word_boxes().iter().zip(shaded.word_boxes()) {
            let (a, b) = (a.unwrap(), b.unwrap());
            assert_eq!([a[0] + mx as f32, a[1] + my as f32], [b[0], b[1]]);
        }
        // A word being said, grown, casts its shadow with the others.
        let looks = [
            Look {
                scale: 1.3,
                front: true,
                ..Look::default()
            },
            Look::default(),
        ];
        let drawn = shaded.draw([255; 3], &looks);
        assert_eq!(
            (drawn.width, drawn.height),
            (shaded.width(), shaded.height())
        );
        // Hidden words cast nothing: all hidden, only the box is left, the
        // same size and in the same place as without a shadow.
        let hidden = [Look {
            opacity: 0.0,
            ..Look::default()
        }; 2];
        let empty = shaded.draw([255; 3], &hidden);
        let box_only = plain.draw([255; 3], &hidden);
        for y in 0..box_only.height {
            for x in 0..box_only.width {
                assert_eq!(empty.alpha_at(x + mx, y + my), box_only.alpha_at(x, y));
            }
        }
    }
}
