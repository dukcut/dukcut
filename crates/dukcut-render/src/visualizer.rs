//! Draws a visualizer: bars whose lengths are given, side by side or
//! around a circle, or one disc, as a sprite with an alpha mask.

use crate::gradient::{self, Gradient};
use crate::text::Sprite;

/// Bump when what [`draw`] makes of the same bars changes, so that render
/// pieces drawn by older versions are not reused.
pub const VERSION: u32 = 1;

/// How the bars stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Up from the bottom edge.
    Bottom,
    /// Up and down from the middle line.
    Center,
    /// Outward from a circle of `inner` times the radius. One bar is a
    /// disc that grows from that circle to the whole box.
    Radial,
}

/// What a whole-clip waveform has played: the bars before `bars` take
/// `color` (or keep theirs), the others keep theirs at `opacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub bars: usize,
    pub color: Option<[u8; 3]>,
    pub opacity: f32,
}

/// A visualizer to draw.
#[derive(Clone, Debug)]
pub struct Bars<'a> {
    /// The box, in pixels; rounded up to even numbers.
    pub width: f32,
    pub height: f32,
    /// How far each bar reaches, from 0 (nothing) to 1 (the whole box).
    pub values: &'a [f32],
    pub layout: Layout,
    /// The part of each bar's room left empty, from 0 to 0.9.
    pub gap: f32,
    /// Round ends.
    pub round: bool,
    /// Where a radial layout starts, as a fraction of its radius.
    pub inner: f32,
    /// R'G'B'.
    pub color: [u8; 3],
    /// Laid over the whole box instead of `color`.
    pub fill: Option<&'a Gradient>,
    pub played: Option<Played>,
}

