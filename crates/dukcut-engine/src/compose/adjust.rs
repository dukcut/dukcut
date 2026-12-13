//! Adjustment clips: what the tracks beneath one show, scaled, moved and
//! turned as one picture, then color corrected and given its effects, and
//! mixed back in through its mask and by its opacity.

use dukcut_render::Yuv420;
use dukcut_render::cpu::{self, Rect, Yuv420Mut};
use dukcut_render::look::{self, Look, Picture};

use super::blur::Sample;
use super::clip::{Placing, anchored, centered, curves_at, look_at};
use super::mask::mask_for;
use super::region::{bounds, mosaic_origin};
use super::{Background, Compositor, Scratch, Surface, UNDER};

impl Compositor<'_> {
    /// Applies an adjustment clip to what the canvas holds. Its picture is
    /// the canvas: moved first, as a clip that fills the canvas would be,
    /// so that the color correction and effects (a vignette, say) stay
    /// put on the frame while the picture moves under them.
    pub(super) fn draw_adjustment(
        &mut self,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) {
        let (clip, local, slot) = (placing.clip, placing.local, placing.slot);
        self.background.fill_first(surface.picture, cleared);
        let size = (slot.2, slot.3);
        let curves = curves_at(clip, local);
        let mut look = look_at(clip, &curves, local, placing.fps, size.1 as f32);
        look.pixelate.origin = mosaic_origin(clip.mask.as_ref(), local, size);
        // With motion blur, everything beneath it at moments of the
        // exposure, averaged.
        let motions: Vec<Motion> = match placing.samples(|sample| motion_rect(sample, size)) {
            Some(samples) => samples
                .iter()
                .map(|&sample| motion_at(sample, size))
                .collect(),
            None => motion_of(placing, size).into_iter().collect(),
        };
        if look.is_neutral() && motions.is_empty() {
            return;
        }
        let Scratch {
            masks,
            canvas,
            looked,
            moved,
            ..
        } = &mut self.scratch;
        let mask = (clip.mask.as_ref()).map(|mask| mask_for(masks, slot, mask, local, size));
        let opacity = placing.brush.opacity;
        if motions.is_empty() {
            // A look that reads only near each pixel needs only the part
            // the mask lets through, and what it reads around it.
            let part = match (mask, look::reach(&look), &surface.cover) {
                (Some(mask), Some(reach), None) => match bounds(mask, size, reach) {
                    Some(part) => Some(part),
                    None => return,
                },
                _ => None,
            };
            adjust(surface, &look, mask, opacity, canvas, looked, part);
            return;
        }
        let (mut picture, mut cover) = moved.draw(surface, &self.background, &motions);
        let mut beneath = Surface {
            picture: &mut picture,
            cover: cover.as_mut(),
            canvas: surface.canvas,
        };
        if !look.is_neutral() {
            adjust(&mut beneath, &look, None, 1.0, canvas, looked, None);
        }
        put(surface, &beneath, mask, opacity);
    }
}

/// How an adjustment clip moves the picture beneath it: the rectangle it
/// is stretched over, none when either scale axis is 0 and nothing of it
/// shows, whether either axis is flipped, and the radians it is turned
/// clockwise about that rectangle's center.
pub(super) struct Motion {
    pub(super) rect: Option<Rect>,
    pub(super) flip: [bool; 2],
    pub(super) angle: f32,
}

/// How the adjustment clip `placing` places moves the picture beneath it on
/// a canvas of `size`: like a clip that fills the canvas, scaled about its
/// `anchor`, then moved and turned. `None` when it leaves it where it is.
pub(super) fn motion_of(placing: &Placing<'_>, size: (u32, u32)) -> Option<Motion> {
    let (scale, position, anchor, angle) = (
        placing.scale,
        placing.position,
        placing.anchor,
        placing.brush.angle,
    );
    if scale == [1.0, 1.0] && position == [0.0, 0.0] && angle == 0.0 {
        return None;
    }
    Some(motion_at(
        Sample {
            projection: None,
            scale,
            position,
            anchor,
            angle,
        },
        size,
    ))
}

