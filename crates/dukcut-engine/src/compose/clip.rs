//! How one clip goes onto the canvas: where, how large, turned and faded,
//! with its crop, corners, mask, key, color correction and blend mode.

use anyhow::{Context, Result};
use dukcut_core::project::{Animated, BlendMode, ChromaKey};
use dukcut_core::timeline::{Nested, look_range};
use dukcut_core::{Clip, Fit, Media, Source};
use dukcut_render::cpu::{self, Rect, Yuv420Mut};
use dukcut_render::look::{self, Curves, Grade, Look, Lut, Picture, Tone};
use dukcut_render::{Yuv420, shape};

use super::mask::{cut, mask_for};
use super::{Background, Compositor, Group, Scratch, Slot, Surface, UNDER, own_colors};
use crate::interpolate;

/// One clip to draw at one frame: its track, its index on that track, the
/// pixels it is moved by, and the clip on the same track, if any, whose
/// decoder it must leave alone during this frame.
#[derive(Clone, Copy)]
pub(super) struct ClipAt<'a> {
    pub track: usize,
    pub index: usize,
    pub clip: &'a Clip,
    pub frame: i64,
    pub shift: [f32; 2],
    pub busy: Option<usize>,
}

impl<'a> Compositor<'a> {
    /// Draws one clip as it looks at its frame, over what `surface` holds.
    pub(super) fn draw_clip(
        &mut self,
        at: ClipAt<'a>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        let size = (surface.picture.width, surface.picture.height);
        let Some(placing) = self.pose(at, size) else {
            return Ok(());
        };
        match &at.clip.source {
            Source::Media(media) => self.draw_media(at, media, &placing, surface, cleared),
            Source::Composition(nested) => {
                self.draw_composition(at, nested, &placing, surface, cleared)
            }
            Source::Text { .. } | Source::Shape(_) => {
                self.draw_sprite(at, &placing, surface, cleared)
            }
            Source::Adjustment => {
                self.draw_adjustment(&placing, surface, cleared);
                Ok(())
            }
        }
    }

