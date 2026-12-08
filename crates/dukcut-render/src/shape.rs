//! Draws shapes (rectangles, ellipses, polygons, stars, lines, arrows and
//! filled outlines) as picture layers with an alpha mask, in one color or a
//! gradient.

use crate::cpu::rgb_to_yuv709;
use crate::gradient::{self, Gradient};
use crate::text::Sprite;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rect,
    Ellipse,
}

/// How far the point `(x, y)` lies inside the shape's edge, in pixels;
/// negative outside.
fn depth(kind: Kind, width: f32, height: f32, radius: f32, x: f32, y: f32) -> f32 {
    // Distance from the center, folded into the first quadrant.
    let (px, py) = ((x - width / 2.0).abs(), (y - height / 2.0).abs());
    let (hw, hh) = (width / 2.0, height / 2.0);
    match kind {
        Kind::Rect => {
            // Signed distance to a rounded box, negative inside.
            let (qx, qy) = (px - hw + radius, py - hh + radius);
            let outside = qx.max(0.0).hypot(qy.max(0.0));
            -(outside + qx.max(qy).min(0.0) - radius)
        }
        Kind::Ellipse => {
            // First-order distance to the outline: exact for a circle.
            let level = (px / hw).powi(2) + (py / hh).powi(2) - 1.0;
            let slope = 2.0 * (px / (hw * hw)).hypot(py / (hh * hh));
            if slope > 0.0 {
                -level / slope
            } else {
                hw.min(hh)
            }
        }
    }
}

/// How much of a pixel lies inside an edge `depth` pixels from its
/// center, from 0 to 1. The edge is one pixel wide, which is enough to look smooth.
fn share(depth: f32) -> f32 {
    (depth + 0.5).clamp(0.0, 1.0)
}

/// The length of the sprite that holds a shape `size` pixels long from
/// `start` along one axis: even, for its chroma.
pub fn room(size: f32, start: f32) -> u32 {
    ((start + size).ceil().max(1.0) as u32).div_ceil(2) * 2
}

/// Where a shape `size` pixels long starts to be in the middle of the
/// sprite that holds it.
pub fn middle(size: f32) -> f32 {
    (room(size, 0.0) as f32 - size) / 2.0
}

/// Like [`rasterize`], with a border `outline.1` pixels wide in the color
/// `outline.0` drawn inside the shape's edge, so the shape keeps its size.
/// The border follows rounded corners and ellipses at a constant width.
pub fn rasterize_outlined(
    kind: Kind,
    width: f32,
    height: f32,
    radius: f32,
    color: [u8; 3],
    outline: ([u8; 3], f32),
    start: [f32; 2],
) -> Sprite {
    let [x, y] = start;
    let (w, h) = (room(width, x), room(height, y));
    let radius = radius.clamp(0.0, width.min(height) / 2.0);
    let (fill, line) = (
        rgb_to_yuv709(color).map(f32::from),
        rgb_to_yuv709(outline.0).map(f32::from),
    );
    let mut alpha = Vec::with_capacity((w * h) as usize);
    let mut colors = Vec::with_capacity((w * h) as usize);
    for row in 0..h {
        for column in 0..w {
            let inside = depth(
                kind,
                width,
                height,
                radius,
                column as f32 + 0.5 - x,
                row as f32 + 0.5 - y,
            );
            alpha.push((share(inside) * 255.0).round() as u8);
            let filled = share(inside - outline.1);
            colors.push([0, 1, 2].map(|c| line[c] + (fill[c] - line[c]) * filled));
        }
    }
    Sprite::from_colors(w, h, &colors, alpha, line)
}

/// A `width`×`height` pixel shape in one R'G'B' color, exactly that size,
/// from `start` (across and down) in a sprite as large as [`room`] says.
/// `radius` rounds the corners of a rectangle.
pub fn rasterize(
    kind: Kind,
    width: f32,
    height: f32,
    radius: f32,
    color: [u8; 3],
    start: [f32; 2],
) -> Sprite {
    let [x, y] = start;
    let (w, h) = (room(width, x), room(height, y));
    let depths = box_depths(kind, w, h, [x, y, width, height], radius);
    Sprite::solid(w, h, color, coverage(&depths, 0.0, false))
}

/// The opacity of each pixel of a `width`×`height` shape, row by row, from
/// 0 to 255. `radius` rounds the corners of a rectangle; it is clamped to
/// half the shorter side.
pub fn mask(kind: Kind, width: u32, height: u32, radius: f32) -> Vec<u8> {
    let radius = radius.clamp(0.0, width.min(height) as f32 / 2.0);
    (0..height)
        .flat_map(|row| (0..width).map(move |column| (column, row)))
        .map(|(column, row)| {
            let share = share(depth(
                kind,
                width as f32,
                height as f32,
                radius,
                column as f32 + 0.5,
                row as f32 + 0.5,
            ));
            (share * 255.0).round() as u8
        })
        .collect()
}

/// How far each pixel of a `width`×`height` picture lies inside a rectangle
/// or an ellipse placed at `at`, `[x, y, width, height]` in pixels: row by
/// row, negative outside. `radius` rounds the corners of a rectangle.
pub fn box_depths(kind: Kind, width: u32, height: u32, at: [f32; 4], radius: f32) -> Vec<f32> {
    let [x, y, w, h] = at;
    let radius = radius.clamp(0.0, w.min(h) / 2.0);
    (0..height)
        .flat_map(|row| (0..width).map(move |column| (column, row)))
        .map(|(column, row)| {
            depth(
                kind,
                w,
                h,
                radius,
                column as f32 + 0.5 - x,
                row as f32 + 0.5 - y,
            )
        })
        .collect()
}

