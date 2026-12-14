//! Transitions between two clips of a track, and the pixel work they do.

use anyhow::Result;
use dukcut_core::project::{Direction, Transition};
use dukcut_render::cpu::{self, Yuv420Mut};

use super::clip::ClipAt;
use super::montage::{self, Move};
use super::{Compositor, Surface};

impl<'a> Compositor<'a> {
    /// Draws a transition of `style`, `frames` long, from `outgoing` to
    /// `incoming`, when it is `progress` of the way through, over what
    /// `surface` holds.
    ///
    /// A transition works on the picture of everything up to its track:
    /// each clip is drawn over what is below as it would be on its own,
    /// then the two results are combined.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_transition(
        &mut self,
        style: &Transition,
        frames: i64,
        progress: f64,
        outgoing: ClipAt<'a>,
        incoming: ClipAt<'a>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        self.background.fill_first(surface.picture, cleared);
        if let (Some(motion), Some(shutter)) = (
            Move::of(style, (surface.picture.width, surface.picture.height)),
            style.shutter(),
        ) {
            let shares = montage::shares(progress, frames, shutter);
            return self.draw_move(motion, &shares, outgoing, incoming, surface);
        }
        let progress = progress as f32;
        let shift = outgoing.shift;
        let size = (surface.picture.width as f32, surface.picture.height as f32);
        match style {
            Transition::Dip { color, .. } => {
                let color = cpu::rgb_to_yuv709(color.0);
                match progress < 0.5 {
                    true => self.draw_clip(outgoing, surface, &mut true)?,
                    false => self.draw_clip(incoming, surface, &mut true)?,
                }
                let amount = 1.0 - (2.0 * progress - 1.0).abs();
                tint(surface.picture, color, amount);
                // The color fills the canvas, whatever was under it.
                if let Some(cover) = surface.cover.as_deref_mut() {
                    tint(cover, [255; 3], amount);
                }
            }
            Transition::Dissolve { .. } | Transition::Wipe { .. } => {
                let mut spare = std::mem::take(&mut self.spare);
                let mut spare_cover = std::mem::take(&mut self.spare_cover);
                let mut other = spare.canvas(surface.picture);
                let mut other_cover = surface
                    .cover
                    .as_deref()
                    .map(|cover| spare_cover.canvas(cover));
                self.draw_clip(outgoing, surface, &mut true)?;
                let mut beside = Surface {
                    picture: &mut other,
                    cover: other_cover.as_mut(),
                    canvas: surface.canvas,
                };
                self.draw_clip(incoming, &mut beside, &mut true)?;
                let combine = |canvas: &mut Yuv420Mut<'_>, other: &Yuv420Mut<'_>| match style {
                    Transition::Wipe {
                        direction,
                        softness,
                        ..
                    } => wipe(canvas, other, *direction, progress, *softness as f32),
                    _ => mix(canvas, other, progress),
                };
                combine(surface.picture, &other);
                if let (Some(cover), Some(other)) = (surface.cover.as_deref_mut(), &other_cover) {
                    combine(cover, other);
                }
                self.spare = spare;
                self.spare_cover = spare_cover;
            }
            Transition::Zoom { .. } | Transition::Whip { .. } | Transition::Spin { .. } => {
                unreachable!("drawn as a move")
            }
            Transition::Slide { direction, .. } | Transition::Push { direction, .. } => {
                // Even pixels, so pushed pictures meet without a seam in
                // chroma too, whose samples are two pixels wide: an edge
                // between two of them would be blended with what is below.
                let (unit, extent) = match direction {
                    Direction::Left => ([-1.0, 0.0], size.0),
                    Direction::Right => ([1.0, 0.0], size.0),
                    Direction::Up => ([0.0, -1.0], size.1),
                    Direction::Down => ([0.0, 1.0], size.1),
                };
                let moved = (progress * extent / 2.0).round() * 2.0;
                let at =
                    |distance: f32| [shift[0] + unit[0] * distance, shift[1] + unit[1] * distance];
                let pushed = matches!(style, Transition::Push { .. });
                let outgoing = ClipAt {
                    shift: at(if pushed { moved } else { 0.0 }),
                    ..outgoing
                };
                let incoming = ClipAt {
                    shift: at(moved - extent),
                    ..incoming
                };
                self.draw_clip(outgoing, surface, &mut true)?;
                self.draw_clip(incoming, surface, &mut true)?;
            }
        }
        Ok(())
    }
}