    /// Where and how a clip goes onto a canvas of `size` at its frame, or
    /// nothing when it does not show.
    fn pose(&self, at: ClipAt<'a>, size: (u32, u32)) -> Option<Placing<'a>> {
        let (clip, frame, fps) = (at.clip, at.frame, self.timeline.fps);
        let opacity = clip.opacity_at(frame, fps) as f32;
        if !clip.changes_picture() || opacity <= 0.0 {
            return None;
        }
        let local = clip.local_seconds(frame, fps);
        // An ease that overshoots can take the scale to 0 and below: nothing shows.
        let scale = clip.scale.at(local).unwrap_or(1.0).max(0.0) as f32;
        if scale <= 0.0 {
            return None;
        }
        let position = clip
            .position
            .at(local)
            .unwrap_or([0.0, 0.0])
            .map(|v| v as f32);
        // Whole turns look like none and take the faster unturned path.
        let angle = (clip.rotation.at(local).unwrap_or(0.0) % 360.0).to_radians() as f32;
        // Shadow lengths are set at scale 1, like `radius`.
        let shadow = clip.shadow.as_ref().map(|shadow| {
            let unit = size.1 as f32 * scale;
            cpu::Shadow {
                color: cpu::rgb_to_yuv709(shadow.color.0),
                opacity: shadow.opacity as f32 * opacity,
                offset: shadow.offset.map(|v| v as f32 * unit),
                blur: shadow.blur as f32 * unit,
            }
        });
        Some(Placing {
            slot: (at.track, at.index, size.0, size.1),
            clip,
            local,
            scale,
            position,
            background: self.background.clone(),
            brush: Brush {
                shift: at.shift,
                shadow,
                angle,
                opacity,
                blend: blend_of(clip.blend),
            },
        })
    }

    /// Draws a clip of a video or a picture: its source frame for this
    /// frame, or a mix of several with `frames: blend`.
    fn draw_media(
        &mut self,
        at: ClipAt<'a>,
        media: &Media,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        let (clip, frame, fps) = (at.clip, at.frame, self.timeline.fps);
        // A second decoder only for tracks with transitions.
        let most = match self.timeline.tracks[at.track]
            .clips
            .iter()
            .any(|clip| clip.transition.is_some())
        {
            true => 2,
            false => 1,
        };
        let reader = Self::reader(
            &mut self.pictures[at.track],
            most,
            self.decoder_threads,
            at.index,
            &media.path,
            at.busy,
        )?;
        if clip.blends_frames() {
            let mut tween = std::mem::take(&mut self.scratch.tween);
            let mixed = interpolate::blend(
                reader,
                clip.reversed(),
                clip.source_frame_span(frame, fps),
                &mut self.scratch.mix,
                &mut tween,
            )
            .with_context(|| format!("clip {}", clip.id));
            if let Ok(true) = mixed {
                placing.place(&tween.layer(), surface, cleared, &mut self.scratch);
            }
            self.scratch.tween = tween;
            // Otherwise it is one source frame as it is, shown below.
            if mixed? {
                return Ok(());
            }
        }
        let time = clip.source_time(frame, fps);
        let picture = match clip.reversed() {
            true => reader.frame_at_backward(time),
            false => reader.frame_at(time),
        }
        .with_context(|| format!("clip {}", clip.id))?;
        placing.place(
            &interpolate::view(picture),
            surface,
            cleared,
            &mut self.scratch,
        );
        Ok(())
    }

    /// Draws a clip that plays a composition: its clips straight onto the
    /// canvas when it shows the composition as it is, or else drawn apart,
    /// on a canvas that remembers what they cover, and put on as one
    /// picture with transparency.
    fn draw_composition(
        &mut self,
        at: ClipAt<'a>,
        nested: &'a Nested,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        let clip = at.clip;
        let size = (surface.picture.width, surface.picture.height);
        let inside = at.frame - clip.start_frame + nested.first;
        let key = (at.track, at.index);
        let mut group = self.groups.remove(&key).unwrap_or_else(|| {
            Box::new(Group {
                compositor: Compositor {
                    background: self.background.clone(),
                    decoder_threads: self.decoder_threads,
                    ..Compositor::new(&nested.timeline)
                },
                picture: Default::default(),
                cover: Default::default(),
            })
        });
        let drawn = match placing.untouched(nested) {
            true => group.compositor.draw_on(inside, surface, cleared, at.shift),
            false => group
                .draw(inside, size)
                .map(|whole| placing.place(&whole, surface, cleared, &mut self.scratch)),
        };
        self.groups.insert(key, group);
        drawn.with_context(|| format!("clip {}", clip.id))
    }

    /// Draws a text or shape clip: its sprite, masked and with its color
    /// correction and effects.
    fn draw_sprite(
        &mut self,
        at: ClipAt<'a>,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        let (clip, local, slot) = (at.clip, placing.local, placing.slot);
        let size = (slot.2, slot.3);
        self.refresh_sprite(at, local, size)?;
        let sprite = &self.sprites[&slot].1;
        self.background.fill_first(surface.picture, cleared);
        let mut layer = sprite.layer();
        let mut rect = super::sprite::placed(clip, sprite, placing.scale, placing.position, size);
        let scratch = &mut self.scratch;
        if let Some(mask) = &clip.mask {
            let plane = mask_for(
                &mut scratch.masks,
                slot,
                mask,
                local,
                (sprite.width, sprite.height),
            );
            layer.alpha = Some(cut(
                layer.alpha,
                plane,
                (sprite.width, sprite.height),
                &mut scratch.masked,
            ));
        }
        // Sprites are drawn at the canvas's own scale.
        let look = look_at(clip, local, size.1 as f32);
        if !look.is_neutral() {
            let grown = look::apply(&layer, &look, &mut scratch.looked);
            rect = widened(rect, (sprite.width, sprite.height), grown);
            layer = scratch.looked.layer();
        }
        placing.brush.paint(
            surface,
            &layer,
            rect,
            &mut scratch.white,
            &mut scratch.blending,
        );
        Ok(())
    }

    /// Applies an adjustment clip to what the canvas holds: its picture is
    /// the canvas, at scale 1.
    fn draw_adjustment(
        &mut self,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) {
        let (clip, local, slot) = (placing.clip, placing.local, placing.slot);
        self.background.fill_first(surface.picture, cleared);
        let look = look_at(clip, local, slot.3 as f32);
        if look.is_neutral() {
            return;
        }
        let Scratch {
            masks,
            canvas,
            looked,
            ..
        } = &mut self.scratch;
        let mask =
            (clip.mask.as_ref()).map(|mask| mask_for(masks, slot, mask, local, (slot.2, slot.3)));
        adjust(surface, &look, mask, placing.brush.opacity, canvas, looked);
    }
}

/// How one clip's layer goes onto the canvas.
struct Brush {
    /// Pixels the layer is moved by.
    shift: [f32; 2],
    shadow: Option<cpu::Shadow>,
    /// Radians clockwise.
    angle: f32,
    opacity: f32,
    /// How the layer combines with what is beneath it.
    blend: cpu::Blend,
}

impl Brush {
    fn paint(
        &self,
        surface: &mut Surface<'_, '_>,
        layer: &Yuv420<'_>,
        rect: Rect,
        white: &mut Vec<u8>,
        blending: &mut Blending,
    ) {
        let rect = Rect {
            x: rect.x + self.shift[0],
            y: rect.y + self.shift[1],
            ..rect
        };
        if self.blend == cpu::Blend::Normal {
            self.draw(surface.picture, layer, rect, self.shadow.as_ref());
            if let Some(cover) = surface.cover.as_deref_mut() {
                // The same shape in white, shadow included: what it covers.
                let solid = solid(white, layer);
                let shadow = self.shadow.map(white_shadow);
                self.draw(cover, &solid, rect, shadow.as_ref());
            }
            return;
        }
        // The shadow goes on as usual, beneath the picture; only the
        // picture itself blends.
        if let Some(shadow) = &self.shadow {
            self.shade(surface.picture, layer, rect, shadow);
            if let Some(cover) = surface.cover.as_deref_mut() {
                let solid = solid(white, layer);
                self.shade(cover, &solid, rect, &white_shadow(*shadow));
            }
        }
        // Drawn by itself over black, with what it covers, it is the
        // layer as it lands on the canvas: placed, turned and faded.
        let size = (surface.picture.width, surface.picture.height);
        {
            let solid = solid(white, layer);
            let (mut picture, mut covered) = blending.canvases(size);
            self.draw(&mut picture, layer, rect, None);
            self.draw(&mut covered, &solid, rect, None);
        }
        own_colors(&mut blending.picture, &blending.cover);
        let backdrop = surface.cover.as_deref().map(|cover| {
            [
                (&*cover.planes[0], cover.strides[0]),
                (&*cover.planes[1], cover.strides[1]),
            ]
        });
        cpu::blend(surface.picture, &blending.layer(), backdrop, self.blend);
        if let Some(cover) = surface.cover.as_deref_mut() {
            let solid = solid(white, layer);
            self.draw(cover, &solid, rect, None);
        }
    }