/// Lowers each value of `nearest` to the distance from its pixel's center
/// to the segment from `a` to `b`, where that is less. Only pixels within
/// `reach` of the segment are looked at.
fn approach(nearest: &mut [f32], width: u32, height: u32, a: [f32; 2], b: [f32; 2], reach: f32) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let first = (a[1].min(b[1]) - reach - 0.5).floor().max(0.0) as u32;
    let last = (a[1].max(b[1]) + reach + 0.5).ceil().min(height as f32) as u32;
    for row in first..last {
        let y = row as f32 + 0.5;
        // The part of the segment within `reach` rows of this one.
        let (from, to) = match dy == 0.0 {
            true => (0.0, 1.0),
            false => {
                let (p, q) = ((y - reach - a[1]) / dy, (y + reach - a[1]) / dy);
                (p.min(q).clamp(0.0, 1.0), p.max(q).clamp(0.0, 1.0))
            }
        };
        let (x0, x1) = (a[0] + from * dx, a[0] + to * dx);
        let left = (x0.min(x1) - reach - 0.5).floor().max(0.0) as u32;
        let right = (x0.max(x1) + reach + 0.5).ceil().min(width as f32) as u32;
        for column in left..right {
            let x = column as f32 + 0.5;
            let along = match length > 0.0 {
                true => (((x - a[0]) * dx + (y - a[1]) * dy) / length).clamp(0.0, 1.0),
                false => 0.0,
            };
            let distance = (x - a[0] - along * dx).hypot(y - a[1] - along * dy);
            let slot = &mut nearest[(row * width + column) as usize];
            *slot = slot.min(distance);
        }
    }
}

/// How far each pixel of a `width`×`height` picture lies inside the area
/// that closed outlines enclose, row by row; negative outside. `contours`
/// are the corners of each outline in pixels. With `even_odd` an area is
/// inside when an odd number of outlines surround it, otherwise when they
/// do not cancel out by going round it opposite ways (the two fill rules
/// of SVG). Depths are exact up to `reach` pixels from an edge and stop
/// growing there.
pub fn polygon_depths(
    width: u32,
    height: u32,
    contours: &[Vec<[f32; 2]>],
    even_odd: bool,
    reach: f32,
) -> Vec<f32> {
    let edges = || {
        contours
            .iter()
            .flat_map(|contour| contour.iter().zip(contour.iter().cycle().skip(1)))
    };
    let mut depths = vec![reach; (width * height) as usize];
    for (a, b) in edges() {
        approach(&mut depths, width, height, *a, *b, reach);
    }
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for (row, depths) in depths.chunks_exact_mut(width as usize).enumerate() {
        // Where the edges cross the middle of this row, and which way.
        let y = row as f32 + 0.5;
        crossings.clear();
        crossings.extend(
            edges()
                .filter(|(a, b)| (a[1] <= y) != (b[1] <= y))
                .map(|(a, b)| {
                    let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    (x, if b[1] > a[1] { 1 } else { -1 })
                }),
        );
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let column = |x: f32| (x - 0.5).ceil().clamp(0.0, width as f32) as usize;
        let (mut winding, mut outside_from) = (0, 0);
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            let inside = match even_odd {
                true => winding % 2 != 0,
                false => winding != 0,
            };
            if inside {
                let (from, to) = (column(pair[0].0), column(pair[1].0));
                depths[outside_from.min(from)..from]
                    .iter_mut()
                    .for_each(|depth| *depth = -*depth);
                outside_from = outside_from.max(to);
            }
        }
        depths[outside_from..]
            .iter_mut()
            .for_each(|depth| *depth = -*depth);
    }
    depths
}

/// Length and half the width of an arrow's head, as multiples of the
/// thickness of its line.
const HEAD: [f32; 2] = [3.0, 1.5];

/// How far a line `thickness` pixels thick reaches to the sides of the
/// points it goes through, with an arrow's `head` or without.
pub fn margin(thickness: f32, head: bool) -> f32 {
    thickness * if head { HEAD[1] } else { 0.5 }
}

/// How far each pixel of a `width`×`height` picture lies inside a line
/// `thickness` pixels thick through `points` (in pixels), with round ends
/// and corners: row by row, negative outside. With `head` the line ends
/// in an arrowhead whose tip is the last point.
pub fn stroke_depths(
    width: u32,
    height: u32,
    points: &[[f32; 2]],
    thickness: f32,
    head: bool,
) -> Vec<f32> {
    let half = thickness / 2.0;
    let reach = half + 1.0;
    let mut points = points.to_vec();
    // The head's tip, the middle of its base and half its base.
    let mut triangle = None;
    if head && let Some(tip) = points.pop() {
        let behind = points.iter().rev().find(|point| **point != tip);
        let (dx, dy) = behind.map_or((1.0, 0.0), |from| {
            let (dx, dy) = (tip[0] - from[0], tip[1] - from[1]);
            let length = dx.hypot(dy);
            (dx / length, dy / length)
        });
        let length = HEAD[0] * thickness;
        let base = [tip[0] - dx * length, tip[1] - dy * length];
        let side = [-dy * HEAD[1] * thickness, dx * HEAD[1] * thickness];
        triangle = Some([
            tip,
            [base[0] + side[0], base[1] + side[1]],
            [base[0] - side[0], base[1] - side[1]],
        ]);
        // The line stops inside the head, so its round end does not show
        // past the tip.
        if let Some(last) = points.last()
            && (tip[0] - last[0]).hypot(tip[1] - last[1]) > length
        {
            points.push(base);
        }
    }
    let mut nearest = vec![reach; (width * height) as usize];
    for pair in points.windows(2) {
        approach(&mut nearest, width, height, pair[0], pair[1], reach);
    }
    if let [only] = points[..] {
        approach(&mut nearest, width, height, only, only, reach);
    }
    let mut depths: Vec<f32> = nearest.iter().map(|distance| half - distance).collect();
    if let Some(corners) = triangle {
        let low = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min) - 1.0;
        let high = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max) + 1.0;
        let columns = low(0).max(0.0) as u32..high(0).ceil().clamp(0.0, width as f32) as u32;
        for row in low(1).max(0.0) as u32..high(1).ceil().clamp(0.0, height as f32) as u32 {
            for column in columns.clone() {
                let (x, y) = (column as f32 + 0.5, row as f32 + 0.5);
                // Inside a triangle, the depth is the distance to its nearest side.
                let inside = (0..3)
                    .map(|i| {
                        let (a, b) = (corners[i], corners[(i + 1) % 3]);
                        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                        ((y - a[1]) * ex - (x - a[0]) * ey) / ex.hypot(ey)
                    })
                    .fold(f32::MAX, f32::min);
                let slot = &mut depths[(row * width + column) as usize];
                *slot = slot.max(inside);
            }
        }
    }
    depths
}