impl<'a> Compositor<'a> {
    /// Draws a `zoom`, `whip` or `spin`: each clip over what is below as
    /// it would be on its own, as far as the exposure `shares` shows it,
    /// then both pictures moved by `motion` as one camera move, and what
    /// the clips cover inside a composition drawn apart moved with them.
    fn draw_move(
        &mut self,
        motion: Move,
        shares: &[montage::Share],
        outgoing: ClipAt<'a>,
        incoming: ClipAt<'a>,
        surface: &mut Surface<'_, '_>,
    ) -> Result<()> {
        let shown = [false, true].map(|side| shares.iter().any(|s| s.incoming == side));
        let mut spare = std::mem::take(&mut self.spare);
        let mut spare_cover = std::mem::take(&mut self.spare_cover);
        let mut moved = std::mem::take(&mut self.moved);
        let mut other = spare.canvas(surface.picture);
        let mut other_cover = surface
            .cover
            .as_deref()
            .map(|cover| spare_cover.canvas(cover));
        if shown[0] {
            self.draw_clip(outgoing, surface, &mut true)?;
        }
        if shown[1] {
            let mut beside = Surface {
                picture: &mut other,
                cover: other_cover.as_mut(),
                canvas: surface.canvas,
            };
            self.draw_clip(incoming, &mut beside, &mut true)?;
        }
        let pictures = [
            shown[0].then_some(&*surface.picture),
            shown[1].then_some(&other),
        ];
        montage::expose(pictures, motion, shares, &mut moved);
        montage::put(surface.picture, &moved);
        if let (Some(cover), Some(other)) = (surface.cover.as_deref_mut(), &other_cover) {
            let covers = [shown[0].then_some(&*cover), shown[1].then_some(other)];
            montage::expose(covers, motion, shares, &mut moved);
            montage::put(cover, &moved);
        }
        self.spare = spare;
        self.spare_cover = spare_cover;
        self.moved = moved;
        Ok(())
    }
}

/// Planes the size of a canvas, kept between frames.
#[derive(Default)]
pub(super) struct Spare {
    planes: [Vec<u8>; 3],
}

impl Spare {
    /// A copy of `like`, to draw on.
    fn canvas(&mut self, like: &Yuv420Mut<'_>) -> Yuv420Mut<'_> {
        let (width, height) = (like.width as usize, like.height as usize);
        let sizes = [
            (width, height),
            (width / 2, height / 2),
            (width / 2, height / 2),
        ];
        for (plane, ((w, h), (from, stride))) in self
            .planes
            .iter_mut()
            .zip(sizes.into_iter().zip(like.planes.iter().zip(like.strides)))
        {
            plane.clear();
            for row in 0..h {
                plane.extend_from_slice(&from[row * stride as usize..][..w]);
            }
        }
        let [y, u, v] = &mut self.planes;
        Yuv420Mut {
            width: like.width,
            height: like.height,
            planes: [y, u, v],
            strides: [like.width, like.width / 2, like.width / 2],
        }
    }
}

/// Calls `each` with every row of the three planes of `canvas`, with its
/// plane and row numbers.
fn rows<'c>(canvas: &'c mut Yuv420Mut<'_>, mut each: impl FnMut(usize, usize, &'c mut [u8])) {
    let (width, height) = (canvas.width as usize, canvas.height as usize);
    let sizes = [
        (width, height),
        (width / 2, height / 2),
        (width / 2, height / 2),
    ];
    for (p, (plane, stride)) in canvas.planes.iter_mut().zip(canvas.strides).enumerate() {
        let (w, h) = sizes[p];
        for (row, line) in plane.chunks_mut(stride as usize).take(h).enumerate() {
            each(p, row, &mut line[..w]);
        }
    }
}

fn row<'c>(canvas: &'c Yuv420Mut<'_>, plane: usize, row: usize, width: usize) -> &'c [u8] {
    &canvas.planes[plane][row * canvas.strides[plane] as usize..][..width]
}

/// `a` moved toward `b` by `amount` of 256.
fn toward(a: u8, b: u8, amount: u32) -> u8 {
    ((a as u32 * (256 - amount) + b as u32 * amount + 128) >> 8) as u8
}

/// Blends `other` over `canvas` by `amount`, from 0 to 1.
fn mix(canvas: &mut Yuv420Mut<'_>, other: &Yuv420Mut<'_>, amount: f32) {
    let amount = (amount.clamp(0.0, 1.0) * 256.0).round() as u32;
    rows(canvas, |p, r, line| {
        let from = row(other, p, r, line.len());
        for (pixel, theirs) in line.iter_mut().zip(from) {
            *pixel = toward(*pixel, *theirs, amount);
        }
    });
}

/// Moves `canvas` toward a solid Y'CbCr `color` by `amount`, from 0 to 1.
fn tint(canvas: &mut Yuv420Mut<'_>, color: [u8; 3], amount: f32) {
    let amount = (amount.clamp(0.0, 1.0) * 256.0).round() as u32;
    rows(canvas, |p, _, line| {
        for pixel in line.iter_mut() {
            *pixel = toward(*pixel, color[p], amount);
        }
    });
}