    /// Paints only the shadow `layer` casts.
    fn shade(
        &self,
        canvas: &mut Yuv420Mut<'_>,
        layer: &Yuv420<'_>,
        rect: Rect,
        shadow: &cpu::Shadow,
    ) {
        cpu::draw_shadow(
            canvas,
            layer.alpha,
            (layer.width, layer.height),
            rect,
            self.angle,
            shadow,
        );
    }

    fn draw(
        &self,
        canvas: &mut Yuv420Mut<'_>,
        layer: &Yuv420<'_>,
        rect: Rect,
        shadow: Option<&cpu::Shadow>,
    ) {
        if let Some(shadow) = shadow {
            cpu::draw_shadow(
                canvas,
                layer.alpha,
                (layer.width, layer.height),
                rect,
                self.angle,
                shadow,
            );
        }
        match self.angle == 0.0 {
            true => cpu::draw(canvas, layer, rect, self.opacity),
            false => cpu::draw_rotated(canvas, layer, rect, self.angle, self.opacity),
        }
    }
}

/// `layer`'s outline in white, its own transparency included: the area it
/// covers. `white` is scratch.
fn solid<'r>(white: &'r mut Vec<u8>, layer: &Yuv420<'r>) -> Yuv420<'r> {
    let (width, height) = (layer.width as usize, layer.height as usize);
    if white.len() < width * height {
        white.resize(width * height, 255);
    }
    let white: &'r [u8] = white;
    Yuv420 {
        width: layer.width,
        height: layer.height,
        planes: [white, white, white],
        strides: [
            layer.width,
            layer.width.div_ceil(2),
            layer.width.div_ceil(2),
        ],
        alpha: layer.alpha,
    }
}

/// The same shadow in white: the area it covers.
fn white_shadow(shadow: cpu::Shadow) -> cpu::Shadow {
    cpu::Shadow {
        color: [255; 3],
        ..shadow
    }
}

/// A canvas the size of the frame for a picture with a blend mode, and
/// one for what it covers.
#[derive(Default)]
pub(super) struct Blending {
    width: u32,
    height: u32,
    picture: [Vec<u8>; 3],
    cover: [Vec<u8>; 3],
}

impl Blending {
    /// Both canvases, cleared: black, and nothing covered.
    fn canvases(&mut self, (width, height): (u32, u32)) -> (Yuv420Mut<'_>, Yuv420Mut<'_>) {
        (self.width, self.height) = (width, height);
        let chroma = width.div_ceil(2) as usize * height.div_ceil(2) as usize;
        let sizes = [width as usize * height as usize, chroma, chroma];
        for p in 0..3 {
            self.picture[p].clear();
            self.picture[p].resize(sizes[p], UNDER[p]);
            self.cover[p].clear();
            self.cover[p].resize(sizes[p], 0);
        }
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

    /// The picture with its own colors, transparent where it was not drawn.
    fn layer(&self) -> Yuv420<'_> {
        let [y, u, v] = &self.picture;
        Yuv420 {
            width: self.width,
            height: self.height,
            planes: [y, u, v],
            strides: [self.width, self.width.div_ceil(2), self.width.div_ceil(2)],
            alpha: Some((&self.cover[0], self.width)),
        }
    }
}

/// The compositor's blend mode for a clip's.
fn blend_of(mode: BlendMode) -> cpu::Blend {
    match mode {
        BlendMode::Normal => cpu::Blend::Normal,
        BlendMode::Multiply => cpu::Blend::Multiply,
        BlendMode::Screen => cpu::Blend::Screen,
        BlendMode::Overlay => cpu::Blend::Overlay,
        BlendMode::SoftLight => cpu::Blend::SoftLight,
        BlendMode::Darken => cpu::Blend::Darken,
        BlendMode::Lighten => cpu::Blend::Lighten,
        BlendMode::Add => cpu::Blend::Add,
        BlendMode::Difference => cpu::Blend::Difference,
    }
}

/// A clip's corner radius `local` seconds into it, from 0 to 4.
fn radius_at(clip: &Clip, local: f64) -> f64 {
    clip.radius.at(local).unwrap_or(0.0).clamp(0.0, 4.0)
}

/// A clip's chroma key `local` seconds into it.
fn key_at(key: &ChromaKey, local: f64) -> look::ChromaKey {
    let at = |value: &Animated<f64>, default: f64| {
        value.at(local).unwrap_or(default).clamp(0.0, 1.0) as f32
    };
    look::ChromaKey {
        color: key.color.0,
        tolerance: at(&key.tolerance, 0.15),
        softness: at(&key.softness, 0.1),
        spill: at(&key.spill, 0.5),
    }
}

/// What an adjustment clip does: `look` applied to everything `surface`
/// holds, mixed back in through `mask` (one value per pixel of the
/// canvas) and by `opacity`. Inside a composition drawn apart, it changes
/// the colors of what its clips drew, not how much of the canvas they
/// cover. `canvas` and `looked` are scratch.
fn adjust(
    surface: &mut Surface<'_, '_>,
    look: &Look<'_>,
    mask: Option<&[u8]>,
    opacity: f32,
    canvas: &mut Picture,
    looked: &mut Picture,
) {
    let picture = &*surface.picture;
    let (width, height) = (picture.width, picture.height);
    canvas.copy_from(&Yuv420 {
        width,
        height,
        planes: [
            &*picture.planes[0],
            &*picture.planes[1],
            &*picture.planes[2],
        ],
        strides: picture.strides,
        alpha: None,
    });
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
    let layer = Yuv420 {
        width,
        height,
        planes: [at(0), at(1), at(2)],
        strides: [lw as u32, lcw as u32, lcw as u32],
        alpha: mask.map(|mask| (mask, width)),
    };
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    };
    cpu::draw(surface.picture, &layer, whole, opacity);
}