fn motion_rect(sample: Sample, size: (u32, u32)) -> Rect {
    let base = [size.0 as f32, size.1 as f32];
    let rect = centered(
        base[0] * sample.scale[0].abs(),
        base[1] * sample.scale[1].abs(),
        sample.position,
        size,
    );
    anchored(rect, base, sample.scale, sample.anchor, sample.angle)
}

/// How an adjustment clip at `sample` moves the picture beneath it on a
/// canvas of `size`.
fn motion_at(sample: Sample, size: (u32, u32)) -> Motion {
    Motion {
        rect: sample.visible().then(|| motion_rect(sample, size)),
        flip: [sample.scale[0] < 0.0, sample.scale[1] < 0.0],
        angle: sample.angle,
    }
}

/// A canvas the size of the frame for what is beneath an adjustment clip
/// once it is moved, and one for what that covers.
#[derive(Default)]
pub(super) struct Moved {
    picture: [Vec<u8>; 3],
    cover: [Vec<u8>; 3],
    /// Scratch buffer when an adjustment clip flips its backdrop.
    flipped: Picture,
    /// For motion blur, the moments of the exposure, and their mean.
    mixes: [cpu::Mix; 2],
    mixed: [Picture; 2],
}

impl Moved {
    /// What `surface` holds, moved by `motions`, with the same sampling as
    /// any clip that is scaled or turned: by one, or the mean of it moved
    /// by each, for motion blur. Where it no longer reaches, the canvas
    /// shows `background`; inside a composition drawn apart, it shows
    /// nothing, and what the clips cover moves along with them.
    fn draw(
        &mut self,
        surface: &Surface<'_, '_>,
        background: &Background,
        motions: &[Motion],
    ) -> (Yuv420Mut<'_>, Option<Yuv420Mut<'_>>) {
        let (width, height) = (surface.picture.width, surface.picture.height);
        let covers = surface.cover.is_some();
        if let [first, rest @ ..] = motions
            && !rest.is_empty()
        {
            // Every moment is opaque, or over black as much as it covers:
            // their plain mean is the exposure, picture and cover alike.
            for mix in &mut self.mixes {
                mix.start(width, height, false);
            }
            for motion in std::iter::once(first).chain(rest) {
                self.draw_one(surface, background, motion);
                self.mixes[0].add(&unpadded(&self.picture, (width, height)), 1);
                if covers {
                    self.mixes[1].add(&unpadded(&self.cover, (width, height)), 1);
                }
            }
            self.mixes[0].finish(&mut self.mixed[0]);
            std::mem::swap(&mut self.picture, &mut self.mixed[0].planes);
            if covers {
                self.mixes[1].finish(&mut self.mixed[1]);
                std::mem::swap(&mut self.cover, &mut self.mixed[1].planes);
            }
        } else if let [motion] = motions {
            self.draw_one(surface, background, motion);
        }
        let strides = [width, width.div_ceil(2), width.div_ceil(2)];
        let picture = canvas(&mut self.picture, (width, height), strides);
        let cover = covers.then(|| canvas(&mut self.cover, (width, height), strides));
        (picture, cover)
    }

