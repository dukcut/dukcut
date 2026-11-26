//! Gradient fills: the color of each pixel of a box, and the ordered
//! dithering that keeps a slow gradient from showing bands in 8 bits.

use crate::text::Sprite;

/// Which way the colors go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Along a straight line in the direction `angle`, in degrees clockwise
    /// from up, as in CSS: 90 runs from left to right, 180 from top to
    /// bottom. The line is as long as it takes for the corners of the box
    /// to reach the first and the last stop.
    Linear { angle: f32 },
    /// Out from `center` (fractions of the box), reaching the last stop
    /// `radius` (a fraction of the box) away; the farthest corner when
    /// `None`. In a box that is not square the circle is an ellipse.
    Radial {
        center: [f32; 2],
        radius: Option<f32>,
    },
}

/// One color of a gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// Where it lies, from 0 to 1.
    pub at: f32,
    /// R'G'B'.
    pub color: [u8; 3],
    /// From 0 to 1.
    pub opacity: f32,
}

/// Two or more stops in order, and how they are laid over a box.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: Kind,
    pub stops: Vec<Stop>,
}

impl Gradient {
    /// Whether every stop is opaque.
    pub fn is_opaque(&self) -> bool {
        self.stops.iter().all(|stop| stop.opacity >= 1.0)
    }

    /// The R'G'B' color (0–255, not premultiplied) and opacity at `t`
    /// along the gradient. Colors are mixed in gamma-encoded R'G'B' with
    /// premultiplied opacity, as CSS does, so a stop fading to clear does
    /// not darken or tint the colors on the way.
    pub fn at(&self, t: f32) -> ([f32; 3], f32) {
        let color = |stop: &Stop| stop.color.map(f32::from);
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return ([0.0; 3], 0.0);
        };
        if t <= first.at {
            return (color(first), first.opacity);
        }
        if t >= last.at {
            return (color(last), last.opacity);
        }
        // The last stop at or before `t`, and the one after it.
        let next = self.stops.partition_point(|stop| stop.at <= t);
        let (from, to) = (&self.stops[next - 1], &self.stops[next]);
        let span = to.at - from.at;
        let u = if span > 0.0 {
            (t - from.at) / span
        } else {
            1.0
        };
        let opacity = from.opacity + (to.opacity - from.opacity) * u;
        let (a, b) = (color(from), color(to));
        let mixed = match opacity > 0.0 {
            true => [0, 1, 2].map(|c| {
                (a[c] * from.opacity + (b[c] * to.opacity - a[c] * from.opacity) * u) / opacity
            }),
            false => [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * u),
        };
        (mixed, opacity)
    }

    /// Where the middle of each pixel of a `width`×`height` box lies along
    /// the gradient, row by row.
    pub fn positions(&self, width: u32, height: u32) -> Vec<f32> {
        let (w, h) = (width as f32, height as f32);
        let pixel = |column: u32, row: u32| (column as f32 + 0.5, row as f32 + 0.5);
        let mut out = Vec::with_capacity((width * height) as usize);
        match self.kind {
            Kind::Linear { angle } => {
                let radians = angle.to_radians();
                let (dx, dy) = (radians.sin(), -radians.cos());
                // As in CSS: long enough that the corners reach both ends.
                let length = (w * dx).abs() + (h * dy).abs();
                for row in 0..height {
                    for column in 0..width {
                        let (x, y) = pixel(column, row);
                        out.push(((x - w / 2.0) * dx + (y - h / 2.0) * dy) / length + 0.5);
                    }
                }
            }
            Kind::Radial { center, radius } => {
                let radius = radius.unwrap_or_else(|| {
                    [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]
                        .iter()
                        .map(|corner: &[f32; 2]| {
                            (corner[0] - center[0]).hypot(corner[1] - center[1])
                        })
                        .fold(0.0, f32::max)
                });
                for row in 0..height {
                    for column in 0..width {
                        let (x, y) = pixel(column, row);
                        let distance = (x / w - center[0]).hypot(y / h - center[1]);
                        out.push(match radius > 0.0 {
                            true => distance / radius,
                            false => 1.0,
                        });
                    }
                }
            }
        }
        out
    }

    /// The R'G'B' color and opacity of each pixel of a `width`×`height`
    /// box, row by row.
    pub fn paint(&self, width: u32, height: u32) -> Vec<([f32; 3], f32)> {
        self.positions(width, height)
            .into_iter()
            .map(|t| self.at(t))
            .collect()
    }
}