/// Where and how one clip's picture goes onto the canvas.
struct Placing<'c> {
    slot: Slot,
    clip: &'c Clip,
    /// Seconds into the clip.
    local: f64,
    scale: f32,
    position: [f32; 2],
    background: Background,
    brush: Brush,
}

impl Placing<'_> {
    /// Whether the clip shows the composition `nested` exactly as it is,
    /// so that its clips can go straight onto the canvas.
    fn untouched(&self, nested: &Nested) -> bool {
        let (clip, brush) = (self.clip, &self.brush);
        self.scale == 1.0
            && self.position == [0.0, 0.0]
            && brush.angle == 0.0
            && brush.opacity >= 1.0
            && brush.shadow.is_none()
            && clip.crop.is_none()
            && radius_at(clip, self.local) <= 0.0
            && clip.mask.is_none()
            && look_at(clip, self.local, 1.0).is_neutral()
            && clip.chroma_key.is_none()
            && clip.blend == BlendMode::Normal
            // Inside, they would see what is under the composition.
            && !nested
                .timeline
                .tracks
                .iter()
                .flat_map(|track| &track.clips)
                .any(Clip::uses_backdrop)
    }

    /// Draws the clip's part of the `whole` picture of its source: cropped,
    /// fitted to the canvas, with its corners, color correction and effects.
    fn place(
        &self,
        whole: &Yuv420<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        scratch: &mut Scratch,
    ) {
        let (clip, local, brush) = (self.clip, self.local, &self.brush);
        let size = (self.slot.2, self.slot.3);
        let canvas = Rect {
            x: 0.0,
            y: 0.0,
            width: size.0 as f32,
            height: size.1 as f32,
        };
        let crop = clip.crop.as_ref().and_then(|crop| crop.at(local));
        let (x0, y0, width, height) = crop_rect(crop, whole.width, whole.height);
        fn offset(plane: &[u8], stride: u32, x: u32, y: u32) -> &[u8] {
            &plane[y as usize * stride as usize + x as usize..]
        }
        let at = |plane, stride, shift: u32| offset(plane, stride, x0 >> shift, y0 >> shift);
        let mut layer = Yuv420 {
            width,
            height,
            planes: [
                at(whole.planes[0], whole.strides[0], 0),
                at(whole.planes[1], whole.strides[1], 1),
                at(whole.planes[2], whole.strides[2], 1),
            ],
            strides: whole.strides,
            alpha: whole
                .alpha
                .map(|(plane, stride)| (at(plane, stride, 0), stride)),
        };
        // The key decides the outline, so it comes before everything
        // that follows the outline.
        if let Some(key) = &clip.chroma_key {
            scratch.keyed.copy_from(&layer);
            look::chroma_key(&mut scratch.keyed, &key_at(key, local));
            layer = scratch.keyed.layer();
        }
        let mut rect = placement(clip.fit, self.scale, self.position, (width, height), size);
        // Picture pixels per canvas pixel at scale 1, for lengths
        // that are set at scale 1 and grow with the picture.
        let unscaled = placement(clip.fit, 1.0, self.position, (width, height), size);
        let density = height as f32 / unscaled.height;
        let radius = radius_at(clip, local);
        if radius > 0.0 {
            let radius = radius as f32 * size.1 as f32 * density;
            // Made again only while the crop or the radius moves.
            let made_for = (width, height, radius.to_bits());
            let entry = scratch.corners.entry(self.slot).or_default();
            if entry.0 != made_for {
                *entry = (
                    made_for,
                    shape::mask(shape::Kind::Rect, width, height, radius),
                );
            }
            layer.alpha = Some(cut(
                layer.alpha,
                &entry.1,
                (width, height),
                &mut scratch.combined,
            ));
        }
        if let Some(mask) = &clip.mask {
            // Made again only while the crop or the mask moves.
            let plane = mask_for(&mut scratch.masks, self.slot, mask, local, (width, height));
            layer.alpha = Some(cut(
                layer.alpha,
                plane,
                (width, height),
                &mut scratch.masked,
            ));
        }
        let look = look_at(clip, local, size.1 as f32 * density);
        if !look.is_neutral() {
            let grown = look::apply(&layer, &look, &mut scratch.looked);
            rect = widened(rect, (width, height), grown);
            layer = scratch.looked.layer();
        }
        let covers = rect == canvas
            && brush.shift == [0.0, 0.0]
            && brush.opacity >= 1.0
            && layer.alpha.is_none()
            && brush.angle == 0.0
            && brush.shadow.is_none()
            && brush.blend == cpu::Blend::Normal;
        if !*cleared && !covers {
            self.background.fill(surface.picture);
        }
        *cleared = true;
        brush.paint(
            surface,
            &layer,
            rect,
            &mut scratch.white,
            &mut scratch.blending,
        );
    }
}

