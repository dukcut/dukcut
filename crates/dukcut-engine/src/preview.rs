//! A preview: the same timeline drawn on a smaller canvas.
//!
//! Every length on a timeline is a fraction of its canvas (positions,
//! sizes, text sizes and wrapping widths, strokes, blurs, shadows, grain,
//! masks), so a timeline with a smaller `width` and `height` draws the same
//! picture smaller. The canvas keeps the project's aspect exactly when an
//! even size has it, so text wraps at the same words. Sources are read at
//! the same fraction of their own size, which keeps their pixels per
//! canvas pixel as they are at full size and saves converting and
//! sampling pictures larger than they are drawn.

use dukcut_core::{Source, Timeline};

/// Reduce sphere detail only on a copy made for a progressive preview.
pub fn draft(timeline: &mut Timeline, short_side: u32) {
    for clip in timeline.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        match &mut clip.source {
            Source::Scene(scene) => dukcut_render::scene::draft_spheres(scene, short_side),
            Source::Composition(nested) => draft(&mut nested.timeline, short_side),
            _ => {}
        }
    }
}

/// The canvas of a `width`×`height` timeline drawn at `scale`: even on
/// both sides and of the very same aspect when there is such a size within
/// 5% of the one asked for (1920×1080 has one every 32×18 pixels), the
/// nearest even sizes otherwise. At least 2×2, at most the full size.
pub fn size(width: u32, height: u32, scale: f64) -> (u32, u32) {
    let even = |pixels: f64, most: u32| (((pixels / 2.0).round() as u32) * 2).clamp(2, most.max(2));
    let near = (
        even(width as f64 * scale, width),
        even(height as f64 * scale, height),
    );
    let common = gcd(width, height).max(1);
    // Both sides of the smallest even size of this aspect.
    let step = (2 * width / common, 2 * height / common);
    let steps = (width as f64 * scale / step.0 as f64).round().max(1.0) as u32;
    let exact = (step.0 * steps, step.1 * steps);
    let off = (exact.0 as f64 - width as f64 * scale).abs();
    match exact.0 <= width && off <= (width as f64 * scale * 0.05).max(1.0) {
        true => exact,
        false => near,
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    match b {
        0 => a,
        _ => gcd(b, a % b),
    }
}

/// `timeline` drawn at `scale` of its size: its canvas, and that of every
/// composition it plays, made as [`size`] says. Nothing else changes, so
/// its sound and its sound key are those of `timeline`. Also gives the
/// scale the canvas was actually made at across, which is the one to read
/// sources at ([`crate::compose::Compositor::with_source_scale`]).
pub fn scaled(timeline: &Timeline, scale: f64) -> (Timeline, f64) {
    let mut scaled = timeline.clone();
    shrink(&mut scaled, scale);
    let actual = scaled.width as f64 / timeline.width as f64;
    (scaled, actual)
}

fn shrink(timeline: &mut Timeline, scale: f64) {
    (timeline.width, timeline.height) = size(timeline.width, timeline.height, scale);
    for composition in timeline.compositions.values_mut() {
        shrink(composition, scale);
    }
    for clip in timeline
        .tracks
        .iter_mut()
        .flat_map(|track| &mut track.clips)
    {
        if let Source::Composition(nested) = &mut clip.source {
            shrink(&mut nested.timeline, scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_the_aspect_and_are_even() {
        assert_eq!(size(1920, 1080, 0.5), (960, 540));
        assert_eq!(size(1920, 1080, 0.25), (480, 270));
        assert_eq!(size(1920, 1080, 0.3), (576, 324));
        assert_eq!(size(1080, 1920, 0.5), (540, 960));
        assert_eq!(size(64, 36, 0.5), (32, 18));
        assert_eq!(size(1920, 1080, 1.0), (1920, 1080));
        // No even size of this aspect is smaller: the nearest even sizes.
        assert_eq!(size(1918, 1080, 0.5), (960, 540));
    }
}