/// An offset from -0.5 to 0.5 for the pixel at `(x, y)`, from an 8×8
/// Bayer matrix: added before rounding to 8 bits, it turns the steps of a
/// slow gradient into a fine, even pattern that averages to the exact
/// color. It depends only on the position, so every render of a picture
/// is the same.
pub fn dither(x: u32, y: u32) -> f32 {
    let (x, y) = (x & 7, y & 7);
    let z = x ^ y;
    // Bits interleaved from the lowest of x^y and y up: the classic
    // recursive Bayer order.
    let index = ((z & 1) << 5)
        | ((y & 1) << 4)
        | ((z & 2) << 2)
        | ((y & 2) << 1)
        | ((z & 4) >> 1)
        | ((y & 4) >> 2);
    (index as f32 + 0.5) / 64.0 - 0.5
}

/// BT.709 limited-range Y'CbCr of an R'G'B' color (0–255), unrounded: what
/// [`crate::cpu::rgb_to_yuv709`] gives before it rounds.
pub fn rgb_to_yuv709(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| c / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let cb = (b - y) / 1.8556;
    let cr = (r - y) / 1.5748;
    [16.0 + 219.0 * y, 128.0 + 224.0 * cb, 128.0 + 224.0 * cr]
}

/// The gradient over a whole `width`×`height` picture (both even), opaque:
/// stops that are not are drawn over black. For a background.
pub fn picture(gradient: &Gradient, width: u32, height: u32) -> Sprite {
    let colors: Vec<[f32; 3]> = gradient
        .paint(width, height)
        .into_iter()
        .map(|(color, opacity)| rgb_to_yuv709(color.map(|c| c * opacity)))
        .collect();
    let alpha = vec![255; colors.len()];
    Sprite::from_colors_dithered(width, height, &colors, alpha, [16.0, 128.0, 128.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two(kind: Kind, a: [u8; 3], b: [u8; 3]) -> Gradient {
        Gradient {
            kind,
            stops: vec![
                Stop {
                    at: 0.0,
                    color: a,
                    opacity: 1.0,
                },
                Stop {
                    at: 1.0,
                    color: b,
                    opacity: 1.0,
                },
            ],
        }
    }

    fn near(a: f32, b: f32, tolerance: f32) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn stops_mix_in_between_and_hold_beyond() {
        let gradient = Gradient {
            kind: Kind::Linear { angle: 90.0 },
            stops: vec![
                Stop {
                    at: 0.2,
                    color: [0, 0, 0],
                    opacity: 1.0,
                },
                Stop {
                    at: 0.6,
                    color: [200, 100, 0],
                    opacity: 1.0,
                },
                Stop {
                    at: 0.6,
                    color: [0, 0, 255],
                    opacity: 1.0,
                },
                Stop {
                    at: 1.0,
                    color: [0, 0, 55],
                    opacity: 0.0,
                },
            ],
        };
        assert_eq!(gradient.at(0.0), ([0.0; 3], 1.0));
        let (color, opacity) = gradient.at(0.4);
        assert!(near(color[0], 100.0, 1e-3) && near(color[1], 50.0, 1e-3) && opacity == 1.0);
        // Two stops at one place make a hard edge: the later one wins from there.
        assert_eq!(gradient.at(0.6).0, [0.0, 0.0, 255.0]);
        // Fading to clear keeps the color of the opaque stop: premultiplied.
        let (color, opacity) = gradient.at(0.8);
        assert!(near(opacity, 0.5, 1e-6));
        assert!(near(color[2], 255.0, 1e-3), "{color:?}");
        assert_eq!(gradient.at(1.5).1, 0.0);
        assert!(!gradient.is_opaque());
    }

    #[test]
    fn a_linear_gradient_goes_the_way_its_angle_says() {
        let (black, white) = ([0; 3], [255; 3]);
        let red = |gradient: &Gradient, x: u32, y: u32, w: u32| {
            gradient.paint(w, 50)[(y * w + x) as usize].0[0]
        };
        // 90: left to right.
        let g = two(Kind::Linear { angle: 90.0 }, black, white);
        assert!(red(&g, 0, 25, 100) < 2.0 && red(&g, 99, 25, 100) > 253.0);
        assert!(near(red(&g, 49, 0, 100), 127.5, 1.5));
        // 180 (the CSS default): top to bottom; 0: bottom to top; 270: right to left.
        let g = two(Kind::Linear { angle: 180.0 }, black, white);
        assert!(red(&g, 50, 0, 100) < 3.0 && red(&g, 50, 49, 100) > 252.0);
        let g = two(Kind::Linear { angle: 0.0 }, black, white);
        assert!(red(&g, 50, 0, 100) > 252.0 && red(&g, 50, 49, 100) < 3.0);
        let g = two(Kind::Linear { angle: 270.0 }, black, white);
        assert!(red(&g, 0, 25, 100) > 253.0 && red(&g, 99, 25, 100) < 2.0);
        // 45 in a square: the corners are the ends, the other diagonal the middle.
        let g = two(Kind::Linear { angle: 45.0 }, black, white);
        let at = |x: u32, y: u32| g.paint(50, 50)[(y * 50 + x) as usize].0[0];
        assert!(at(0, 49) < 3.0 && at(49, 0) > 252.0);
        assert!(near(at(0, 0), 127.5, 3.0) && near(at(49, 49), 127.5, 3.0));
        // In a wide box, CSS's length: the corners still reach the ends.
        let t = g.positions(200, 50);
        assert!(near(t[49 * 200], 0.0, 0.01) && near(t[199], 1.0, 0.01));
    }

    #[test]
    fn a_radial_gradient_goes_out_from_its_center() {
        let g = two(
            Kind::Radial {
                center: [0.5, 0.5],
                radius: Some(0.5),
            },
            [255; 3],
            [0; 3],
        );
        let t = g.positions(100, 100);
        assert!(near(t[50 * 100 + 50], 0.0, 0.02));
        // Halfway to the side, and at the side.
        assert!(near(t[50 * 100 + 75], 0.5, 0.02));
        assert!(near(t[50 * 100 + 99], 1.0, 0.02));
        // The same in every direction.
        assert!(near(t[75 * 100 + 50], t[50 * 100 + 75], 1e-6));
        // By default the farthest corner is the end.
        let corner = Gradient {
            kind: Kind::Radial {
                center: [0.25, 0.5],
                radius: None,
            },
            ..g
        };
        let t = corner.positions(100, 100);
        assert!(near(t[99], 1.0, 0.02) && near(t[25 + 50 * 100], 0.0, 0.02));
        assert!(near(t[0], 0.552 / 0.901, 0.02));
    }

    #[test]
    fn dithering_is_an_even_spread_fixed_by_position() {
        let mut seen: Vec<f32> = (0..8)
            .flat_map(|y| (0..8).map(move |x| dither(x, y)))
            .collect();
        assert_eq!(dither(3, 5), dither(11, 13));
        seen.sort_by(f32::total_cmp);
        for (index, value) in seen.iter().enumerate() {
            assert!(near(*value, (index as f32 + 0.5) / 64.0 - 0.5, 1e-6));
        }
        // Every 2×2 block averages close to the middle: no coarse pattern.
        for (x, y) in [(0, 0), (2, 4), (6, 6)] {
            let block = dither(x, y) + dither(x + 1, y) + dither(x, y + 1) + dither(x + 1, y + 1);
            assert!(block.abs() / 4.0 < 0.2, "{x} {y} {block}");
        }
        // The same gradient makes the same pixels every time.
        let g = two(Kind::Linear { angle: 90.0 }, [40; 3], [60; 3]);
        let (a, b) = (picture(&g, 256, 16), picture(&g, 256, 16));
        assert_eq!(a.layer().planes, b.layer().planes);
    }

    #[test]
    fn a_slow_gradient_has_no_bands() {
        // From luma 60 to 70 over 1000 pixels: 10 steps, each 100 pixels
        // wide when rounded, a band anyone can see.
        let gray = |luma: f32| ((luma - 16.0) / 219.0 * 255.0).round() as u8;
        let g = two(
            Kind::Linear { angle: 90.0 },
            [gray(60.0); 3],
            [gray(70.0); 3],
        );
        let (width, height) = (1000, 16);
        let sprite = picture(&g, width, height);
        let luma = sprite.layer().planes[0];
        let ideal: Vec<f32> = g
            .paint(width, height)
            .iter()
            .map(|(color, _)| rgb_to_yuv709(*color)[0])
            .collect();
        // Every 8×8 block averages to the exact color within a small
        // fraction of a step, so from one block to the next the picture
        // gets lighter: nowhere is there a flat band.
        let mut means = Vec::new();
        for bx in 0..width / 8 {
            for by in 0..height / 8 {
                let (mut got, mut want) = (0.0, 0.0);
                for y in by * 8..by * 8 + 8 {
                    for x in bx * 8..bx * 8 + 8 {
                        let at = (y * width + x) as usize;
                        got += luma[at] as f32;
                        want += ideal[at];
                    }
                }
                assert!((got - want).abs() / 64.0 < 0.1, "block {bx}: {got} {want}");
                if by == 0 {
                    means.push(got / 64.0);
                }
            }
        }
        assert!(means.windows(2).all(|pair| pair[1] > pair[0]), "{means:?}");
        // Rounded without dithering, the same gradient is bands about 100
        // pixels wide.
        let (mut plain, mut run) = (1, 1);
        for pair in ideal[..width as usize].windows(2) {
            run = if pair[0].round() == pair[1].round() {
                run + 1
            } else {
                1
            };
            plain = plain.max(run);
        }
        assert!(plain >= 90, "{plain}");
    }
}