/// Signed distance from `(x, y)` into a box `w`×`h` centered on the
/// origin with corners rounded by `r`: positive inside.
fn inside(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let (qx, qy) = (x.abs() - w / 2.0 + r, y.abs() - h / 2.0 + r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    -(outside + qx.max(qy).min(0.0) - r)
}

/// How much of a pixel lies inside an edge `depth` pixels from its center.
fn share(depth: f32) -> f32 {
    (depth + 0.5).clamp(0.0, 1.0)
}

/// Draws `bars` into a sprite of its box.
pub fn draw(bars: &Bars<'_>) -> Sprite {
    let even = |pixels: f32| (pixels.ceil().max(2.0) as u32).div_ceil(2) * 2;
    let (w, h) = (even(bars.width), even(bars.height));
    let (wf, hf) = (w as f32, h as f32);
    let count = bars.values.len().max(1);
    let value = |index: usize| {
        bars.values
            .get(index)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    };
    let tinted = bars.played.is_some_and(|played| played.color.is_some());
    if bars.fill.is_none() && !tinted && bars.layout != Layout::Radial {
        return linear(bars, w, h);
    }
    // How deep each pixel lies inside the bar it falls to, and which bar.
    let mut depths = vec![f32::MIN; (w * h) as usize];
    let mut owners = vec![0u32; (w * h) as usize];
    match bars.layout {
        Layout::Bottom | Layout::Center => {
            let room = wf / count as f32;
            let thick = room * (1.0 - bars.gap);
            let corner = if bars.round { thick / 2.0 } else { 0.0 };
            for column in 0..w {
                let x = column as f32 + 0.5;
                let index = ((x / room) as usize).min(count - 1);
                let length = value(index) * hf;
                if length <= 0.0 {
                    continue;
                }
                let middle = (index as f32 + 0.5) * room;
                let centre = match bars.layout {
                    Layout::Bottom => hf - length / 2.0,
                    _ => hf / 2.0,
                };
                // Only the rows the bar reaches, and one more each way for
                // its soft edge.
                let top = (centre - length / 2.0 - 1.0).floor().max(0.0) as u32;
                let bottom = ((centre + length / 2.0 + 1.0).ceil() as u32).min(h);
                for row in top..bottom {
                    let y = row as f32 + 0.5;
                    let at = (row * w + column) as usize;
                    depths[at] = inside(x - middle, y - centre, thick, length, corner);
                    owners[at] = index as u32;
                }
            }
        }
        Layout::Radial => {
            let radius = wf.min(hf) / 2.0;
            let from = bars.inner.clamp(0.0, 0.99) * radius;
            let (cx, cy) = (wf / 2.0, hf / 2.0);
            let step = std::f32::consts::TAU / count as f32;
            let thick = step * from.max(radius / 4.0) * (1.0 - bars.gap);
            let corner = if bars.round { thick / 2.0 } else { 0.0 };
            for row in 0..h {
                for column in 0..w {
                    let (x, y) = (column as f32 + 0.5 - cx, row as f32 + 0.5 - cy);
                    let at = (row * w + column) as usize;
                    let distance = x.hypot(y);
                    if count == 1 {
                        // One level: a disc from the inner circle out.
                        let reach = from + value(0) * (radius - from);
                        depths[at] = reach - distance;
                        continue;
                    }
                    // Clockwise from the top.
                    let angle = x.atan2(-y).rem_euclid(std::f32::consts::TAU);
                    let index = ((angle / step).round() as usize) % count;
                    let length = value(index) * (radius - from);
                    if length <= 0.0 {
                        continue;
                    }
                    let turn = angle - index as f32 * step;
                    let (along, across) = (distance * turn.cos(), distance * turn.sin());
                    depths[at] = inside(along - from - length / 2.0, across, length, thick, corner);
                    owners[at] = index as u32;
                }
            }
        }
    }
    let paint = bars.fill.map(|fill| fill.paint(w, h));
    let own = gradient::rgb_to_yuv709(bars.color.map(f32::from));
    let played = bars.played.map(|played| {
        (
            played,
            played
                .color
                .map(|c| gradient::rgb_to_yuv709(c.map(f32::from))),
        )
    });
    // In one color, only how much of each pixel is covered.
    if paint.is_none() && !tinted {
        let alpha = depths
            .iter()
            .zip(&owners)
            .map(|(&depth, &owner)| {
                let opacity = match played {
                    Some((played, _)) if owner as usize >= played.bars => played.opacity,
                    _ => 1.0,
                };
                (share(depth) * opacity * 255.0).round() as u8
            })
            .collect();
        return Sprite::solid(w, h, bars.color, alpha);
    }
    let mut colors = Vec::with_capacity(depths.len());
    let mut alpha = Vec::with_capacity(depths.len());
    for (at, (&depth, &owner)) in depths.iter().zip(&owners).enumerate() {
        let (mut color, mut opacity) = match &paint {
            Some(paint) => {
                let (rgb, opacity) = paint[at];
                (gradient::rgb_to_yuv709(rgb), opacity)
            }
            None => (own, 1.0),
        };
        if let Some((played, yuv)) = played {
            match (owner as usize) < played.bars {
                true => color = yuv.unwrap_or(color),
                false => opacity *= played.opacity,
            }
        }
        colors.push(color);
        let shown = share(depth) * opacity;
        alpha.push(match paint.is_some() {
            true => (shown * 255.0 + gradient::dither(at as u32 % w, at as u32 / w))
                .round()
                .clamp(0.0, 255.0) as u8,
            false => (shown * 255.0).round() as u8,
        });
    }
    let fallback = colors.first().copied().unwrap_or([16.0, 128.0, 128.0]);
    match paint.is_some() {
        true => Sprite::from_colors_dithered(w, h, &colors, alpha, fallback),
        false => Sprite::from_colors(w, h, &colors, alpha, fallback),
    }
}

/// [`draw`] for bars side by side in one color: how much of each pixel
/// they cover, a column at a time, the straight middle of a bar filled
/// without measuring each of its pixels.
fn linear(bars: &Bars<'_>, w: u32, h: u32) -> Sprite {
    let (wf, hf) = (w as f32, h as f32);
    let count = bars.values.len().max(1);
    let room = wf / count as f32;
    let thick = room * (1.0 - bars.gap);
    let corner = if bars.round { thick / 2.0 } else { 0.0 };
    let mut alpha = vec![0u8; (w * h) as usize];
    for column in 0..w {
        let x = column as f32 + 0.5;
        let index = ((x / room) as usize).min(count - 1);
        let length = bars
            .values
            .get(index)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
            * hf;
        if length <= 0.0 {
            continue;
        }
        let opacity = match bars.played {
            Some(played) if index >= played.bars => played.opacity,
            _ => 1.0,
        };
        let (dx, centre) = (
            x - (index as f32 + 0.5) * room,
            match bars.layout {
                Layout::Bottom => hf - length / 2.0,
                _ => hf / 2.0,
            },
        );
        let r = corner.min(thick / 2.0).min(length / 2.0).max(0.0);
        let top = (centre - length / 2.0 - 1.0).floor().max(0.0) as u32;
        let bottom = ((centre + length / 2.0 + 1.0).ceil() as u32).min(h);
        // Rows whose depth is that of the bar's sides alone: away from
        // its ends and their rounding by more than a pixel.
        let (straight_from, straight_to) = (
            centre - length / 2.0 + r + 1.0,
            centre + length / 2.0 - r - 1.0,
        );
        let side = (share(inside(dx, 0.0, thick, length, corner)) * opacity * 255.0).round() as u8;
        for row in top..bottom {
            let y = row as f32 + 0.5;
            let at = (row * w + column) as usize;
            alpha[at] = match (straight_from..=straight_to).contains(&y) {
                true => side,
                false => (share(inside(dx, y - centre, thick, length, corner)) * opacity * 255.0)
                    .round() as u8,
            };
        }
    }
    Sprite::solid(w, h, bars.color, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(values: &[f32], layout: Layout) -> Sprite {
        draw(&Bars {
            width: 40.0,
            height: 20.0,
            values,
            layout,
            gap: 0.5,
            round: false,
            inner: 0.5,
            color: [255; 3],
            fill: None,
            played: None,
        })
    }

    /// Rows of `column` that are drawn.
    fn drawn(sprite: &Sprite, column: u32) -> Vec<u32> {
        (0..sprite.height)
            .filter(|&row| sprite.alpha_at(column, row) > 127)
            .collect()
    }

    #[test]
    fn bars_stand_on_the_bottom_or_around_the_middle() {
        let sprite = bars(&[1.0, 0.5, 0.0, 0.25], Layout::Bottom);
        assert_eq!(drawn(&sprite, 5).len(), 20);
        assert_eq!(drawn(&sprite, 15), (10..20).collect::<Vec<_>>());
        assert!(drawn(&sprite, 25).is_empty());
        // Between bars, the gap.
        assert!(drawn(&sprite, 9).is_empty());
        let sprite = bars(&[1.0, 0.5, 0.0, 0.25], Layout::Center);
        assert_eq!(drawn(&sprite, 15), (5..15).collect::<Vec<_>>());
    }

    #[test]
    fn one_radial_value_is_a_disc_from_the_inner_circle() {
        let quiet = bars(&[0.0], Layout::Radial);
        let loud = bars(&[1.0], Layout::Radial);
        // Radius 10, inner 5 at rest.
        assert_eq!(drawn(&quiet, 20).len(), 10);
        assert_eq!(drawn(&loud, 20).len(), 20);
    }
}
