//! A clip's track matte: its track drawn by itself, as a plane of how much
//! it lets through.

use anyhow::Result;
use dukcut_core::project::MatteFrom;
use dukcut_core::timeline::Matte;
use dukcut_render::cpu::Yuv420Mut;

use super::{Compositor, Surface};

impl Compositor<'_> {
    /// Draws the track of `matte` at `frame` by itself on a canvas of
    /// `size`, moved by `shift` pixels, and leaves in the scratch's
    /// `matte_plane` how much it lets through for each pixel, from 0 to
    /// 255: what it covers, or with `luma`, its brightness (black to
    /// white) times what it covers; inverted with `invert`. `false` when
    /// it lets nothing through anywhere.
    pub(super) fn matte_at(
        &mut self,
        matte: &Matte,
        frame: i64,
        size: (u32, u32),
        shift: [f32; 2],
    ) -> Result<bool> {
        let mut canvas = std::mem::take(&mut self.scratch.matte);
        let drawn = {
            let (mut picture, mut cover): (Yuv420Mut<'_>, Yuv420Mut<'_>) = canvas.canvases(size);
            let mut surface = Surface {
                picture: &mut picture,
                cover: Some(&mut cover),
            };
            self.draw_track(matte.track, frame, &mut surface, &mut true, shift)
        };
        let mut plane = std::mem::take(&mut self.scratch.matte_plane);
        plane.clear();
        match matte.from {
            MatteFrom::Alpha => plane.extend_from_slice(&canvas.cover[0]),
            // Drawn over black, each pixel's luma is already its own
            // times what it covers.
            MatteFrom::Luma => plane.extend(canvas.picture[0].iter().map(|&luma| {
                let above = (luma as u32).clamp(16, 235) - 16;
                ((above * 255 + 109) / 219) as u8
            })),
        }
        if matte.invert {
            plane
                .iter_mut()
                .for_each(|through| *through = 255 - *through);
        }
        let through = plane.iter().any(|&through| through != 0);
        self.scratch.matte = canvas;
        self.scratch.matte_plane = plane;
        drawn.map(|()| through)
    }
}
