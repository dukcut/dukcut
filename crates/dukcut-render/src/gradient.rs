//! Gradient fills: the color of each pixel of a box, and the ordered
//! dithering that keeps a slow gradient from showing bands in 8 bits.

use rayon::prelude::*;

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
        let along = self.along(width, height);
        let mut out = vec![0.0; (width * height) as usize];
        for (row, out) in out.chunks_mut(width.max(1) as usize).enumerate() {
            along.row(row as u32, out);
        }
        out
    }

    /// How to find where a pixel of a `width`×`height` box lies.
    fn along(&self, width: u32, height: u32) -> Along {
        let (w, h) = (width as f32, height as f32);
        match self.kind {
            Kind::Linear { angle } => {
                let radians = angle.to_radians();
                let (dx, dy) = (radians.sin(), -radians.cos());
                // As in CSS: long enough that the corners reach both ends.
                let length = (w * dx).abs() + (h * dy).abs();
                Along::Linear {
                    w,
                    h,
                    dx,
                    dy,
                    length,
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
                Along::Radial {
                    w,
                    h,
                    center,
                    radius,
                }
            }
        }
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

/// Where the pixels of one box lie along a gradient.
enum Along {
    Linear {
        w: f32,
        h: f32,
        dx: f32,
        dy: f32,
        length: f32,
    },
    Radial {
        w: f32,
        h: f32,
        center: [f32; 2],
        radius: f32,
    },
}

impl Along {
    /// Where the middle of each pixel of `row` lies, into `out`, one value
    /// per column. What depends on the row alone is worked out once.
    fn row(&self, row: u32, out: &mut [f32]) {
        let y = row as f32 + 0.5;
        let columns = out.iter_mut().enumerate().map(|(x, t)| (x as f32 + 0.5, t));
        match *self {
            Along::Linear {
                w,
                h,
                dx,
                dy,
                length,
            } => {
                let down = (y - h / 2.0) * dy;
                for (x, t) in columns {
                    *t = ((x - w / 2.0) * dx + down) / length + 0.5;
                }
            }
            Along::Radial {
                w,
                h,
                center,
                radius,
            } => {
                let down = y / h - center[1];
                for (x, t) in columns {
                    let distance = (x / w - center[0]).hypot(down);
                    *t = match radius > 0.0 {
                        true => distance / radius,
                        false => 1.0,
                    };
                }
            }
        }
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

/// How far a color worked out by [`Spans::near`] may be from the one
/// [`Spans::exact`] gives, in 8-bit levels: many times the rounding errors
/// of either, which stay below a thousandth of a level.
const SLACK: f32 = 1.0 / 256.0;

/// A gradient drawn opaque over black, worked out once for a whole
/// picture. Over black a color is premultiplied, and in premultiplied
/// R'G'B' it goes in a straight line from one stop to the next, as does its
/// Y'CbCr: a table with one line for each span between two stops gives the
/// color anywhere along the gradient.
struct Spans<'g> {
    gradient: &'g Gradient,
    /// Where the first stop and the last lie, and the colors before the
    /// one and after the other, exactly.
    bounds: [f32; 2],
    ends: [[f32; 3]; 2],
    /// For each stop but the last: where its span starts and ends, the
    /// color at its start and how much it changes per unit along.
    lines: Vec<([f32; 2], [f32; 3], [f32; 3])>,
}

impl<'g> Spans<'g> {
    fn of(gradient: &'g Gradient) -> Self {
        let over_black =
            |stop: &Stop| rgb_to_yuv709(stop.color.map(|c| f32::from(c) * stop.opacity));
        let stops = &gradient.stops;
        let black = rgb_to_yuv709([0.0; 3]);
        Spans {
            gradient,
            bounds: [stops.first(), stops.last()].map(|stop| stop.map_or(f32::INFINITY, |s| s.at)),
            ends: [stops.first(), stops.last()].map(|stop| stop.map_or(black, over_black)),
            lines: (stops.windows(2))
                .map(|pair| {
                    let (from, to) = (over_black(&pair[0]), over_black(&pair[1]));
                    let span = pair[1].at - pair[0].at;
                    let slope = [0, 1, 2].map(|c| (to[c] - from[c]) / span);
                    ([pair[0].at, pair[1].at], from, slope)
                })
                .collect(),
        }
    }

    /// The Y'CbCr color at `t`, within [`SLACK`] of [`Self::exact`].
    /// `span` is the one the last `t` was in: from one pixel of a row to
    /// the next, `t` seldom passes a stop, and the stops need no search.
    #[inline]
    fn near(&self, t: f32, span: &mut usize) -> [f32; 3] {
        if t <= self.bounds[0] {
            return self.ends[0];
        }
        if t >= self.bounds[1] {
            return self.ends[1];
        }
        let [from, to] = self.lines[*span].0;
        if !(from <= t && t < to) {
            *span = self.gradient.stops.partition_point(|stop| stop.at <= t) - 1;
        }
        let ([from, _], start, slope) = &self.lines[*span];
        let along = t - from;
        [0, 1, 2].map(|c| start[c] + slope[c] * along)
    }

    /// The Y'CbCr color at `t` as [`Gradient::at`] gives it.
    fn exact(&self, t: f32) -> [f32; 3] {
        let (rgb, opacity) = self.gradient.at(t);
        rgb_to_yuv709(rgb.map(|c| c * opacity))
    }
}

/// `value` rounded to 8 bits as `round()` and `clamp(0.0, 255.0)` round
/// it, when it may be off by up to [`SLACK`]: `None` when it lies that
/// close to halfway between two levels, and only the exact value can tell.
#[inline]
fn level(value: f32) -> Option<u8> {
    let up = value + 0.5;
    let whole = up as i32;
    let off = up - whole as f32;
    (SLACK..=1.0 - SLACK)
        .contains(&off)
        .then_some(whole.clamp(0, 255) as u8)
}

/// `value` rounded to 8 bits exactly as before there were [`Spans`].
fn exact_level(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// Two rows of luma and the row of each chroma plane they share.
type Rows<'a> = (&'a mut [u8], (&'a mut [u8], &'a mut [u8]));

/// The gradient over a whole `width`×`height` picture (both even), opaque:
/// stops that are not are drawn over black. For a background, drawn again
/// on every frame where it moves: two rows at a time, straight into the
/// planes, the pairs side by side on a large picture. Each pixel is the
/// one [`Sprite::from_colors_dithered`] would make from [`Gradient::paint`],
/// so the picture is the same either way, but its color comes from
/// [`Spans`]: only where that one is too close to halfway between two
/// levels to round it surely is the color worked out the slow way.
pub fn picture(gradient: &Gradient, width: u32, height: u32) -> Sprite {
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w / 2, h / 2);
    let along = gradient.along(width, height);
    let spans = Spans::of(gradient);
    let mut luma = vec![0u8; w * h];
    let (mut cb, mut cr) = (vec![0u8; cw * ch], vec![0u8; cw * ch]);
    let pair = |(places, colors): &mut (Vec<f32>, Vec<[f32; 3]>),
                (pair, (lumas, (cbs, crs))): (usize, Rows<'_>)| {
        for (half, (places, colors)) in places.chunks_mut(w).zip(colors.chunks_mut(w)).enumerate() {
            along.row((2 * pair + half) as u32, places);
            let mut span = 0;
            for (color, &t) in colors.iter_mut().zip(places.iter()) {
                *color = spans.near(t, &mut span);
            }
        }
        for (half, lumas) in lumas.chunks_mut(w).enumerate() {
            let row = (2 * pair + half) as u32;
            let offsets: [f32; 8] = std::array::from_fn(|x| dither(x as u32, row));
            for (x, luma) in lumas.iter_mut().enumerate() {
                let (at, offset) = (half * w + x, offsets[x % 8]);
                *luma = level(colors[at][0] + offset)
                    .unwrap_or_else(|| exact_level(spans.exact(places[at])[0] + offset));
            }
        }
        let offsets: [f32; 8] = std::array::from_fn(|c| dither(pair as u32, c as u32));
        for (c, (cb, cr)) in cbs.iter_mut().zip(crs.iter_mut()).enumerate() {
            let block = [2 * c, 2 * c + 1, w + 2 * c, w + 2 * c + 1];
            // As the sprite mixes a block of pixels all fully opaque.
            let mean = |four: [[f32; 3]; 4], channel: usize| {
                let sum: f32 = four.iter().map(|color| color[channel] * 255.0).sum();
                sum / 1020.0 + offsets[c % 8]
            };
            let near = block.map(|at| colors[at]);
            (*cb, *cr) = match (level(mean(near, 1)), level(mean(near, 2))) {
                (Some(cb), Some(cr)) => (cb, cr),
                _ => {
                    let exact = block.map(|at| spans.exact(places[at]));
                    (exact_level(mean(exact, 1)), exact_level(mean(exact, 2)))
                }
            };
        }
    };
    let scratch = || (vec![0f32; 2 * w], vec![[0f32; 3]; 2 * w]);
    let rows = luma
        .chunks_mut(2 * w)
        .zip(cb.chunks_mut(cw.max(1)).zip(cr.chunks_mut(cw.max(1))));
    match w * h < 1 << 15 || cw == 0 {
        true => {
            let mut buf = scratch();
            rows.take(ch)
                .enumerate()
                .for_each(|row| pair(&mut buf, row));
        }
        false => luma
            .par_chunks_mut(2 * w)
            .zip(cb.par_chunks_mut(cw).zip(cr.par_chunks_mut(cw)))
            .take(ch)
            .enumerate()
            .for_each_init(scratch, pair),
    }
    Sprite::from_planes(width, height, [luma, cb, cr], vec![255; w * h])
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

    /// How a background was drawn before it was drawn row by row: the
    /// exact color of each pixel, dithered by the sprite.
    fn slow(g: &Gradient, width: u32, height: u32) -> Sprite {
        let colors: Vec<[f32; 3]> = g
            .paint(width, height)
            .into_iter()
            .map(|(color, opacity)| rgb_to_yuv709(color.map(|c| c * opacity)))
            .collect();
        let alpha = vec![255; colors.len()];
        Sprite::from_colors_dithered(width, height, &colors, alpha, [16.0, 128.0, 128.0])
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
    fn a_picture_is_the_sprite_its_paint_makes() {
        let stop = |at: f32, color: [u8; 3], opacity: f32| Stop { at, color, opacity };
        let stops = vec![
            stop(0.1, [250, 20, 90], 1.0),
            stop(0.4, [30, 200, 60], 0.3),
            stop(0.4, [0, 0, 255], 1.0),
            stop(0.9, [255, 255, 255], 0.0),
        ];
        for (kind, width, height) in [
            (Kind::Linear { angle: 33.0 }, 320, 180),
            (Kind::Linear { angle: 180.0 }, 6, 2),
            (
                Kind::Radial {
                    center: [0.3, 0.6],
                    radius: None,
                },
                258,
                144,
            ),
            (
                Kind::Radial {
                    center: [0.5, 0.5],
                    radius: Some(0.0),
                },
                8,
                4,
            ),
        ] {
            let g = Gradient {
                kind,
                stops: stops.clone(),
            };
            let (fast, slow) = (picture(&g, width, height), slow(&g, width, height));
            assert_eq!(fast.layer().planes, slow.layer().planes, "{kind:?}");
            assert_eq!(fast.layer().alpha, slow.layer().alpha);
        }
    }

    #[test]
    fn the_table_of_spans_draws_the_exact_colors() {
        let stop = |at: f32, color: [u8; 3], opacity: f32| Stop { at, color, opacity };
        let many = vec![
            stop(0.0, [15, 16, 41], 1.0),
            stop(0.25, [255, 61, 127], 0.4),
            // A hard edge, then a span a hundredth of a pixel wide.
            stop(0.25, [0, 200, 90], 1.0),
            stop(0.5, [255, 255, 0], 1.0),
            stop(0.5001, [20, 40, 250], 1.0),
            stop(0.8, [255, 255, 255], 0.0),
            stop(1.0, [12, 59, 94], 0.7),
        ];
        let from_clear = vec![stop(0.2, [255; 3], 0.0), stop(0.9, [12, 59, 94], 1.0)];
        // A level the table's color rounds to is the exact one's, and it
        // leaves the exact color to decide only close to halfway.
        for step in 0..100_000 {
            let value = step as f32 * 0.00271 - 5.0;
            match level(value) {
                Some(got) => assert_eq!(got, exact_level(value), "{value}"),
                None => {
                    assert!(value < 0.5 || (value + 0.5 - (value + 0.5).round()).abs() <= SLACK)
                }
            }
        }
        for stops in [many, from_clear] {
            let linear = Gradient {
                kind: Kind::Linear { angle: 135.0 },
                stops,
            };
            let radial = Gradient {
                kind: Kind::Radial {
                    center: [0.3, 0.6],
                    radius: Some(0.6),
                },
                ..linear.clone()
            };
            // Along the gradient and past its ends, in order and in leaps,
            // the table is far closer to the exact color than it needs to be.
            let spans = Spans::of(&linear);
            let mut span = 0;
            for step in (0..=7000).chain((0..=7000).map(|step| step * 4919 % 7001)) {
                let t = step as f32 / 5000.0 - 0.2;
                let (got, exact) = (spans.near(t, &mut span), spans.exact(t));
                for c in 0..3 {
                    assert!(
                        near(got[c], exact[c], SLACK / 8.0),
                        "{t}: {got:?} {exact:?}"
                    );
                }
            }
            // Every pixel is the one the exact color makes.
            for g in [&linear, &radial] {
                let (fast, slow) = (picture(g, 320, 180), slow(g, 320, 180));
                assert_eq!(fast.layer().planes, slow.layer().planes, "{:?}", g.kind);
            }
        }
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
