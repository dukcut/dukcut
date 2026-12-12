//! Text split into the units that come in and go out one after another
//! (letters, words or lines), each drawn once with its outline and shadow,
//! then put together for each frame where they are then.

use anyhow::Result;

use crate::Yuv420;
use crate::cpu::{self, Rect, Yuv420Mut};
use crate::layout::cursive;
use crate::text::{Drawing, Sprite, Style, Window};

/// What of a text moves on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Split {
    /// A letter with its marks, an emoji or a ligature (a shaping
    /// cluster); the letters of a joined word of a cursive script, such as
    /// Arabic, stay together.
    Letter,
    /// What lies between white space, punctuation included.
    Word,
    Line,
}

/// How a unit looks on a frame, apart from its place in the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// From 0 to 1.
    pub opacity: f32,
    /// Pixels right and down from its place.
    pub offset: [f32; 2],
    /// About its middle.
    pub scale: f32,
    /// Radians clockwise, about its middle.
    pub angle: f32,
}

impl Pose {
    /// In its place.
    pub const REST: Pose = Pose {
        opacity: 1.0,
        offset: [0.0, 0.0],
        scale: 1.0,
        angle: 0.0,
    };
}

/// A text as separate pictures of its units, in reading order, and of its
/// background box.
pub struct Units {
    /// The size of the text's whole picture, as [`crate::text::rasterize`]
    /// draws it.
    pub width: u32,
    pub height: u32,
    backdrop: Option<Sprite>,
    parts: Vec<Part>,
}

/// One unit's picture and where its top-left corner is in the whole.
struct Part {
    caret: [f32; 2],
    sprite: Sprite,
    x: usize,
    y: usize,
}

/// Lays out `style` as [`crate::text::rasterize`] does and draws each of
/// its units `by` on its own, with its outline and shadow; the box, if
/// any, apart.
pub fn split(style: &Style<'_>, by: Split) -> Result<Units> {
    let drawing = Drawing::new(style)?;
    let content = style.content;
    let glyphs = &drawing.layout.glyphs;
    // The unit of each glyph, numbered in reading (logical) order.
    let ids: Vec<usize> = match by {
        Split::Line => {
            let mut ids = vec![0; glyphs.len()];
            for (index, line) in drawing.layout.lines.iter().enumerate() {
                for id in &mut ids[line.glyphs.clone()] {
                    *id = index;
                }
            }
            ids
        }
        Split::Word => {
            // Each byte's word: a new one after white space.
            let mut word = vec![0; content.len() + 1];
            let (mut count, mut after_space) = (0, true);
            for (at, c) in content.char_indices() {
                if c.is_whitespace() {
                    after_space = true;
                } else if after_space {
                    count += 1;
                    after_space = false;
                }
                word[at..at + c.len_utf8()].fill(count);
            }
            glyphs.iter().map(|g| word[g.cluster]).collect()
        }
        Split::Letter => {
            let mut starts: Vec<usize> = glyphs.iter().map(|g| g.cluster).collect();
            starts.sort_unstable();
            starts.dedup();
            let joins = |at: usize| content[at..].chars().next().is_some_and(cursive);
            let mut letter = Vec::with_capacity(starts.len());
            for (index, &at) in starts.iter().enumerate() {
                let joined = index > 0 && joins(at) && joins(starts[index - 1]);
                let previous = letter.last().copied().unwrap_or(0);
                letter.push(if joined || index == 0 {
                    previous
                } else {
                    previous + 1
                });
            }
            glyphs
                .iter()
                .map(|g| letter[starts.binary_search(&g.cluster).unwrap_or(0)])
                .collect()
        }
    };
    let mut order: Vec<usize> = (0..glyphs.len())
        .filter(|&index| glyphs[index].width > 0)
        .map(|index| ids[index])
        .collect();
    order.sort_unstable();
    order.dedup();
    let reach = drawing.reach() as isize;
    let (width, height) = (drawing.width as isize, drawing.height as isize);
    let parts = order
        .iter()
        .map(|&id| {
            let mine: Vec<usize> = (0..glyphs.len())
                .filter(|&index| ids[index] == id && glyphs[index].width > 0)
                .collect();
            // Its glyphs, and as far as their outline and shadow reach,
            // on even pixels.
            let (mut low, mut high) = ([isize::MAX; 2], [isize::MIN; 2]);
            for &index in &mine {
                let corner = drawing.corner(index);
                let size = [glyphs[index].width, glyphs[index].height].map(|v| v as isize);
                for axis in 0..2 {
                    low[axis] = low[axis].min(corner[axis] - reach);
                    high[axis] = high[axis].max(corner[axis] + size[axis] + reach);
                }
            }
            let x = (low[0].max(0) / 2 * 2) as usize;
            let y = (low[1].max(0) / 2 * 2) as usize;
            let right = ((high[0].min(width) + 1) / 2 * 2).min(width) as usize;
            let bottom = ((high[1].min(height) + 1) / 2 * 2).min(height) as usize;
            let window = Window {
                x,
                y,
                w: right.saturating_sub(x).max(2),
                h: bottom.saturating_sub(y).max(2),
            };
            let first = mine[0];
            let line = drawing
                .layout
                .lines
                .iter()
                .find(|line| line.glyphs.contains(&first))
                .unwrap();
            let baseline = drawing.corner(first)[1] as f32 + line.baseline_y - glyphs[first].y;
            let edge = if glyphs[first].rtl {
                low[0] - 1
            } else {
                high[0] + 1
            };
            Part {
                caret: [edge as f32, baseline],
                sprite: drawing.paint(window, &|index| ids[index] == id, false),
                x,
                y,
            }
        })
        .collect();
    let backdrop = style
        .background
        .map(|_| drawing.paint(drawing.whole(), &|_| false, true));
    Ok(Units {
        width: drawing.width,
        height: drawing.height,
        backdrop,
        parts,
    })
}