/// A clip's color correction and effects `local` seconds into it, for a
/// picture with `unit` pixels per canvas height at scale 1.
fn look_at(clip: &Clip, local: f64, unit: f32) -> Look<'_> {
    let grade = &clip.grade;
    let effects = &clip.effects;
    // Kept within each setting's range, which an overshooting ease can leave.
    let at = |value: &Animated<f64>, neutral: f64| value.at(local).unwrap_or(neutral) as f32;
    let within = |name: &str, value: &Animated<f64>, neutral: f64| {
        let (low, high, _) = look_range(name);
        value.at(local).unwrap_or(neutral).clamp(low, high) as f32
    };
    let curves = &grade.curves;
    Look {
        tone: Tone {
            curves: Curves {
                master: &curves.master,
                r: &curves.r,
                g: &curves.g,
                b: &curves.b,
            },
            lut: clip.lut.as_deref().map(|cube| Lut {
                three_d: cube.three_d,
                size: cube.size,
                domain: cube.domain,
                table: &cube.table,
            }),
            intensity: grade
                .lut
                .as_ref()
                .map_or(0.0, |lut| at(&lut.intensity, 1.0).clamp(0.0, 1.0)),
        },
        grade: Grade {
            brightness: within("brightness", &grade.brightness, 0.0),
            contrast: within("contrast", &grade.contrast, 1.0),
            gamma: within("gamma", &grade.gamma, 1.0),
            saturation: within("saturation", &grade.saturation, 1.0),
            hue: at(&grade.hue, 0.0),
            temperature: within("temperature", &grade.temperature, 0.0),
            tint: within("tint", &grade.tint, 0.0),
        },
        sharpen: within("sharpen", &effects.sharpen, 0.0),
        vignette: within("vignette", &effects.vignette, 0.0),
        blur: within("blur", &effects.blur, 0.0) * unit,
    }
}

