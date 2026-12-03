//! A clip's mask: where it is at one moment, the plane of opacity it
//! makes, and the SVG path outlines it and path shapes are made from.

use std::collections::HashMap;

use dukcut_core::path;
use dukcut_core::project::{FillRule, Mask, MaskKind};
use dukcut_render::shape;

use super::Slot;

/// The opacity `own` of a picture of the given size, if it has any,
/// multiplied by `mask`, which has one value per pixel. `scratch` holds
/// the result.
pub(super) fn cut<'a>(
    own: Option<(&'a [u8], u32)>,
    mask: &'a [u8],
    (width, height): (u32, u32),
    scratch: &'a mut Vec<u8>,
) -> (&'a [u8], u32) {
    let Some((own, stride)) = own else {
        return (mask, width);
    };
    scratch.clear();
    for row in 0..height as usize {
        let own = &own[row * stride as usize..][..width as usize];
        let mask = &mask[row * width as usize..][..width as usize];
        scratch.extend(
            own.iter()
                .zip(mask)
                .map(|(&a, &b)| ((a as u32 * b as u32 + 127) / 255) as u8),
        );
    }
    (scratch.as_slice(), width)
}

/// A mask at one moment over a picture of one size: the picture's width
/// and height, and the mask's box (`[x, y, width, height]`), corner radius
/// and soft edge in the picture's pixels, as bits so they compare exactly.
pub(super) type MaskAt = (u32, u32, [u32; 6]);

/// The plane of `mask` `local` seconds into its clip over a picture of
/// `size`, from `masks`, the planes kept by slot: made again only when
/// the mask or the size of the picture has changed since the slot's last.
pub(super) fn mask_for<'m>(
    masks: &'m mut HashMap<Slot, (MaskAt, Vec<u8>)>,
    slot: Slot,
    mask: &Mask,
    local: f64,
    (width, height): (u32, u32),
) -> &'m [u8] {
    let made_for = mask_at(mask, local, width, height);
    let entry = masks.entry(slot).or_default();
    if entry.0 != made_for {
        *entry = (made_for, mask_plane(mask, &made_for));
    }
    &entry.1
}

/// Where `mask` is `local` seconds into its clip, on a `width`×`height` picture.
fn mask_at(mask: &Mask, local: f64, width: u32, height: u32) -> MaskAt {
    let (w, h) = (width as f32, height as f32);
    // Kept within the ranges of their keys, which an overshooting ease can leave.
    let size = mask
        .size
        .at(local)
        .unwrap_or([1.0; 2])
        .map(|v| v.clamp(0.0, 4.0));
    let position = mask
        .position
        .at(local)
        .unwrap_or([0.0; 2])
        .map(|v| v.clamp(-4.0, 4.0));
    let (bw, bh) = (size[0] as f32 * w, size[1] as f32 * h);
    let values = [
        (1.0 + position[0] as f32) * w / 2.0 - bw / 2.0,
        (1.0 + position[1] as f32) * h / 2.0 - bh / 2.0,
        bw,
        bh,
        mask.radius.at(local).unwrap_or(0.0).clamp(0.0, 4.0) as f32 * h,
        mask.feather.at(local).unwrap_or(0.0).clamp(0.0, 1.0) as f32 * h,
    ];
    (width, height, values.map(f32::to_bits))
}

/// How opaque `mask` leaves each pixel of a picture, row by row.
fn mask_plane(mask: &Mask, &(width, height, values): &MaskAt) -> Vec<u8> {
    let [x, y, bw, bh, radius, feather] = values.map(f32::from_bits);
    // No size, as a reveal starts: nothing shows (all of it, inverted).
    if bw <= 0.0 || bh <= 0.0 {
        let hidden = if mask.invert { 255 } else { 0 };
        return vec![hidden; width as usize * height as usize];
    }
    let boxed = (bw, bh);
    let around = |(w, h): (f32, f32)| [x + (bw - w) / 2.0, y + (bh - h) / 2.0, w, h];
    let depths = match mask.kind {
        MaskKind::Rect => {
            shape::box_depths(shape::Kind::Rect, width, height, around(boxed), radius)
        }
        MaskKind::Ellipse => {
            shape::box_depths(shape::Kind::Ellipse, width, height, around(boxed), 0.0)
        }
        MaskKind::Path => {
            let (contours, view) = outlines(mask.path.as_deref(), mask.view);
            let onto = around(contained(view, boxed.0, boxed.1));
            shape::polygon_depths(
                width,
                height,
                &mapped(&contours, view, onto),
                mask.fill_rule == FillRule::Evenodd,
                feather / 2.0 + 1.0,
            )
        }
    };
    shape::coverage(&depths, feather, mask.invert)
}

/// The outlines of SVG path data and the box of its coordinates,
/// `[x, y, width, height]`, that is shown: `view`, or the box around them.
pub(super) fn outlines(
    data: Option<&str>,
    view: Option<[f64; 4]>,
) -> (Vec<path::Contour>, [f64; 4]) {
    // Resolving the project made sure it parses.
    let contours = path::parse(data.unwrap_or("")).unwrap_or_default();
    let view = view.unwrap_or_else(|| path::bounds(&contours));
    (contours, view)
}

/// The largest size with the proportions of `view` that fits in `width`×`height`.
pub(super) fn contained(view: [f64; 4], width: f32, height: f32) -> (f32, f32) {
    let by = (width as f64 / view[2]).min(height as f64 / view[3]);
    ((view[2] * by) as f32, (view[3] * by) as f32)
}

/// Outlines moved from the `view` box of their own coordinates onto the
/// box `onto`, `[x, y, width, height]` in pixels.
pub(super) fn mapped(
    contours: &[path::Contour],
    view: [f64; 4],
    onto: [f32; 4],
) -> Vec<Vec<[f32; 2]>> {
    let place = |point: &[f64; 2]| {
        [0, 1].map(|i| {
            (onto[i] as f64 + (point[i] - view[i]) / view[i + 2] * onto[i + 2] as f64) as f32
        })
    };
    contours
        .iter()
        .map(|contour| contour.iter().map(place).collect())
        .collect()
}