impl Units {
    /// How many units there are.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The room to leave on each side of the whole picture, across and
    /// down (even), for units at most `offset` pixels from their places,
    /// at most `scale` times their size, and turned when `turns`.
    pub fn room(&self, offset: [f32; 2], scale: f32, turns: bool) -> [u32; 2] {
        let mut room = [0f32; 2];
        let whole = [self.width as f32, self.height as f32];
        for part in &self.parts {
            let size = [part.sprite.width as f32, part.sprite.height as f32];
            let mut half = size.map(|v| v / 2.0 * scale.max(1.0));
            if turns {
                let radius = half[0].hypot(half[1]);
                half = [radius; 2];
            }
            let center = [part.x as f32 + size[0] / 2.0, part.y as f32 + size[1] / 2.0];
            for axis in 0..2 {
                let reach = offset[axis].abs() + half[axis];
                let past = (center[axis] + reach - whole[axis]).max(reach - center[axis]);
                room[axis] = room[axis].max(past);
            }
        }
        room.map(|v| (v.max(0.0).ceil() as u32).div_ceil(2) * 2)
    }

    /// The text with each unit as `poses` (by reading order) says, its box
    /// in place, on a picture `room` larger on each side than the whole.
    pub fn draw(&self, poses: &[Pose], room: [u32; 2]) -> Sprite {
        self.draw_with_cursor(poses, room, None)
    }

