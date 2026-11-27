//! Several moments of one frame drawn and averaged, as a camera's open
//! shutter averages what moves in front of it: motion blur of what a
//! compositor moves.

use rayon::prelude::*;

use super::Yuv420Mut;
use crate::look::Picture;

/// Pictures of a layer at several moments of one frame's exposure, each
/// drawn by itself, and their average: the layer as a shutter open over
/// all those moments shows it.
///
/// Each moment is drawn on canvases [`Exposure::moment`] gives: one that
/// starts at 0 in every plane, so that what is drawn there is its color
/// already weighted by how much of each pixel it covers, and one where the
/// same shape is drawn in white, which is how much it covers. Their sums
/// over the moments make, with [`Exposure::finish`], a picture with
/// transparency: where a moving thing passed over a pixel for some of the
/// moments, it covers it that share of the time, in its own color. A
/// moment that draws nothing counts too, as a moment where nothing was
/// there.
#[derive(Default)]
pub struct Exposure {
    width: u32,
    height: u32,
    /// Moments added so far.
    count: u32,
    /// Whether the canvases hold a moment not added yet.
    pending: bool,
    /// Σ colors as drawn over 0, by plane.
    sums: [Vec<u32>; 3],
    /// Σ coverage, at luma and at chroma resolution.
    covers: [Vec<u32>; 2],
    /// The moment being drawn, and what it covers.
    picture: [Vec<u8>; 3],
    cover: [Vec<u8>; 3],
}

/// Rows of a plane added in one go.
const ROWS: usize = 16;

impl Exposure {
    /// The most moments one exposure may average.
    pub const MOST: u32 = 1024;

    /// Begins an exposure of a `width`×`height` canvas.
    pub fn start(&mut self, width: u32, height: u32) {
        (self.width, self.height, self.count, self.pending) = (width, height, 0, false);
        let sizes = self.sizes();
        for p in 0..3 {
            let len = sizes[p].0 * sizes[p].1;
            self.sums[p].clear();
            self.sums[p].resize(len, 0);
            self.picture[p].clear();
            self.picture[p].resize(len, 0);
            self.cover[p].clear();
            self.cover[p].resize(len, 0);
            if p < 2 {
                self.covers[p].clear();
                self.covers[p].resize(len, 0);
            }
        }
    }

    /// Unpadded plane sizes of the canvas.
    fn sizes(&self) -> [(usize, usize); 3] {
        let (w, h) = (self.width as usize, self.height as usize);
        let chroma = (w.div_ceil(2), h.div_ceil(2));
        [(w, h), chroma, chroma]
    }

    /// Adds the moment the canvases hold, if any, and clears them.
    fn fold(&mut self) {
        if !self.pending {
            return;
        }
        self.pending = false;
        assert!(self.count < Self::MOST, "too many moments");
        self.count += 1;
        let sizes = self.sizes();
        for p in 0..3 {
            let width = sizes[p].0.max(1);
            let chunk = width * ROWS;
            let covers = &mut self.covers[p.min(1)];
            let (sums, picture, cover) =
                (&mut self.sums[p], &mut self.picture[p], &mut self.cover[p]);
            // Both chroma planes are covered alike: their coverage is added once.
            let with_cover = p < 2;
            sums.par_chunks_mut(chunk)
                .zip(picture.par_chunks_mut(chunk))
                .zip(cover.par_chunks_mut(chunk))
                .zip(covers.par_chunks_mut(chunk))
                .for_each(|(((sums, picture), cover), covers)| {
                    for (sum, value) in sums.iter_mut().zip(picture.iter_mut()) {
                        *sum += *value as u32;
                        *value = 0;
                    }
                    if with_cover {
                        for (sum, value) in covers.iter_mut().zip(cover.iter()) {
                            *sum += *value as u32;
                        }
                    }
                    cover.fill(0);
                });
        }
    }

    /// The canvases to draw the next moment on, cleared: its picture, over
    /// 0, and what it covers, white over black. The moment is added to the
    /// exposure when the next one is asked for, or at [`Exposure::finish`].
    pub fn moment(&mut self) -> (Yuv420Mut<'_>, Yuv420Mut<'_>) {
        self.fold();
        self.pending = true;
        let (width, height) = (self.width, self.height);
        let strides = [width, width.div_ceil(2), width.div_ceil(2)];
        let [y, u, v] = &mut self.picture;
        let picture = Yuv420Mut {
            width,
            height,
            planes: [y, u, v],
            strides,
        };
        let [y, u, v] = &mut self.cover;
        let cover = Yuv420Mut {
            width,
            height,
            planes: [y, u, v],
            strides,
        };
        (picture, cover)
    }

    /// How many moments the exposure holds, the one being drawn included.
    pub fn moments(&self) -> u32 {
        self.count + self.pending as u32
    }