/// Shows `other` on the part of `canvas` a wipe moving in `direction` has
/// uncovered at `progress`. At `softness == 0`, the edge falls on an even
/// pixel so the half-size chroma planes follow it exactly. At `softness > 0`,
/// a Hermite smoothstep band of width `softness * extent` sweeps across the
/// travel axis from fully outgoing at `progress = 0` to fully incoming at `1`.
fn wipe(
    canvas: &mut Yuv420Mut<'_>,
    other: &Yuv420Mut<'_>,
    direction: Direction,
    progress: f32,
    softness: f32,
) {
    let (width, height) = (canvas.width as usize, canvas.height as usize);
    let progress = progress.clamp(0.0, 1.0);
    let softness = softness.clamp(0.0, 1.0);
    let along = match direction {
        Direction::Left | Direction::Right => width,
        Direction::Up | Direction::Down => height,
    };
    if softness <= 0.0 {
        let edge = ((progress * along as f32 / 2.0).round() as usize) * 2;
        // Uncovered positions, in luma pixels, along the direction of travel.
        let uncovered = match direction {
            Direction::Left | Direction::Up => along - edge..along,
            Direction::Right | Direction::Down => 0..edge,
        };
        rows(canvas, |p, r, line| {
            let scale = if p == 0 { 1 } else { 2 };
            let span = uncovered.start / scale..uncovered.end / scale;
            let from = row(other, p, r, line.len());
            match direction {
                Direction::Left | Direction::Right => {
                    line[span.clone()].copy_from_slice(&from[span])
                }
                Direction::Up | Direction::Down if span.contains(&r) => line.copy_from_slice(from),
                _ => {}
            }
        });
        return;
    }

    let extent = along as f32;
    let band = (softness * extent).max(2.0);
    let front = progress * (extent + band);
    let weight_at = |pos: f32| -> u32 {
        let u = ((front - pos) / band).clamp(0.0, 1.0);
        let smooth = u * u * (3.0 - 2.0 * u);
        (smooth * 256.0).round() as u32
    };
    let sample_pos = |idx: usize, scale: usize| -> f32 {
        let center = (idx * scale) as f32 + scale as f32 * 0.5;
        match direction {
            Direction::Right | Direction::Down => center,
            Direction::Left | Direction::Up => extent - center,
        }
    };

    match direction {
        Direction::Left | Direction::Right => {
            let luma_w: Vec<u32> = (0..width).map(|x| weight_at(sample_pos(x, 1))).collect();
            let chroma_w: Vec<u32> = (0..width / 2)
                .map(|x| weight_at(sample_pos(x, 2)))
                .collect();
            rows(canvas, |p, r, line| {
                let from = row(other, p, r, line.len());
                let weights = if p == 0 { &luma_w } else { &chroma_w };
                for ((pixel, theirs), &w) in line.iter_mut().zip(from).zip(weights) {
                    if w == 256 {
                        *pixel = *theirs;
                    } else if w > 0 {
                        *pixel = toward(*pixel, *theirs, w);
                    }
                }
            });
        }
        Direction::Up | Direction::Down => {
            rows(canvas, |p, r, line| {
                let scale = if p == 0 { 1 } else { 2 };
                let w = weight_at(sample_pos(r, scale));
                if w == 0 {
                    return;
                }
                let from = row(other, p, r, line.len());
                if w == 256 {
                    line.copy_from_slice(from);
                } else {
                    for (pixel, theirs) in line.iter_mut().zip(from) {
                        *pixel = toward(*pixel, *theirs, w);
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_frame(w: u32, h: u32, y: u8, u: u8, v: u8) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        (
            vec![y; (w * h) as usize],
            vec![u; ((w / 2) * (h / 2)) as usize],
            vec![v; ((w / 2) * (h / 2)) as usize],
        )
    }

    #[test]
    fn feathered_wipe_blends_smoothly_and_hits_exact_endpoints() {
        let (w, h) = (32, 8);
        let (mut y0, mut u0, mut v0) = flat_frame(w, h, 20, 100, 100);
        let (mut y1, mut u1, mut v1) = flat_frame(w, h, 220, 160, 160);
        let mut a = Yuv420Mut {
            width: w,
            height: h,
            planes: [&mut y0, &mut u0, &mut v0],
            strides: [w, w / 2, w / 2],
        };
        let b = Yuv420Mut {
            width: w,
            height: h,
            planes: [&mut y1, &mut u1, &mut v1],
            strides: [w, w / 2, w / 2],
        };

        // At progress 0, canvas stays untouched.
        wipe(&mut a, &b, Direction::Left, 0.0, 0.4);
        assert!(a.planes[0].iter().all(|&p| p == 20));

        // At progress 0.5 with Left direction, right side is incoming (220),
        // left side is outgoing (20), and middle increases smoothly left-to-right.
        wipe(&mut a, &b, Direction::Left, 0.5, 0.4);
        let row0 = &a.planes[0][..w as usize];
        assert_eq!(row0[0], 20);
        assert_eq!(row0[w as usize - 1], 220);
        assert!(row0.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(row0.iter().any(|&p| p > 20 && p < 220));

        // At progress 1.0, entire frame is incoming.
        wipe(&mut a, &b, Direction::Left, 1.0, 0.4);
        assert!(a.planes[0].iter().all(|&p| p == 220));
        assert!(a.planes[1].iter().all(|&p| p == 160));
    }
}
