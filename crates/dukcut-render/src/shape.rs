//! Draws solid shapes (rectangles, ellipses, lines, arrows and filled
//! outlines) as picture layers with an alpha mask.

use crate::cpu::rgb_to_yuv709;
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
) -> Sprite {
    let even = |pixels: f32| (pixels.ceil().max(2.0) as u32).div_ceil(2) * 2;
    let (w, h) = (even(width), even(height));
    let radius = radius.clamp(0.0, w.min(h) as f32 / 2.0);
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
                w as f32,
                h as f32,
                radius,
                column as f32 + 0.5,
                row as f32 + 0.5,
            );
            alpha.push((share(inside) * 255.0).round() as u8);
            let filled = share(inside - outline.1);
            colors.push([0, 1, 2].map(|c| line[c] + (fill[c] - line[c]) * filled));
        }
    }
    Sprite::from_colors(w, h, &colors, alpha, line)
}

/// A `width`×`height` pixel shape in one R'G'B' color. `radius` rounds the
/// corners of a rectangle. Sizes are rounded up to even numbers.
pub fn rasterize(kind: Kind, width: f32, height: f32, radius: f32, color: [u8; 3]) -> Sprite {
    let even = |pixels: f32| (pixels.ceil().max(2.0) as u32).div_ceil(2) * 2;
    let (w, h) = (even(width), even(height));
    Sprite::solid(w, h, color, mask(kind, w, h, radius))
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
        let plain = rasterize(Kind::Rect, 40.0, 20.0, 0.0, [255, 0, 0]);
        assert_eq!((plain.width, plain.height), (40, 20));
        assert!((0..20).all(|y| (0..40).all(|x| plain.alpha_at(x, y) == 255)));

        let rounded = rasterize(Kind::Rect, 40.0, 20.0, 8.0, [255, 0, 0]);
        assert_eq!(rounded.alpha_at(0, 0), 0);
        assert_eq!(rounded.alpha_at(20, 0), 255);
        assert_eq!(rounded.alpha_at(20, 10), 255);
    }

    #[test]
    fn an_outline_is_drawn_inside_the_edge_in_its_own_color() {
        let line = rgb_to_yuv709([255, 0, 0]);
        let fill = rgb_to_yuv709([0, 0, 255]);
        for kind in [Kind::Rect, Kind::Ellipse] {
            let sprite =
                rasterize_outlined(kind, 60.0, 40.0, 10.0, [0, 0, 255], ([255, 0, 0], 4.0));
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
        );
        assert_eq!(rounded.alpha_at(0, 0), 0);
        let luma = |x: u32, y: u32| rounded.layer().planes[0][(y * 60 + x) as usize];
        // The curve passes 10 - 10/√2 ≈ 2.9 px in along each axis.
        assert_eq!(luma(4, 4), line[0]);
        assert_eq!(luma(9, 9), fill[0]);
    }

    #[test]
    fn an_ellipse_fills_its_middle_and_leaves_the_corners_clear() {
        let disc = rasterize(Kind::Ellipse, 60.0, 30.0, 0.0, [0, 255, 0]);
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
}