    /// The average of the moments into `out`, with its transparency: each
    /// value the sum of the colors drawn divided by the sum of what they
    /// cover, rounded to nearest, and each pixel's opacity the mean of its
    /// coverage. Where nothing was drawn it is transparent black. A single
    /// moment of an opaque picture comes out as drawn.
    pub fn finish(&mut self, out: &mut Picture) {
        self.fold();
        let count = self.count.max(1);
        let sizes = self.sizes();
        (out.width, out.height) = (self.width, self.height);
        for (p, plane) in out.planes.iter_mut().enumerate() {
            let len = sizes[p].0 * sizes[p].1;
            let empty = if p == 0 { 16 } else { 128 };
            let covers = &self.covers[p.min(1)];
            plane.clear();
            plane.resize(len, 0);
            plane
                .par_chunks_mut(sizes[p].0.max(1) * ROWS)
                .zip(self.sums[p].par_chunks(sizes[p].0.max(1) * ROWS))
                .zip(covers.par_chunks(sizes[p].0.max(1) * ROWS))
                .for_each(|((plane, sums), covers)| {
                    for ((value, &sum), &cover) in plane.iter_mut().zip(sums).zip(covers) {
                        *value = match cover {
                            0 => empty,
                            // At most 255 × 255 × MOST.
                            by => ((sum * 255 + by / 2) / by).min(255) as u8,
                        };
                    }
                });
        }
        let mut alpha = out.alpha.take().unwrap_or_default();
        alpha.clear();
        alpha.extend(
            self.covers[0]
                .iter()
                .map(|&cover| ((cover + count / 2) / count).min(255) as u8),
        );
        out.alpha = Some(alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Yuv420;
    use crate::cpu::{Rect, draw, draw_rotated};

    const W: u32 = 96;
    const H: u32 = 64;

    /// A `width`×`height` picture of one color, opaque.
    fn solid(width: u32, height: u32, color: [u8; 3]) -> Picture {
        let (cw, ch) = (width.div_ceil(2) as usize, height.div_ceil(2) as usize);
        Picture {
            width,
            height,
            planes: [
                vec![color[0]; (width * height) as usize],
                vec![color[1]; cw * ch],
                vec![color[2]; cw * ch],
            ],
            alpha: None,
        }
    }

    fn canvas(picture: &mut Picture) -> Yuv420Mut<'_> {
        let width = picture.width;
        let [y, u, v] = &mut picture.planes;
        Yuv420Mut {
            width,
            height: picture.height,
            planes: [y, u, v],
            strides: [width, width.div_ceil(2), width.div_ceil(2)],
        }
    }

    /// The exposure of `layer` drawn at each of `rects` (turned by its
    /// angle), each with its white outline for what it covers.
    fn expose(layer: &Yuv420<'_>, rects: &[(Rect, f32)]) -> Picture {
        let white = solid(layer.width, layer.height, [255; 3]);
        let outline = Yuv420 {
            alpha: layer.alpha,
            ..white.layer()
        };
        let mut exposure = Exposure::default();
        exposure.start(W, H);
        for &(rect, angle) in rects {
            let (mut picture, mut cover) = exposure.moment();
            match angle == 0.0 {
                true => {
                    draw(&mut picture, layer, rect, 1.0);
                    draw(&mut cover, &outline, rect, 1.0);
                }
                false => {
                    draw_rotated(&mut picture, layer, rect, angle, 1.0);
                    draw_rotated(&mut cover, &outline, rect, angle, 1.0);
                }
            }
        }
        let mut out = Picture::default();
        exposure.finish(&mut out);
        out
    }

    /// `layer` over a canvas of `under`.
    fn over(under: [u8; 3], layer: &Picture) -> Picture {
        let mut out = solid(W, H, under);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width: W as f32,
            height: H as f32,
        };
        draw(&mut canvas(&mut out), &layer.layer(), whole, 1.0);
        out
    }

    fn luma(picture: &Picture, x: u32, y: u32) -> u8 {
        picture.planes[0][(y * W + x) as usize]
    }

    /// `count` moments spread evenly over a move of `distance` pixels
    /// across, centred on `x`: the middle of each one's share.
    fn moving(x: f32, distance: f32, count: usize, side: f32) -> Vec<(Rect, f32)> {
        (0..count)
            .map(|i| {
                let at = x + distance * ((i as f32 + 0.5) / count as f32 - 0.5);
                (
                    Rect {
                        x: at,
                        y: 20.0,
                        width: side,
                        height: side,
                    },
                    0.0,
                )
            })
            .collect()
    }