/// A `width`×`height` sprite (both even) in one R'G'B' color of what lies
/// inside, given how deep inside each pixel is. `outline` is the color and
/// width in pixels of a border drawn inside the edge.
pub fn sprite(
    width: u32,
    height: u32,
    depths: &[f32],
    color: [u8; 3],
    outline: Option<([u8; 3], f32)>,
) -> Sprite {
    let alpha = coverage(depths, 0.0, false);
    let Some((border, thick)) = outline else {
        return Sprite::solid(width, height, color, alpha);
    };
    let (fill, line) = (
        rgb_to_yuv709(color).map(f32::from),
        rgb_to_yuv709(border).map(f32::from),
    );
    let colors: Vec<[f32; 3]> = depths
        .iter()
        .map(|depth| {
            let filled = share(depth - thick);
            [0, 1, 2].map(|c| line[c] + (fill[c] - line[c]) * filled)
        })
        .collect();
    Sprite::from_colors(width, height, &colors, alpha, line)
}

/// Like [`sprite`], filled with `gradient` laid over the whole
/// `width`×`height` box instead of one color, dithered so it shows no
/// bands. The border stays in its own color; where the gradient is not
/// opaque, the shape is as clear as it is.
pub fn gradient_sprite(
    width: u32,
    height: u32,
    depths: &[f32],
    gradient: &Gradient,
    outline: Option<([u8; 3], f32)>,
) -> Sprite {
    let paint = gradient.paint(width, height);
    let opaque = gradient.is_opaque();
    let line = outline.map(|(color, thick)| (rgb_to_yuv709(color).map(f32::from), thick));
    let mut alpha = Vec::with_capacity(depths.len());
    let mut colors = Vec::with_capacity(depths.len());
    for (at, (depth, (color, opacity))) in depths.iter().zip(paint).enumerate() {
        let fill = gradient::rgb_to_yuv709(color);
        let covered = share(*depth);
        let (color, shown) = match line {
            None => (fill, opacity),
            Some((line, thick)) => {
                // The border is opaque; the fill inside it as the gradient says.
                let filled = share(depth - thick);
                let (border, inside) = (1.0 - filled, filled * opacity);
                let shown = border + inside;
                let color = match shown > 0.0 {
                    true => [0, 1, 2].map(|c| (line[c] * border + fill[c] * inside) / shown),
                    false => line,
                };
                (color, shown)
            }
        };
        colors.push(color);
        alpha.push(match opaque {
            // Exactly the coverage of a shape in one color.
            true => (covered * 255.0).round() as u8,
            false => {
                let (x, y) = (at as u32 % width, at as u32 / width);
                (covered * shown * 255.0 + gradient::dither(x, y))
                    .round()
                    .clamp(0.0, 255.0) as u8
            }
        });
    }
    let fallback = colors.first().copied().unwrap_or([16.0, 128.0, 128.0]);
    Sprite::from_colors_dithered(width, height, &colors, alpha, fallback)
}

/// The corners of a regular polygon with `sides` sides, or of a star with
/// `sides` points whose inner corners are `inner` times as far from the
/// middle as its points: around a circle of radius 1 centered on the
/// origin, clockwise (y points down) from a corner at the top.
pub fn polygon(sides: u32, inner: Option<f32>) -> Vec<[f32; 2]> {
    let sides = sides.max(3);
    let step = std::f32::consts::PI / sides as f32;
    let corner = |index: u32, radius: f32| {
        let angle = index as f32 * step - std::f32::consts::FRAC_PI_2;
        [radius * angle.cos(), radius * angle.sin()]
    };
    match inner {
        None => (0..sides).map(|index| corner(2 * index, 1.0)).collect(),
        Some(inner) => (0..2 * sides)
            .map(|index| corner(index, if index % 2 == 0 { 1.0 } else { inner }))
            .collect(),
    }
}

/// The outline of a closed polygon with each corner rounded off by an arc
/// of `radius` (in the corners' own units), cut into short edges. Where two
/// corners are too close for the full radius, it is made smaller.
pub fn rounded(corners: &[[f32; 2]], radius: f32) -> Vec<[f32; 2]> {
    let count = corners.len();
    if radius <= 0.0 || count < 3 {
        return corners.to_vec();
    }
    let mut out = Vec::new();
    for index in 0..count {
        let here = corners[index];
        let before = corners[(index + count - 1) % count];
        let after = corners[(index + 1) % count];
        let toward = |to: [f32; 2]| {
            let (dx, dy) = (to[0] - here[0], to[1] - here[1]);
            let length = dx.hypot(dy);
            ([dx / length, dy / length], length)
        };
        let ((a, along_a), (b, along_b)) = (toward(before), toward(after));
        // Half the angle between the two edges.
        let half = (a[0] * b[0] + a[1] * b[1]).clamp(-1.0, 1.0).acos() / 2.0;
        if !(half > 1e-4 && half < std::f32::consts::FRAC_PI_2 - 1e-4) {
            out.push(here);
            continue;
        }
        // Where the arc meets each edge, no further than half along it.
        let cut = (radius / half.tan()).min(along_a / 2.0).min(along_b / 2.0);
        let radius = cut * half.tan();
        let middle = {
            let (x, y) = (a[0] + b[0], a[1] + b[1]);
            let length = x.hypot(y);
            [x / length, y / length]
        };
        let center = [
            here[0] + middle[0] * radius / half.sin(),
            here[1] + middle[1] * radius / half.sin(),
        ];
        let start = [here[0] + a[0] * cut, here[1] + a[1] * cut];
        let end = [here[0] + b[0] * cut, here[1] + b[1] * cut];
        let from = (start[1] - center[1]).atan2(start[0] - center[0]);
        let to = (end[1] - center[1]).atan2(end[0] - center[0]);
        // The short way round.
        let mut sweep = to - from;
        if sweep > std::f32::consts::PI {
            sweep -= std::f32::consts::TAU;
        } else if sweep < -std::f32::consts::PI {
            sweep += std::f32::consts::TAU;
        }
        // Edges about a quarter of a pixel off the true arc at most, when
        // the units are pixels.
        let steps = ((sweep.abs() * (radius.max(0.0) * 2.0).sqrt()).ceil() as usize).clamp(2, 256);
        for step in 0..=steps {
            let angle = from + sweep * step as f32 / steps as f32;
            out.push([
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
            ]);
        }
    }
    out
}