    /// Optional caret in the text color, aligned to the last visible cluster.
    pub fn draw_with_cursor(
        &self,
        poses: &[Pose],
        room: [u32; 2],
        cursor: Option<(f32, [u8; 3])>,
    ) -> Sprite {
        let (width, height) = (self.width + 2 * room[0], self.height + 2 * room[1]);
        let (w, h) = (width as usize, height as usize);
        let quarter = (w / 2) * (h / 2);
        // Drawn over black, with what it covers drawn in white beside it,
        // then given back its own colors.
        let mut picture = [
            vec![16u8; w * h],
            vec![128u8; quarter],
            vec![128u8; quarter],
        ];
        let mut cover = [vec![0u8; w * h], vec![0u8; quarter], vec![0u8; quarter]];
        let white = vec![255u8; self.most_pixels().max(4)];
        let strides = [width, width / 2, width / 2];
        let mut put = |sprite: &Sprite, rect: Rect, angle: f32, opacity: f32| {
            let layer = sprite.layer();
            let solid = Yuv420 {
                planes: [&white[..], &white[..], &white[..]],
                ..sprite.layer()
            };
            for (canvas, layer) in [(&mut picture, &layer), (&mut cover, &solid)] {
                let [y, u, v] = canvas;
                let mut canvas = Yuv420Mut {
                    width,
                    height,
                    planes: [y, u, v],
                    strides,
                };
                match angle == 0.0 {
                    true => cpu::draw(&mut canvas, layer, rect, opacity),
                    false => cpu::draw_rotated(&mut canvas, layer, rect, angle, opacity),
                }
            }
        };
        if let Some(backdrop) = &self.backdrop {
            let rect = Rect {
                x: room[0] as f32,
                y: room[1] as f32,
                width: self.width as f32,
                height: self.height as f32,
            };
            put(backdrop, rect, 0.0, 1.0);
        }
        for (part, pose) in self.parts.iter().zip(poses) {
            if pose.opacity <= 0.0 || pose.scale <= 0.0 {
                continue;
            }
            let size = [part.sprite.width as f32, part.sprite.height as f32];
            let center = [
                room[0] as f32 + part.x as f32 + size[0] / 2.0 + pose.offset[0],
                room[1] as f32 + part.y as f32 + size[1] / 2.0 + pose.offset[1],
            ];
            let rect = Rect {
                x: center[0] - size[0] * pose.scale / 2.0,
                y: center[1] - size[1] * pose.scale / 2.0,
                width: size[0] * pose.scale,
                height: size[1] * pose.scale,
            };
            put(&part.sprite, rect, pose.angle, pose.opacity);
        }
        if let Some((em, color)) = cursor
            && let Some((part, _)) = self.parts.iter().zip(poses).rfind(|(_, p)| p.opacity > 0.0)
        {
            let caret = Sprite::solid(2, 2, color, vec![255; 4]);
            let width = (em * 0.055).max(1.0);
            put(
                &caret,
                Rect {
                    x: room[0] as f32 + part.caret[0] - width * 0.5,
                    y: room[1] as f32 + part.caret[1] - 0.8 * em,
                    width,
                    height: em,
                },
                0.0,
                1.0,
            );
        }
        own_colors(&mut picture, &cover);
        let [alpha, _, _] = cover;
        Sprite::from_planes(width, height, picture, alpha)
    }

    /// The most pixels any one of its pictures has.
    fn most_pixels(&self) -> usize {
        self.parts
            .iter()
            .map(|part| &part.sprite)
            .chain(&self.backdrop)
            .map(|sprite| (sprite.width * sprite.height) as usize)
            .max()
            .unwrap_or(0)
    }
}