/// `rect`, where a `size` picture is drawn, widened on every side to fit
/// that picture grown by `grown` pixels on each side.
fn widened(rect: Rect, size: (u32, u32), grown: u32) -> Rect {
    if grown == 0 {
        return rect;
    }
    let (dx, dy) = (
        grown as f32 * rect.width / size.0 as f32,
        grown as f32 * rect.height / size.1 as f32,
    );
    Rect {
        x: rect.x - dx,
        y: rect.y - dy,
        width: rect.width + 2.0 * dx,
        height: rect.height + 2.0 * dy,
    }
}

/// The part of a `width`×`height` picture that `crop` selects, as
/// `(x, y, width, height)` in pixels. Edges fall on even pixels so the
/// half-size chroma planes line up.
pub(crate) fn crop_rect(crop: Option<[f64; 4]>, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let Some([x, y, w, h]) = crop else {
        return (0, 0, width, height);
    };
    let even = |fraction: f64, size: u32| {
        (((fraction * size as f64 / 2.0).round() as u32) * 2).min(size & !1)
    };
    let (x0, y0) = (
        even(x, width).min(width.saturating_sub(2)),
        even(y, height).min(height.saturating_sub(2)),
    );
    let (x1, y1) = (
        even(x + w, width).max(x0 + 2),
        even(y + h, height).max(y0 + 2),
    );
    (x0, y0, x1.min(width) - x0, y1.min(height) - y0)
}

/// Where a picture lands on the canvas.
pub(crate) fn placement(
    fit: Fit,
    scale: f32,
    position: [f32; 2],
    source: (u32, u32),
    canvas: (u32, u32),
) -> Rect {
    let (sw, sh) = (source.0 as f32, source.1 as f32);
    let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
    let (width, height) = match fit {
        Fit::Contain => {
            let k = (cw / sw).min(ch / sh);
            (sw * k, sh * k)
        }
        Fit::Cover => {
            let k = (cw / sw).max(ch / sh);
            (sw * k, sh * k)
        }
        Fit::Stretch => (cw, ch),
    };
    centered(width * scale, height * scale, position, canvas)
}

/// A `width`×`height` box centered on `position`.
pub(super) fn centered(width: f32, height: f32, position: [f32; 2], canvas: (u32, u32)) -> Rect {
    let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
    Rect {
        x: (1.0 + position[0]) * cw / 2.0 - width / 2.0,
        y: (1.0 + position[1]) * ch / 2.0 - height / 2.0,
        width,
        height,
    }
}
