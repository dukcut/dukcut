//! Draws solid rectangles and ellipses as picture layers with an alpha mask.

use crate::text::Sprite;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rect,
    Ellipse,
}

/// How much of the pixel at `(x, y)` lies inside the shape, from 0 to 1.
///
/// The edge is one pixel wide, which is enough to look smooth.
fn coverage(kind: Kind, width: f32, height: f32, radius: f32, x: f32, y: f32) -> f32 {
    // Distance from the center, folded into the first quadrant.
    let (px, py) = ((x - width / 2.0).abs(), (y - height / 2.0).abs());
    let (hw, hh) = (width / 2.0, height / 2.0);
    let inside = match kind {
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
    };
    (inside + 0.5).clamp(0.0, 1.0)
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
            let share = coverage(
                kind,
                width as f32,
                height as f32,
                radius,
                column as f32 + 0.5,
                row as f32 + 0.5,
            );
            (share * 255.0).round() as u8
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