/// Gives what was drawn over black its own colors wherever it only
/// partly covers it, from how much it covers.
fn own_colors(picture: &mut [Vec<u8>; 3], cover: &[Vec<u8>; 3]) {
    const UNDER: [i32; 3] = [16, 128, 128];
    for p in 0..3 {
        let under = UNDER[p];
        for (value, &cover) in picture[p].iter_mut().zip(&cover[p.min(1)]) {
            if cover != 0 && cover != 255 {
                let (over, cover) = ((*value as i32 - under) * 255, cover as i32);
                let own = under + (over + over.signum() * cover / 2) / cover;
                *value = own.clamp(0, 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{has_system_font, rasterize};

    fn style(content: &str) -> Style<'_> {
        Style {
            content,
            size: 30.0,
            outline: Some(([0, 0, 0], 2.0)),
            ..Style::default()
        }
    }

    /// Columns with ink, left to right.
    fn columns(sprite: &Sprite) -> Vec<u32> {
        (0..sprite.width)
            .filter(|&x| (0..sprite.height).any(|y| sprite.alpha_at(x, y) > 128))
            .collect()
    }

    #[test]
    fn cursor_tracks_clusters_in_reading_order_and_changes_lines() {
        if !has_system_font() {
            return;
        }
        let units = split(&style("Wi fi\nאב"), Split::Letter).unwrap();
        let parts = &units.parts;
        assert!(parts[0].caret[0] < parts[1].caret[0]);
        let last = parts.len() - 1;
        assert!(parts[last].caret[0] < parts[last - 1].caret[0]);
        assert!(parts[last].caret[1] > parts[0].caret[1]);
        for (i, part) in parts.iter().enumerate() {
            let poses = vec![Pose::REST; i + 1];
            let sprite = units.draw_with_cursor(&poses, [32, 32], Some((30., [255; 3])));
            let [x, y] = part.caret;
            assert!(sprite.alpha_at((x + 32.) as u32, (y + 22.) as u32) > 100);
        }
    }

    #[test]
    fn units_are_letters_words_or_lines_and_rest_where_the_text_is() {
        if !has_system_font() {
            return;
        }
        let count = |content, by| split(&style(content), by).unwrap().len();
        assert_eq!(count("Hi you", Split::Letter), 5);
        assert_eq!(count("Hi you, there", Split::Word), 3);
        assert_eq!(count("Hi you\nthere", Split::Line), 2);
        // A letter and its mark are one; a joined Arabic word stays whole.
        assert_eq!(count("x\u{301}y", Split::Letter), 2);
        assert_eq!(count("بيت من", Split::Letter), 2);

        // At rest, the units put together are the text: same size, ink in
        // the same places.
        let plain = rasterize(&style("Hi you")).unwrap();
        let units = split(&style("Hi you"), Split::Letter).unwrap();
        let rest = units.draw(&[Pose::REST; 5], [0, 0]);
        assert_eq!((rest.width, rest.height), (plain.width, plain.height));
        assert_eq!(columns(&rest), columns(&plain));
        // Hidden, nothing; the first alone, only its columns.
        let hidden = Pose {
            opacity: 0.0,
            ..Pose::REST
        };
        let none = units.draw(&[hidden; 5], [0, 0]);
        assert!(columns(&none).is_empty());
        let first = units.draw(&[Pose::REST, hidden, hidden, hidden, hidden], [0, 0]);
        let shown = columns(&first);
        assert!(!shown.is_empty() && shown.len() < columns(&plain).len() / 3);
        // Moved down by 10, on a picture with room for it.
        let room = units.room([0.0, 10.0], 1.0, false);
        assert!(room[1] >= 10 && room[0] == 0, "{room:?}");
        let low = Pose {
            offset: [0.0, 10.0],
            ..Pose::REST
        };
        let moved = units.draw(&[low; 5], room);
        let rows = |sprite: &Sprite| {
            (0..sprite.height)
                .filter(|&y| (0..sprite.width).any(|x| sprite.alpha_at(x, y) > 128))
                .collect::<Vec<_>>()
        };
        let (was, now) = (rows(&rest), rows(&moved));
        assert_eq!(now[0], was[0] + room[1] + 10);
    }

    #[test]
    fn a_box_is_there_from_the_start() {
        if !has_system_font() {
            return;
        }
        let boxed = Style {
            background: Some(([0, 0, 0], 1.0)),
            ..style("Hi")
        };
        let units = split(&boxed, Split::Word).unwrap();
        let hidden = Pose {
            opacity: 0.0,
            ..Pose::REST
        };
        let empty = units.draw(&[hidden], [0, 0]);
        assert_eq!(empty.alpha_at(1, 1), 255);
        assert_eq!(empty.alpha_at(empty.width / 2, empty.height / 2), 255);
    }
}