    /// What `surface` holds, moved by `motion`, into `picture` and `cover`.
    fn draw_one(&mut self, surface: &Surface<'_, '_>, background: &Background, motion: &Motion) {
        let (width, height) = (surface.picture.width, surface.picture.height);
        let chroma = (width.div_ceil(2) * height.div_ceil(2)) as usize;
        let sizes = [(width * height) as usize, chroma, chroma];
        let strides = [width, width.div_ceil(2), width.div_ceil(2)];
        let covers = surface.cover.is_some();
        for p in 0..3 {
            self.picture[p].clear();
            self.picture[p].resize(sizes[p], UNDER[p]);
            self.cover[p].clear();
            if covers {
                self.cover[p].resize(sizes[p], 0);
            }
        }
        let mut picture = canvas(&mut self.picture, (width, height), strides);
        if !covers {
            background.fill(&mut picture);
        }
        let mut cover = covers.then(|| canvas(&mut self.cover, (width, height), strides));
        if let Some(rect) = motion.rect {
            let flipped = &mut self.flipped;
            let mut draw = |onto: &mut Yuv420Mut<'_>, from: &Yuv420Mut<'_>| {
                let raw = view(from);
                let src = if motion.flip[0] || motion.flip[1] {
                    flipped.flip_from(&raw, motion.flip[0], motion.flip[1]);
                    flipped.layer()
                } else {
                    raw
                };
                match motion.angle == 0.0 {
                    true => cpu::draw(onto, &src, rect, 1.0),
                    false => cpu::draw_rotated(onto, &src, rect, motion.angle, 1.0),
                }
            };
            draw(&mut picture, surface.picture);
            if let (Some(onto), Some(from)) = (cover.as_mut(), surface.cover.as_deref()) {
                draw(onto, from);
            }
        }
    }
}

/// `planes` of a `size` picture, unpadded, as a canvas.
fn canvas(planes: &mut [Vec<u8>; 3], size: (u32, u32), strides: [u32; 3]) -> Yuv420Mut<'_> {
    let [y, u, v] = planes;
    Yuv420Mut {
        width: size.0,
        height: size.1,
        planes: [y, u, v],
        strides,
    }
}

/// `planes` of a `size` picture, unpadded, as a layer, opaque.
fn unpadded(planes: &[Vec<u8>; 3], size: (u32, u32)) -> Yuv420<'_> {
    Yuv420 {
        width: size.0,
        height: size.1,
        planes: [&planes[0], &planes[1], &planes[2]],
        strides: [size.0, size.0.div_ceil(2), size.0.div_ceil(2)],
        alpha: None,
    }
}

/// `canvas` as a layer to draw, opaque.
fn view<'v>(canvas: &'v Yuv420Mut<'_>) -> Yuv420<'v> {
    Yuv420 {
        width: canvas.width,
        height: canvas.height,
        planes: [&*canvas.planes[0], &*canvas.planes[1], &*canvas.planes[2]],
        strides: canvas.strides,
        alpha: None,
    }
}

/// Puts `changed`, the picture beneath an adjustment clip as the clip
/// changed it, in place of what `surface` holds, through `mask` (one value
/// per pixel of the canvas) and by `opacity`: what the clips of a
/// composition drawn apart cover is mixed the same way.
fn put(
    surface: &mut Surface<'_, '_>,
    changed: &Surface<'_, '_>,
    mask: Option<&[u8]>,
    opacity: f32,
) {
    let (width, height) = (surface.picture.width, surface.picture.height);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    };
    let alpha = mask.map(|mask| (mask, width));
    let layer = Yuv420 {
        alpha,
        ..view(changed.picture)
    };
    cpu::draw(surface.picture, &layer, whole, opacity);
    if let (Some(cover), Some(moved)) = (surface.cover.as_deref_mut(), changed.cover.as_deref()) {
        let layer = Yuv420 {
            alpha,
            ..view(moved)
        };
        cpu::draw(cover, &layer, whole, opacity);
    }
}