/// Extracts the sub-polyline of an open `points` path from fraction `start` to
/// `end` (`0..=1`) of its arc length. Returns empty when `end <= start` or the
/// path has zero length.
pub fn trim_open(points: &[[f32; 2]], start: f32, end: f32) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return Vec::new();
    }
    let (start, end) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    if end <= start + 1e-7 {
        return Vec::new();
    }
    let total: f32 = points
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let (d0, d1) = (start * total, end * total);
    let lerp =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let mut out: Vec<[f32; 2]> = Vec::new();
    let mut acc = 0.0f32;
    for w in points.windows(2) {
        let len = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        let next = acc + len;
        if len > 0.0 && next >= d0 && acc <= d1 {
            let t0 = ((d0 - acc) / len).clamp(0.0, 1.0);
            let t1 = ((d1 - acc) / len).clamp(0.0, 1.0);
            let p0 = lerp(w[0], w[1], t0);
            let p1 = lerp(w[0], w[1], t1);
            if out.last() != Some(&p0) {
                out.push(p0);
            }
            if out.last() != Some(&p1) {
                out.push(p1);
            }
        }
        acc = next;
    }
    out
}

/// Extracts the trimmed sub-polyline(s) of a closed `contour` (closing edge
/// from `last` back to `first`) for `[start, end]` shifted by `offset`
/// (wrapping smoothly around the seam so a spinner never breaks at 0/1).
pub fn trim_closed(contour: &[[f32; 2]], start: f32, end: f32, offset: f32) -> Vec<Vec<[f32; 2]>> {
    if contour.len() < 2 {
        return Vec::new();
    }
    let (start, end) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    let span = end - start;
    if span <= 1e-7 {
        return Vec::new();
    }
    let mut closed = Vec::with_capacity(contour.len() + 1);
    closed.extend_from_slice(contour);
    closed.push(contour[0]);
    if span >= 1.0 - 1e-6 {
        return vec![closed];
    }
    let s = (start + offset).rem_euclid(1.0);
    let e = s + span;
    if e <= 1.0 {
        let seg = trim_open(&closed, s, e);
        if seg.len() >= 2 {
            vec![seg]
        } else {
            Vec::new()
        }
    } else {
        let mut combined = trim_open(&closed, s, 1.0);
        let head = trim_open(&closed, 0.0, (e - 1.0).min(1.0));
        for pt in head {
            if combined.last() != Some(&pt) {
                combined.push(pt);
            }
        }
        if combined.len() >= 2 {
            vec![combined]
        } else {
            Vec::new()
        }
    }
}

/// Closed clockwise contour of a rectangle `at = [x, y, w, h]` with corner
/// `radius`, inset by `inset` pixels from its outer edge.
pub fn rect_contour(at: [f32; 4], radius: f32, inset: f32) -> Vec<[f32; 2]> {
    let [x, y, w, h] = at;
    let half_min = w.min(h) / 2.0;
    let inset = inset.clamp(0.0, half_min);
    let r = (radius.clamp(0.0, half_min) - inset).max(0.0);
    let corners = [
        [x + inset, y + inset],
        [x + w - inset, y + inset],
        [x + w - inset, y + h - inset],
        [x + inset, y + h - inset],
    ];
    rounded(&corners, r)
}

/// Closed clockwise contour of an ellipse `at = [x, y, w, h]`, inset by
/// `inset` pixels from its outer edge, starting at 12 o'clock.
pub fn ellipse_contour(at: [f32; 4], inset: f32) -> Vec<[f32; 2]> {
    let [x, y, w, h] = at;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let rx = (w / 2.0 - inset).max(0.0);
    let ry = (h / 2.0 - inset).max(0.0);
    let steps = ((std::f32::consts::TAU * rx.max(ry)).sqrt() * 4.0)
        .ceil()
        .clamp(48.0, 512.0) as usize;
    (0..steps)
        .map(|i| {
            let angle =
                std::f32::consts::TAU * i as f32 / steps as f32 - std::f32::consts::FRAC_PI_2;
            [cx + rx * angle.cos(), cy + ry * angle.sin()]
        })
        .collect()
}

/// Signed depth inside one or more open stroked polylines of `thickness`
/// pixels with round caps and joins (`half - distance`).
pub fn stroke_polylines_depths(
    width: u32,
    height: u32,
    strokes: &[Vec<[f32; 2]>],
    thickness: f32,
) -> Vec<f32> {
    let len = (width * height) as usize;
    if strokes.is_empty() || thickness <= 0.0 {
        return vec![-1.0; len];
    }
    let half = thickness / 2.0;
    let reach = half + 1.0;
    let mut nearest = vec![reach; len];
    for stroke in strokes {
        for pair in stroke.windows(2) {
            approach(&mut nearest, width, height, pair[0], pair[1], reach);
        }
        if let [only] = stroke[..] {
            approach(&mut nearest, width, height, only, only, reach);
        }
    }
    nearest
        .into_iter()
        .map(|distance| half - distance)
        .collect()
}

/// A transparent `width`×`height` sprite (even dimensions, at least 2×2).
pub fn empty_sprite(width: u32, height: u32) -> Sprite {
    let w = width.max(2).div_ceil(2) * 2;
    let h = height.max(2).div_ceil(2) * 2;
    Sprite::solid(w, h, [0, 0, 0], vec![0; (w * h) as usize])
}

