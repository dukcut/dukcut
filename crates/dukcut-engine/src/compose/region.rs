//! Effects on part of the picture: where a mosaic's blocks are laid out
//! from, and the part of the canvas an adjustment clip with a mask works
//! on.

use dukcut_core::project::Mask;
use dukcut_core::timeline::Clip;

/// Where the blocks of a clip's mosaic meet, in pixels of a picture of
/// `size`: the middle of its mask `local` seconds into it, so that the
/// blocks move with a mask that follows something, or the middle of the
/// picture without one.
pub(super) fn mosaic_origin(
    mask: Option<&Mask>,
    local: f64,
    (width, height): (u32, u32),
) -> [f32; 2] {
    // Kept within the range a mask's position is drawn at.
    let position = mask
        .and_then(|mask| mask.position.at(local))
        .unwrap_or([0.0; 2])
        .map(|v| v.clamp(-4.0, 4.0) as f32);
    [
        (1.0 + position[0]) * width as f32 / 2.0,
        (1.0 + position[1]) * height as f32 / 2.0,
    ]
}

/// The part of a `size` canvas an adjustment clip whose mask is `mask`
/// (one value per pixel) changes, with `reach` pixels around it that its
/// look reads: `[x, y, width, height]`, starting on even pixels and even
/// in size unless it reaches the canvas's edge, so that the 2×2 blocks
/// of the color correction and of chroma fall as they do on the whole
/// canvas. `None` when the mask lets nothing through.
pub(super) fn bounds(mask: &[u8], (width, height): (u32, u32), reach: u32) -> Option<[u32; 4]> {
    let (w, h) = (width as usize, height as usize);
    let (mut left, mut right, mut top, mut bottom) = (w, 0, h, 0);
    for (y, row) in mask.chunks_exact(w).take(h).enumerate() {
        let Some(first) = row.iter().position(|&v| v != 0) else {
            continue;
        };
        let last = row.iter().rposition(|&v| v != 0).unwrap_or(first);
        (top, bottom) = (top.min(y), y + 1);
        (left, right) = (left.min(first), right.max(last + 1));
    }
    if top >= bottom {
        return None;
    }
    let reach = reach as usize;
    let start = |v: usize| v.saturating_sub(reach) / 2 * 2;
    let end = |v: usize, size: usize| (v + reach).div_ceil(2).saturating_mul(2).min(size);
    let (x, y) = (start(left), start(top));
    let (x1, y1) = (end(right, w), end(bottom, h));
    Some([x, y, x1 - x, y1 - y].map(|v| v as u32))
}

/// Whether an adjustment clip's blur can be worked out on the part of the
/// canvas its mask lets through, not on the whole canvas: the region's
/// pixels then differ from the whole canvas's only by the rounding of the
/// blur's sums, so its pieces are keyed apart from those made before.
pub(crate) fn blurs_part(clip: &Clip) -> bool {
    clip.is_adjustment()
        && clip.mask.is_some()
        && clip.effects.blur.values().iter().any(|&v| v != 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_holds_the_mask_and_its_reach_on_even_pixels() {
        // A 10×6 canvas with pixels 3..5 of row 2 let through.
        let mut mask = vec![0u8; 60];
        mask[23] = 1;
        mask[24] = 255;
        assert_eq!(bounds(&mask, (10, 6), 0), Some([2, 2, 4, 2]));
        assert_eq!(bounds(&mask, (10, 6), 1), Some([2, 0, 4, 4]));
        assert_eq!(bounds(&mask, (9, 6), 9), Some([0, 0, 9, 6]));
        assert_eq!(bounds(&[0; 60], (10, 6), 3), None);
    }
}