    #[test]
    fn a_square_moving_across_streaks_by_the_distance_with_ramps_and_its_light() {
        let square = solid(20, 20, [235, 128, 128]);
        // 16 pixels in 16 moments, one pixel apart, centred on x = 30.
        let streak = over(
            [16, 128, 128],
            &expose(&square.layer(), &moving(30.0, 16.0, 16, 20.0)),
        );
        let row: Vec<u8> = (0..W).map(|x| luma(&streak, x, 30)).collect();
        let lit: Vec<u32> = (0..W).filter(|&x| row[x as usize] > 16).collect();
        // From 30 - 8 to 30 + 20 + 8: 20 + 16 pixels, give or take the
        // half pixel each copy's edge is rounded to.
        let (first, last) = (lit[0], *lit.last().unwrap());
        assert!(
            (21..=23).contains(&first) && (56..=58).contains(&last),
            "{first}..{last}: {row:?}"
        );
        // Whole only where every moment covers it: 20 - 16 pixels.
        let whole = (0..W).filter(|&x| row[x as usize] == 235).count();
        assert!((3..=5).contains(&whole), "{whole}: {row:?}");
        // Linear ramps: about a sixteenth more each pixel, both ways.
        let step = 219.0 / 16.0;
        for x in first + 1..first + 15 {
            let rise = row[x as usize + 1] as f32 - row[x as usize] as f32;
            assert!((rise - step).abs() <= 2.5, "rise {rise} at {x}: {row:?}");
        }
        // The same light as the square standing still.
        let light: u32 = row.iter().map(|&v| v as u32 - 16).sum();
        assert!((light as i64 - 20 * 219).abs() <= 20 * 219 / 100, "{light}");
    }

    #[test]
    fn one_moment_of_an_opaque_picture_is_that_picture() {
        let picture = solid(W, H, [90, 100, 200]);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width: W as f32,
            height: H as f32,
        };
        let once = expose(&picture.layer(), &[(whole, 0.0)]);
        assert_eq!(once.planes, picture.planes);
        assert!(once.alpha.unwrap().iter().all(|&a| a == 255));
        // The same moment twice is the same picture again.
        let twice = expose(&picture.layer(), &[(whole, 0.0), (whole, 0.0)]);
        assert_eq!(twice.planes, picture.planes);
    }

    #[test]
    fn a_moving_sprite_covers_a_background_for_the_share_of_the_time_it_is_over_it() {
        // Half transparent sprite pixels and opaque ones, over gray.
        let mut sprite = solid(20, 20, [200, 60, 180]);
        sprite.alpha = Some(vec![255; 400]);
        let streak = expose(&sprite.layer(), &moving(30.0, 16.0, 16, 20.0));
        let alpha = streak.alpha.as_ref().unwrap();
        // A pixel the sprite is over for 4 of the 16 moments: a quarter
        // covered, in its own color.
        let x = 25;
        let a = alpha[(30 * W + x) as usize];
        assert!((a as i32 - 64).abs() <= 17, "{a}");
        assert!((luma(&streak, x, 30) as i32 - 200).abs() <= 2);
        let shown = over([126, 128, 128], &streak);
        let want = 126.0 + (200.0 - 126.0) * a as f32 / 255.0;
        assert!((luma(&shown, x, 30) as f32 - want).abs() <= 1.5);
        // Nowhere near it: nothing at all.
        assert_eq!(alpha[(5 * W + 5) as usize], 0);
    }

    #[test]
    fn a_turn_streaks_along_arcs_and_a_zoom_along_radii() {
        let bar = solid(60, 8, [235, 128, 128]);
        let rect = Rect {
            x: 18.0,
            y: 28.0,
            width: 60.0,
            height: 8.0,
        };
        // A twentieth of a turn about the bar's center, in 16 moments.
        let turns: Vec<(Rect, f32)> = (0..16)
            .map(|i| (rect, 0.3 * ((i as f32 + 0.5) / 16.0 - 0.5)))
            .collect();
        let turned = over([16, 128, 128], &expose(&bar.layer(), &turns));
        // The center hardly moves and stays lit, and nothing reaches far
        // above or below it; near the tips the bar is spread across the
        // arc, above and below where it lies, on both sides alike.
        assert!(luma(&turned, 48, 32) > 225);
        assert_eq!(luma(&turned, 50, 26), 16);
        let near = |x: u32, y: u32| luma(&turned, x, y) as i32;
        for (x, y) in [(74, 26), (74, 37), (21, 26), (21, 37)] {
            assert!(
                (40..200).contains(&near(x, y)),
                "({x}, {y}): {}",
                near(x, y)
            );
        }
        assert!(
            (near(74, 26) - near(21, 37)).abs() <= 8,
            "{} {}",
            near(74, 26),
            near(21, 37)
        );
        // Growing from 20 to 30 pixels about its center: the middle is
        // always covered, the edges only part of the time, across and down
        // alike.
        let square = solid(20, 20, [235, 128, 128]);
        let zooms: Vec<(Rect, f32)> = (0..16)
            .map(|i| {
                let side = 20.0 + 10.0 * (i as f32 + 0.5) / 16.0;
                let rect = Rect {
                    x: 48.0 - side / 2.0,
                    y: 32.0 - side / 2.0,
                    width: side,
                    height: side,
                };
                (rect, 0.0)
            })
            .collect();
        let zoomed = over([16, 128, 128], &expose(&square.layer(), &zooms));
        assert_eq!(luma(&zoomed, 48, 32), 235);
        let (right, down) = (luma(&zoomed, 48 + 12, 32), luma(&zoomed, 48, 32 + 12));
        assert!(
            (40..200).contains(&right) && (right as i32 - down as i32).abs() <= 8,
            "{right} {down}"
        );
        assert_eq!(luma(&zoomed, 48 + 17, 32), 16);
    }
}