/// Composes a solid-color shape fill (with `fill_opacity` in `0..=1`) and an
/// optional independently trimmed outline (`outline_depths`, `outline_color`)
/// using Porter-Duff source-over.
pub fn sprite_composed(
    width: u32,
    height: u32,
    fill_depths: &[f32],
    color: [u8; 3],
    fill_opacity: f32,
    outline: Option<([u8; 3], &[f32])>,
) -> Sprite {
    let fill_opacity = fill_opacity.clamp(0.0, 1.0);
    let fill = rgb_to_yuv709(color).map(f32::from);
    let Some((border_rgb, outline_depths)) = outline else {
        let alpha: Vec<u8> = fill_depths
            .iter()
            .map(|&d| (share(d) * fill_opacity * 255.0).round() as u8)
            .collect();
        return Sprite::solid(width, height, color, alpha);
    };
    let line = rgb_to_yuv709(border_rgb).map(f32::from);
    let mut alpha = Vec::with_capacity(fill_depths.len());
    let mut colors = Vec::with_capacity(fill_depths.len());
    for (&fd, &od) in fill_depths.iter().zip(outline_depths) {
        let oa = share(od);
        let fa = share(fd) * fill_opacity * (1.0 - oa);
        let out_a = oa + fa;
        let col = if out_a > 0.0 {
            [0, 1, 2].map(|c| (line[c] * oa + fill[c] * fa) / out_a)
        } else {
            line
        };
        colors.push(col);
        alpha.push((out_a.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    Sprite::from_colors(width, height, &colors, alpha, line)
}

/// Composes a gradient shape fill (with `fill_opacity` in `0..=1`) and an
/// optional independently trimmed outline (`outline_depths`, `outline_color`).
pub fn gradient_sprite_composed(
    width: u32,
    height: u32,
    fill_depths: &[f32],
    gradient: &Gradient,
    fill_opacity: f32,
    outline: Option<([u8; 3], &[f32])>,
) -> Sprite {
    let fill_opacity = fill_opacity.clamp(0.0, 1.0);
    let paint = gradient.paint(width, height);
    let line = outline.map(|(rgb, depths)| (rgb_to_yuv709(rgb).map(f32::from), depths));
    let mut alpha = Vec::with_capacity(fill_depths.len());
    let mut colors = Vec::with_capacity(fill_depths.len());
    for (at, (&fd, (rgb, g_opacity))) in fill_depths.iter().zip(paint).enumerate() {
        let fill = gradient::rgb_to_yuv709(rgb);
        let (col, out_a) = match line {
            None => (fill, share(fd) * g_opacity * fill_opacity),
            Some((line_col, outline_depths)) => {
                let oa = share(outline_depths[at]);
                let fa = share(fd) * g_opacity * fill_opacity * (1.0 - oa);
                let out_a = oa + fa;
                let col = if out_a > 0.0 {
                    [0, 1, 2].map(|c| (line_col[c] * oa + fill[c] * fa) / out_a)
                } else {
                    line_col
                };
                (col, out_a)
            }
        };
        colors.push(col);
        let (x, y) = (at as u32 % width, at as u32 / width);
        alpha.push(
            (out_a * 255.0 + gradient::dither(x, y))
                .round()
                .clamp(0.0, 255.0) as u8,
        );
    }
    let fallback = colors.first().copied().unwrap_or([16.0, 128.0, 128.0]);
    Sprite::from_colors_dithered(width, height, &colors, alpha, fallback)
}

/// The opacity of each pixel, from 0 to 255, given how deep inside a shape
/// it is. The edge is `feather` pixels wide, centered on the shape's own,
/// and at least the one pixel that makes it smooth. With `invert` the
/// outside is opaque instead.
pub fn coverage(depths: &[f32], feather: f32, invert: bool) -> Vec<u8> {
    let soft = feather.max(1.0);
    let sign = if invert { -1.0 } else { 1.0 };
    depths
        .iter()
        .map(|depth| ((sign * depth / soft + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_as_thick_as_asked_with_round_ends() {
        // Horizontal, 10 px thick, from (20, 20) to (80, 20).
        let depths = stroke_depths(100, 40, &[[20.0, 20.0], [80.0, 20.0]], 10.0, false);
        let line = sprite(100, 40, &depths, [255, 255, 255], None);
        assert_eq!(line.alpha_at(50, 20), 255);
        assert_eq!((line.alpha_at(50, 15), line.alpha_at(50, 24)), (255, 255));
        assert_eq!((line.alpha_at(50, 13), line.alpha_at(50, 26)), (0, 0));
        // The ends are half discs past the end points, not square.
        assert_eq!((line.alpha_at(16, 20), line.alpha_at(83, 20)), (255, 255));
        assert_eq!((line.alpha_at(13, 20), line.alpha_at(86, 20)), (0, 0));
        assert_eq!(line.alpha_at(15, 15), 0);
        // A diagonal covers thickness × length, plus the two half discs.
        let depths = stroke_depths(100, 100, &[[20.0, 20.0], [80.0, 50.0]], 8.0, false);
        let covered: f32 = coverage(&depths, 0.0, false)
            .iter()
            .map(|a| *a as f32 / 255.0)
            .sum();
        let expected = 8.0 * 60f32.hypot(30.0) + std::f32::consts::PI * 16.0;
        assert!((covered - expected).abs() < expected * 0.01, "{covered}");
        // A corner is filled all the way round.
        let bent = stroke_depths(
            60,
            60,
            &[[10.0, 50.0], [50.0, 50.0], [50.0, 10.0]],
            10.0,
            false,
        );
        let bent = sprite(60, 60, &bent, [255; 3], None);
        assert_eq!(bent.alpha_at(52, 52), 255);
        assert_eq!(bent.alpha_at(30, 30), 0);
    }

    #[test]
    fn an_arrow_ends_in_a_head_that_points_at_its_last_point() {
        // 4 px thick, pointing right at (90, 30): the head is 12 px long
        // and 12 px across at its base.
        let depths = stroke_depths(100, 60, &[[10.0, 30.0], [90.0, 30.0]], 4.0, true);
        let arrow = sprite(100, 60, &depths, [255; 3], None);
        assert_eq!(arrow.alpha_at(50, 30), 255);
        assert_eq!(arrow.alpha_at(50, 34), 0);
        // Just past its base the head is nearly its full width.
        assert_eq!((arrow.alpha_at(79, 26), arrow.alpha_at(79, 34)), (255, 255));
        assert_eq!((arrow.alpha_at(79, 23), arrow.alpha_at(76, 26)), (0, 0));
        // It narrows to the tip and nothing lies past it.
        assert_eq!(arrow.alpha_at(87, 30), 255);
        assert_eq!((arrow.alpha_at(87, 27), arrow.alpha_at(91, 30)), (0, 0));
        assert_eq!(margin(4.0, true), 6.0);
        assert_eq!(margin(4.0, false), 2.0);
        // Pointing down instead.
        let depths = stroke_depths(60, 100, &[[30.0, 10.0], [30.0, 90.0]], 4.0, true);
        let down = sprite(60, 100, &depths, [255; 3], None);
        assert_eq!((down.alpha_at(26, 79), down.alpha_at(34, 79)), (255, 255));
        assert_eq!(down.alpha_at(30, 91), 0);
    }

    fn square(x: f32, y: f32, side: f32, clockwise: bool) -> Vec<[f32; 2]> {
        let mut corners = vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]];
        if !clockwise {
            corners.reverse();
        }
        corners
    }

    #[test]
    fn an_outline_is_filled_by_either_rule() {
        // A triangle: half of its 40×40 box.
        let triangle = vec![vec![[10.0, 10.0], [50.0, 10.0], [10.0, 50.0]]];
        let depths = polygon_depths(60, 60, &triangle, false, 1.0);
        let filled = sprite(60, 60, &depths, [255; 3], None);
        assert_eq!(filled.alpha_at(15, 15), 255);
        assert_eq!((filled.alpha_at(45, 45), filled.alpha_at(5, 30)), (0, 0));
        let covered: f32 = (0..60)
            .flat_map(|y| (0..60).map(move |x| (x, y)))
            .map(|(x, y)| filled.alpha_at(x, y) as f32 / 255.0)
            .sum();
        assert!((covered - 800.0).abs() < 8.0, "{covered}");

        // A square inside a square: a hole when it goes the other way
        // round, or by the even-odd rule whichever way it goes.
        let center = |inner: bool, even_odd: bool| {
            let nested = [
                square(4.0, 4.0, 40.0, true),
                square(14.0, 14.0, 20.0, inner),
            ];
            let depths = polygon_depths(48, 48, &nested, even_odd, 1.0);
            let alpha = coverage(&depths, 0.0, false);
            (alpha[24 * 48 + 24], alpha[8 * 48 + 8])
        };
        assert_eq!(center(true, false), (255, 255));
        assert_eq!(center(false, false), (0, 255));
        assert_eq!(center(true, true), (0, 255));
        assert_eq!(center(false, true), (0, 255));

        // A border inside the edge, in its own color.
        let depths = polygon_depths(48, 48, &[square(4.0, 4.0, 40.0, true)], false, 5.0);
        let bordered = sprite(48, 48, &depths, [0, 0, 255], Some(([255, 0, 0], 4.0)));
        let luma = |x: u32, y: u32| bordered.layer().planes[0][(y * 48 + x) as usize];
        assert_eq!(luma(6, 24), rgb_to_yuv709([255, 0, 0])[0]);
        assert_eq!(luma(24, 24), rgb_to_yuv709([0, 0, 255])[0]);
        assert_eq!(bordered.alpha_at(6, 24), 255);
    }

    #[test]
    fn a_mask_can_be_soft_or_inverted() {
        // An ellipse over the middle of an 80×40 picture.
        let depths = box_depths(Kind::Ellipse, 80, 40, [20.0, 10.0, 40.0, 20.0], 0.0);
        let at = |plane: &[u8], x: usize, y: usize| plane[y * 80 + x];
        let sharp = coverage(&depths, 0.0, false);
        assert_eq!((at(&sharp, 40, 20), at(&sharp, 5, 5)), (255, 0));
        assert_eq!((at(&sharp, 22, 20), at(&sharp, 17, 20)), (255, 0));
        let hole = coverage(&depths, 0.0, true);
        assert_eq!((at(&hole, 40, 20), at(&hole, 5, 5)), (0, 255));
        // A 10 px soft edge is half opaque where the sharp edge was.
        let soft = coverage(&depths, 10.0, false);
        assert_eq!(at(&soft, 40, 20), 255);
        assert!((at(&soft, 20, 20) as i32 - 128).abs() < 16);
        assert!((1..255).contains(&at(&soft, 23, 20)));
        assert!((1..255).contains(&at(&soft, 17, 20)));
        assert_eq!(at(&soft, 12, 20), 0);
        // A rounded rectangle placed off-center.
        let depths = box_depths(Kind::Rect, 80, 40, [40.0, 0.0, 40.0, 40.0], 12.0);
        let half = coverage(&depths, 0.0, false);
        assert_eq!((at(&half, 60, 20), at(&half, 20, 20)), (255, 0));
        assert_eq!(at(&half, 41, 1), 0);
    }

    #[test]
    fn a_rectangle_is_opaque_everywhere_and_rounding_cuts_its_corners() {
        let plain = rasterize(Kind::Rect, 40.0, 20.0, 0.0, [255, 0, 0], [0.0; 2]);
        assert_eq!((plain.width, plain.height), (40, 20));
        assert!((0..20).all(|y| (0..40).all(|x| plain.alpha_at(x, y) == 255)));

        let rounded = rasterize(Kind::Rect, 40.0, 20.0, 8.0, [255, 0, 0], [0.0; 2]);
        assert_eq!(rounded.alpha_at(0, 0), 0);
        assert_eq!(rounded.alpha_at(20, 0), 255);
        assert_eq!(rounded.alpha_at(20, 10), 255);
    }

    #[test]
    fn a_shape_keeps_its_size_from_where_it_starts_in_its_sprite() {
        // 3 px wide from the second pixel of a sprite 4 wide: one clear
        // column, the shape's edges on whole pixels.
        let bar = rasterize(Kind::Rect, 3.0, 10.0, 0.0, [255, 0, 0], [1.0, 0.0]);
        assert_eq!((bar.width, bar.height), (4, 10));
        let row = |sprite: &Sprite| {
            (0..sprite.width)
                .map(|x| sprite.alpha_at(x, 5))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(&bar), [0, 255, 255, 255]);
        // From the first, the sprite has room for it all the same.
        assert_eq!((room(3.0, 0.0), room(2.0, 1.0), room(2.0, 0.0)), (4, 4, 2));
        // In the middle, it takes half of the pixels at both ends.
        assert_eq!(middle(3.0), 0.5);
        let centered = rasterize(Kind::Rect, 3.0, 10.0, 0.0, [255, 0, 0], [0.5, 0.0]);
        assert_eq!(row(&centered), [128, 255, 255, 128]);
        // A fraction of a pixel wide is that much of one.
        let hair = rasterize(Kind::Rect, 0.5, 10.0, 0.0, [255, 0, 0], [1.0, 0.0]);
        assert_eq!(row(&hair), [0, 128]);
        // Outlined, the same.
        let outlined = rasterize_outlined(
            Kind::Rect,
            5.0,
            10.0,
            0.0,
            [255, 0, 0],
            ([0, 0, 255], 1.0),
            [1.0, 0.0],
        );
        assert_eq!(row(&outlined), [0, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn a_line_thinner_than_two_pixels_keeps_its_color() {
        // Red bars 2 px and 1 px wide drawn on whole pixels of a blue
        // canvas: red luma where they are, and the chroma of the pixels
        // they share it with red as far as they cover them.
        let (red, blue) = (rgb_to_yuv709([255, 0, 0]), rgb_to_yuv709([0, 0, 255]));
        let mut planes = [
            vec![blue[0]; 32 * 8],
            vec![blue[1]; 16 * 4],
            vec![blue[2]; 16 * 4],
        ];
        // The 1 px bar from the second pixel of its sprite: at 21.
        for (width, start, x) in [(2.0, 0.0, 10.0), (1.0, 1.0, 20.0)] {
            let bar = rasterize(Kind::Rect, width, 4.0, 0.0, [255, 0, 0], [start, 0.0]);
            let rect = crate::cpu::Rect {
                x,
                y: 2.0,
                width: bar.width as f32,
                height: 4.0,
            };
            let [y, u, v] = &mut planes;
            let mut canvas = crate::cpu::Yuv420Mut {
                width: 32,
                height: 8,
                planes: [y, u, v],
                strides: [32, 16, 16],
            };
            crate::cpu::draw(&mut canvas, &bar.layer(), rect, 1.0);
        }
        let luma = |x: usize| planes[0][4 * 32 + x];
        let cr = |x: usize| planes[2][2 * 16 + x];
        assert_eq!(
            (luma(9), luma(10), luma(11), luma(12)),
            (blue[0], red[0], red[0], blue[0])
        );
        assert_eq!((cr(4), cr(5), cr(6)), (blue[2], red[2], blue[2]));
        assert_eq!((luma(20), luma(21), luma(22)), (blue[0], red[0], blue[0]));
        let halfway = (red[2] as i32 + blue[2] as i32) / 2;
        assert!((cr(10) as i32 - halfway).abs() <= 1, "{}", cr(10));
        assert_eq!((cr(9), cr(11)), (blue[2], blue[2]));
    }

    #[test]
    fn an_outline_is_drawn_inside_the_edge_in_its_own_color() {
        let line = rgb_to_yuv709([255, 0, 0]);
        let fill = rgb_to_yuv709([0, 0, 255]);
        for kind in [Kind::Rect, Kind::Ellipse] {
            let sprite = rasterize_outlined(
                kind,
                60.0,
                40.0,
                10.0,
                [0, 0, 255],
                ([255, 0, 0], 4.0),
                [0.0; 2],
            );
            assert_eq!(
                (sprite.width, sprite.height),
                (60, 40),
                "{kind:?} keeps its size"
            );
            let layer = sprite.layer();
            let luma = |x: u32, y: u32| layer.planes[0][(y * 60 + x) as usize];
            let red = |x: u32, y: u32| layer.planes[2][(y * 30 + x) as usize];
            // Two pixels in from the left middle is border; the center is fill.
            assert_eq!(
                (luma(2, 20), red(0, 10)),
                (line[0], line[2]),
                "{kind:?} border"
            );
            assert_eq!(
                (luma(30, 20), red(15, 10)),
                (fill[0], fill[2]),
                "{kind:?} fill"
            );
            assert_eq!(sprite.alpha_at(2, 20), 255);
            // Past the border's width it is fill again.
            assert_eq!(luma(6, 20), fill[0], "{kind:?}");
        }
        // The border follows a rounded corner: along the diagonal it starts
        // where the curve does, not at the bounding box.
        let rounded = rasterize_outlined(
            Kind::Rect,
            60.0,
            40.0,
            10.0,
            [0, 0, 255],
            ([255, 0, 0], 4.0),
            [0.0; 2],
        );
        assert_eq!(rounded.alpha_at(0, 0), 0);
        let luma = |x: u32, y: u32| rounded.layer().planes[0][(y * 60 + x) as usize];
        // The curve passes 10 - 10/√2 ≈ 2.9 px in along each axis.
        assert_eq!(luma(4, 4), line[0]);
        assert_eq!(luma(9, 9), fill[0]);
    }

    #[test]
    fn polygons_and_stars_have_their_corners_where_they_should() {
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
        // A square standing on a corner, from the top clockwise.
        let square = polygon(4, None);
        assert_eq!(square.len(), 4);
        for (got, want) in square
            .iter()
            .zip([[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]])
        {
            assert!(near(*got, want), "{got:?} {want:?}");
        }
        // A hexagon has corners at the top and the bottom, flat sides left and right.
        let hexagon = polygon(6, None);
        let half = 3f32.sqrt() / 2.0;
        assert!(near(hexagon[1], [half, -0.5]) && near(hexagon[3], [0.0, 1.0]));
        // A five-pointed star alternates its points and inner corners.
        let star = polygon(5, Some(0.4));
        assert_eq!(star.len(), 10);
        assert!(near(star[0], [0.0, -1.0]));
        let distance = |p: [f32; 2]| p[0].hypot(p[1]);
        assert!(
            star.iter()
                .step_by(2)
                .all(|p| (distance(*p) - 1.0).abs() < 1e-5)
        );
        assert!(
            star.iter()
                .skip(1)
                .step_by(2)
                .all(|p| (distance(*p) - 0.4).abs() < 1e-5)
        );
        // The inner corner between the first two points is straight below
        // the middle of them, 36 degrees round.
        let angle = (36f32 - 90.0).to_radians();
        assert!(near(star[1], [0.4 * angle.cos(), 0.4 * angle.sin()]));
    }

    /// The area a polygon of `corners` (in pixels) covers on a 100×100 picture.
    fn area(corners: &[[f32; 2]]) -> f32 {
        let depths = polygon_depths(100, 100, &[corners.to_vec()], false, 1.0);
        coverage(&depths, 0.0, false)
            .iter()
            .map(|a| *a as f32 / 255.0)
            .sum()
    }

    #[test]
    fn polygons_and_stars_cover_the_area_they_should() {
        let place = |corners: Vec<[f32; 2]>| -> Vec<[f32; 2]> {
            corners
                .iter()
                .map(|c| [50.0 + 40.0 * c[0], 50.0 + 40.0 * c[1]])
                .collect()
        };
        // A regular n-gon of circumradius r covers n/2 r² sin(2π/n).
        for sides in [3, 5, 6, 12] {
            let n = sides as f32;
            let expected = n / 2.0 * 1600.0 * (std::f32::consts::TAU / n).sin();
            let covered = area(&place(polygon(sides, None)));
            assert!(
                (covered - expected).abs() < expected * 0.01,
                "{sides}: {covered} {expected}"
            );
        }
        // A star is 2n triangles of sides R and r around an angle of π/n.
        let expected = 10.0 / 2.0 * 40.0 * 16.0 * (std::f32::consts::PI / 5.0).sin();
        let star = place(polygon(5, Some(0.4)));
        let covered = area(&star);
        assert!(
            (covered - expected).abs() < expected * 0.01,
            "{covered} {expected}"
        );
        // Inside, outside, and between two points.
        let depths = polygon_depths(100, 100, std::slice::from_ref(&star), false, 1.0);
        let alpha = coverage(&depths, 0.0, false);
        assert_eq!(alpha[50 * 100 + 50], 255);
        assert_eq!(alpha[16 * 100 + 50], 255, "near the top point");
        assert_eq!(
            alpha[15 * 100 + 30],
            0,
            "between the top point and the next"
        );
        // Rounding takes a little off every corner and stays inside.
        let round = rounded(&star, 4.0);
        assert!(round.len() > star.len());
        let smaller = area(&round);
        assert!(smaller < covered && smaller > covered * 0.9, "{smaller}");
        let square = place(polygon(4, None));
        let soft = area(&rounded(&square, 10.0));
        // Each of the 4 right-angle corners loses (1 - π/4) r².
        let expected = 3200.0 - 4.0 * (1.0 - std::f32::consts::FRAC_PI_4) * 100.0;
        assert!((soft - expected).abs() < 20.0, "{soft} {expected}");
    }

    #[test]
    fn a_gradient_fills_the_shape_and_its_border_keeps_its_color() {
        use crate::gradient::{Kind as Way, Stop};
        let stop = |at: f32, color: [u8; 3], opacity: f32| Stop { at, color, opacity };
        let across = Gradient {
            kind: Way::Linear { angle: 90.0 },
            stops: vec![stop(0.0, [255, 0, 0], 1.0), stop(1.0, [0, 0, 255], 1.0)],
        };
        let depths = box_depths(Kind::Rect, 80, 40, [0.0, 0.0, 80.0, 40.0], 0.0);
        let filled = gradient_sprite(80, 40, &depths, &across, Some(([0, 255, 0], 4.0)));
        let solid = sprite(80, 40, &depths, [0, 0, 0], Some(([0, 255, 0], 4.0)));
        let layer = filled.layer();
        let luma = |x: u32, y: u32| layer.planes[0][(y * 80 + x) as usize] as i32;
        let red = |x: u32, y: u32| layer.planes[2][(y * 40 + x) as usize] as i32;
        // Opaque like a shape in one color.
        assert!((0..40).all(|y| (0..80).all(|x| filled.alpha_at(x, y) == solid.alpha_at(x, y))));
        // Red on the left, blue on the right, the green border around.
        let (r, b, g) = (
            rgb_to_yuv709([255, 0, 0]),
            rgb_to_yuv709([0, 0, 255]),
            rgb_to_yuv709([0, 255, 0]),
        );
        assert!((luma(6, 20) - r[0] as i32).abs() <= 3, "{}", luma(6, 20));
        assert!((luma(73, 20) - b[0] as i32).abs() <= 3, "{}", luma(73, 20));
        assert!(red(3, 10) > red(36, 10));
        assert_eq!(luma(1, 20), g[0] as i32);
        // Fading to clear, the opacity follows the gradient.
        let fade = Gradient {
            kind: Way::Linear { angle: 180.0 },
            stops: vec![stop(0.0, [0; 3], 0.0), stop(1.0, [0; 3], 1.0)],
        };
        let scrim = gradient_sprite(80, 40, &depths, &fade, None);
        let column = |x: u32| {
            (0..40)
                .map(|y| scrim.alpha_at(x, y) as i32)
                .collect::<Vec<_>>()
        };
        let alpha = column(10);
        assert!(alpha[0] <= 4 && alpha[39] >= 251, "{alpha:?}");
        assert!((alpha[20] - 131).abs() <= 2, "{alpha:?}");
        assert!(
            alpha.windows(2).all(|pair| pair[1] + 1 >= pair[0]),
            "{alpha:?}"
        );
    }

    #[test]
    fn an_ellipse_fills_its_middle_and_leaves_the_corners_clear() {
        let disc = rasterize(Kind::Ellipse, 60.0, 30.0, 0.0, [0, 255, 0], [0.0; 2]);
        assert_eq!(disc.alpha_at(30, 15), 255);
        assert_eq!(disc.alpha_at(0, 0), 0);
        assert_eq!(disc.alpha_at(59, 29), 0);
        // About π/4 of the bounding box is covered.
        let covered: u32 = (0..30)
            .flat_map(|y| (0..60).map(move |x| (x, y)))
            .map(|(x, y)| disc.alpha_at(x, y) as u32)
            .sum();
        let share = covered as f32 / (255.0 * 60.0 * 30.0);
        assert!(
            (share - std::f32::consts::FRAC_PI_4).abs() < 0.02,
            "{share}"
        );
    }

    #[test]
    fn trim_open_and_trim_closed_slice_arc_length_and_wrap_seamlessly() {
        let line = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]];
        let half = trim_open(&line, 0.0, 0.5);
        assert_eq!(half, vec![[0.0, 0.0], [100.0, 0.0]]);
        let mid = trim_open(&line, 0.25, 0.75);
        assert_eq!(mid, vec![[50.0, 0.0], [100.0, 0.0], [100.0, 50.0]]);
        assert!(trim_open(&line, 0.5, 0.5).is_empty());

        // Closed square perimeter 400; [0, 0.25] shifted by 0.875 wraps across the seam into one continuous polyline.
        let sq = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let wrapped = trim_closed(&sq, 0.0, 0.25, 0.875);
        assert_eq!(wrapped.len(), 1);
        assert_eq!(wrapped[0], vec![[0.0, 50.0], [0.0, 0.0], [50.0, 0.0]]);
    }

    #[test]
    fn sprite_composed_renders_hollow_outline_when_fill_opacity_is_zero() {
        let depths = box_depths(Kind::Ellipse, 60, 60, [0.0, 0.0, 60.0, 60.0], 0.0);
        let border = 6.0;
        let contour = ellipse_contour([0.0, 0.0, 60.0, 60.0], border / 2.0);
        let strokes = trim_closed(&contour, 0.0, 0.5, 0.0);
        let sd = stroke_polylines_depths(60, 60, &strokes, border);
        let od: Vec<f32> = depths.iter().zip(&sd).map(|(&f, &s)| f.min(s)).collect();
        let ring = sprite_composed(
            60,
            60,
            &depths,
            [255, 255, 255],
            0.0,
            Some(([0, 255, 0], &od)),
        );
        // Center is hollow (alpha 0); right side (3 o'clock, inside 0..0.5) is opaque; left side (9 o'clock) is clear.
        assert_eq!(ring.alpha_at(30, 30), 0);
        assert_eq!(ring.alpha_at(57, 30), 255);
        assert_eq!(ring.alpha_at(3, 30), 0);
    }
}