/// What an adjustment clip does: `look` applied to everything `surface`
/// holds, or to the `part` of it given (`[x, y, width, height]`, see
/// [`bounds`]; never with a cover), mixed back in through `mask` (one
/// value per pixel of the canvas) and by `opacity`. Inside a composition
/// drawn apart, it changes the colors of what its clips drew, not how
/// much of the canvas they cover. `canvas` and `looked` are scratch.
fn adjust(
    surface: &mut Surface<'_, '_>,
    look: &Look<'_>,
    mask: Option<&[u8]>,
    opacity: f32,
    canvas: &mut Picture,
    looked: &mut Picture,
    part: Option<[u32; 4]>,
) {
    let picture = &*surface.picture;
    let whole = [0, 0, picture.width, picture.height];
    let [left, top, width, height] = part.unwrap_or(whole);
    let strides = picture.strides.map(|s| s as usize);
    let (x, y) = (left as usize, top as usize);
    let offsets = [y * strides[0] + x, y / 2 * strides[1] + x / 2];
    canvas.copy_from(&Yuv420 {
        width,
        height,
        planes: [
            &picture.planes[0][offsets[0]..],
            &picture.planes[1][offsets[1]..],
            &picture.planes[2][offsets[1]..],
        ],
        strides: picture.strides,
        alpha: None,
    });
    let mut look = *look;
    look.pixelate.origin = [
        look.pixelate.origin[0] - x as f32,
        look.pixelate.origin[1] - y as f32,
    ];
    let look = &look;
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = canvas.chroma_size();
    let sizes = [(w, h), (cw, ch), (cw, ch)];
    // The cover of each plane's samples, row by row.
    let covered = |cover: &Yuv420Mut<'_>, p: usize, row: usize| -> Vec<u8> {
        let plane = p.min(1);
        cover.planes[plane][row * cover.strides[plane] as usize..][..sizes[p].0].to_vec()
    };
    if let Some(cover) = surface.cover.as_deref() {
        // Its own colors, and how much of each pixel the clips cover, so
        // that a blur does not spread the black beneath them.
        for (p, plane) in canvas.planes.iter_mut().enumerate() {
            let under = UNDER[p] as i32;
            for (row, line) in plane.chunks_mut(sizes[p].0).take(sizes[p].1).enumerate() {
                for (value, cover) in line.iter_mut().zip(covered(cover, p, row)) {
                    if cover != 0 && cover != 255 {
                        let (over, cover) = ((*value as i32 - under) * 255, cover as i32);
                        let own = under + (over + over.signum() * cover / 2) / cover;
                        *value = own.clamp(0, 255) as u8;
                    }
                }
            }
        }
        canvas.alpha = Some((0..h).flat_map(|row| covered(cover, 0, row)).collect());
    }
    let grown = look::apply(&canvas.layer(), look, looked) as usize;
    let (lw, lcw) = (looked.width as usize, looked.width.div_ceil(2) as usize);
    if let Some(cover) = surface.cover.as_deref() {
        // Back over black, as much as the clips covered each pixel.
        for (p, plane) in looked.planes.iter_mut().enumerate() {
            let (stride, inset) = match p {
                0 => (lw, grown),
                _ => (lcw, grown / 2),
            };
            let under = UNDER[p] as i32;
            for row in 0..sizes[p].1 {
                let line = &mut plane[(row + inset) * stride + inset..][..sizes[p].0];
                for (value, cover) in line.iter_mut().zip(covered(cover, p, row)) {
                    let over = (*value as i32 - under) * cover as i32;
                    *value = (under + (over + over.signum() * 127) / 255).clamp(0, 255) as u8;
                }
            }
        }
    }
    let at = |p: usize| match p {
        0 => &looked.planes[0][grown * lw + grown..],
        _ => &looked.planes[p][grown / 2 * lcw + grown / 2..],
    };
    let canvas_width = surface.picture.width;
    let layer = Yuv420 {
        width,
        height,
        planes: [at(0), at(1), at(2)],
        strides: [lw as u32, lcw as u32, lcw as u32],
        alpha: mask.map(|mask| (&mask[y * canvas_width as usize + x..], canvas_width)),
    };
    let rect = Rect {
        x: left as f32,
        y: top as f32,
        width: width as f32,
        height: height as f32,
    };
    cpu::draw(surface.picture, &layer, rect, opacity);
}
