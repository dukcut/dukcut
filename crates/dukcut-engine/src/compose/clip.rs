//! How one clip goes onto the canvas: where, how large, turned and faded,
//! with its crop, corners, mask, key, color correction and blend mode.

use anyhow::{Context, Result};
use dukcut_core::project::{Animated, BlendMode, ChromaKey, Frames, LumaKeep, LumaKey};
use dukcut_core::timeline::{Nested, look_range};
use dukcut_core::{Clip, Fit, FrameRate, Media, Playing, Source, Timeline};
use dukcut_render::cpu::{self, Rect, Yuv420Mut};
use dukcut_render::look::{self, Curves, Grade, Look, Lut, Picture, Tone};
use dukcut_render::plane::Projection;
use dukcut_render::{Yuv420, shape};
use std::borrow::Cow;
use std::ops::Range;

use super::blur::{Sample, Sweep};
use super::mask::{cut, mask_for};
use super::region::mosaic_origin;
use super::sprite::{SHARP, enlargement, steps_within};
use super::{Background, Compositor, Group, Scratch, Slot, Surface, UNDER, own_colors};
use crate::interpolate;

/// The buffers a clip's picture is painted with: a plane of white for
/// what it covers, canvases for a blend mode and for a track matte, and
/// for motion blur its moments and their average.
pub(super) struct Easel<'s> {
    white: &'s mut Vec<u8>,
    blending: &'s mut Blending,
    matted: &'s mut Blending,
    exposure: &'s mut cpu::Exposure,
    exposed: &'s mut Picture,
    flipped: &'s mut Picture,
}

macro_rules! easel {
    ($scratch:expr) => {
        Easel {
            white: &mut $scratch.white,
            blending: &mut $scratch.blending,
            matted: &mut $scratch.matted,
            exposure: &mut $scratch.exposure,
            exposed: &mut $scratch.exposed,
            flipped: &mut $scratch.flipped,
        }
    };
}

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
        let canvas = surface.canvas;
        let buf = (surface.picture.width, surface.picture.height);
        let Some(mut placing) = self.pose(at, canvas) else {
            return Ok(());
        };
        // Where its matte lets nothing through, nothing of it shows.
        if let Some(matte) = &at.clip.matte {
            if !self.matte_at(matte, at.frame, buf, canvas, at.shift)? {
                return Ok(());
            }
            placing.matte = Some(std::mem::take(&mut self.scratch.matte_plane));
        }
        let drawn = match &at.clip.source {
            Source::Media(media) => self.draw_media(at, media, &placing, surface, cleared),
            Source::Composition(nested) => {
                self.draw_composition(at, nested, &placing, surface, cleared)
            }
            Source::Text { .. } | Source::Scene(_) | Source::Shape(_) | Source::Visualizer(_) => {
                self.draw_sprite(at, &placing, surface, cleared)
            }
            Source::Adjustment => {
                self.draw_adjustment(&placing, surface, cleared);
                Ok(())
            }
        };
        if let Some(plane) = placing.matte.take() {
            self.scratch.matte_plane = plane;
        }
        drawn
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
        let Sample {
            scale,
            position,
            anchor,
            angle,
            ..
        } = Sample::of(clip.pose_at(local, size));
        // Zero on either axis hides the clip (for an adjustment clip, what is
        // beneath it). Moving, it may show at other moments of the exposure.
        let sweep = Sweep::of(clip, local, fps.frame_time(1).as_secs_f64(), size);
        if (scale[0] == 0.0 || scale[1] == 0.0) && !clip.is_adjustment() && sweep.is_none() {
            return None;
        }
        Some(Placing {
            slot: (at.track, at.index, size.0, size.1),
            clip,
            local,
            fps,
            scale,
            position,
            anchor,
            background: self.background.clone(),
            brush: Brush {
                projection: projection(clip, local, anchor),
                shift: at.shift,
                shadow: shadow_at(clip, scale, opacity, size),
                angle,
                opacity,
                blend: blend_of(clip.blend),
            },
            sweep,
            matte: None,
        })
    }

    /// Draws a clip of a video or a picture: its source frame for this
    /// frame, or a mix of several with `frames: blend` or `flow`.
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
            (self.decoder_threads, self.source_scale),
            at.index,
            media,
            at.busy,
        )?;
        // The motion between source frames is kept by clip; only clips
        // next to this one on its track, in a transition with it, can
        // still need theirs.
        let shutter = footage_shutter(clip, placing.local);
        let follow = clip.frames == Frames::Flow;
        let flow = match (follow && clip.blends_frames()) || shutter > 0 {
            true => {
                let flows = &mut self.scratch.flows;
                flows.retain(|&(track, index), _| {
                    track != at.track || index.abs_diff(at.index) <= 1
                });
                Some(flows.entry((at.track, at.index)).or_default())
            }
            false => None,
        };
        let mut tween = std::mem::take(&mut self.scratch.tween);
        let mut smeared = std::mem::take(&mut self.scratch.smeared);
        let mut making = interpolate::Making {
            mix: &mut self.scratch.mix,
            flow,
            follow,
            shutter,
            smeared: &mut smeared,
        };
        let (reversed, span) = (clip.reversed(), clip.source_frame_span(frame, fps));
        let time = clip.source_time(frame, fps);
        let made = match clip.blends_frames() {
            true => interpolate::blend(reader, reversed, span, &mut making, &mut tween),
            false => Ok(false),
        }
        .and_then(|mixed| match mixed {
            true => Ok(true),
            false => interpolate::smeared(reader, reversed, time, span, &mut making, &mut tween),
        })
        .with_context(|| format!("clip {}", clip.id));
        // Opening the reader, if it was opened for this frame, counts too.
        self.spent.decoding += reader.take_busy();
        if let Ok(true) = made {
            placing.place(&tween.layer(), surface, cleared, &mut self.scratch);
        }
        self.scratch.tween = tween;
        self.scratch.smeared = smeared;
        // Otherwise it is one source frame as it is, shown below.
        if made? {
            return Ok(());
        }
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
        self.spent.decoding += reader.take_busy();
        Ok(())
    }

    /// Draws a clip that plays a composition: its clips straight onto the
    /// canvas when it shows the composition as it is, or else drawn apart,
    /// on a canvas that remembers what they cover, and put on as one
    /// picture with transparency. Shown larger than that canvas, it is
    /// drawn on one enlarged as a sprite's is (see `sprite::steps`), so
    /// that its text and shapes are drawn, and its media read, for the size
    /// they are shown at rather than enlarged with the whole. That canvas
    /// is held to the compositor's budget, and what it holds is drawn
    /// within what it leaves, so compositions inside compositions are
    /// enlarged no more than one would be.
    fn draw_composition(
        &mut self,
        at: ClipAt<'a>,
        nested: &'a Nested,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        let clip = at.clip;
        let size = composition_canvas(nested, surface.canvas);
        let inside = nested.frame_at(at.frame, clip.start_frame);
        let key = (at.track, at.index);
        let mut group = self.groups.remove(&key).unwrap_or_else(|| {
            Box::new(Group {
                compositor: Compositor {
                    background: self.background.clone(),
                    decoder_threads: self.decoder_threads,
                    source_scale: self.source_scale,
                    layers: self.layers.clone(),
                    ..Compositor::new(&nested.timeline)
                },
                picture: Default::default(),
                cover: Default::default(),
            })
        });
        let untouched = placing.untouched(nested);
        let shown = match untouched {
            true => 1.0,
            false => placing.shown_larger(size),
        };
        // A variant is drawn at its own size unless asked to be sharp.
        let steps = match untouched || (nested.fitted && !nested.sharp) {
            true => 0,
            false => steps_within(shown, self.budget),
        };
        group.compositor.budget = self.budget / 2f32.powi(steps);
        let drawn = match untouched {
            true => group.compositor.draw_on(inside, surface, cleared, at.shift),
            false => {
                let canvas = match steps {
                    0 => size,
                    _ => {
                        let by = enlargement(steps);
                        // Even, for the half-size color planes.
                        let even = |side: u32| (side as f32 * by / 2.0).round() as u32 * 2;
                        (even(size.0), even(size.1))
                    }
                };
                let dest = (surface.picture.width, surface.picture.height);
                if (steps > 0 || nested.fitted || shown > SHARP)
                    && placing.can_window()
                    && !has_full_canvas_clip(&nested.timeline, inside)
                {
                    match placing.visible_window(size, canvas, dest) {
                        None => Ok(()),
                        Some(window) if window != (0, 0, canvas.0, canvas.1) => {
                            group.draw_window(inside, canvas, window).map(|part| {
                                placing.place_window(
                                    &part,
                                    window,
                                    canvas,
                                    size,
                                    surface,
                                    cleared,
                                    &mut self.scratch,
                                )
                            })
                        }
                        Some(_) => group.draw(inside, canvas).map(|whole| {
                            placing.place_as(&whole, size, surface, cleared, &mut self.scratch)
                        }),
                    }
                } else {
                    group.draw(inside, canvas).map(|whole| {
                        placing.place_as(&whole, size, surface, cleared, &mut self.scratch)
                    })
                }
            }
        };
        // The composition's sources are read for this compositor's frames.
        self.spent.decoding += std::mem::take(&mut group.compositor.spent.decoding);
        self.groups.insert(key, group);
        drawn.with_context(|| format!("clip {}", clip.id))
    }

    /// Draws a text, shape or visualizer clip: its sprite, masked and with
    /// its color correction and effects.
    fn draw_sprite(
        &mut self,
        at: ClipAt<'a>,
        placing: &Placing<'_>,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
    ) -> Result<()> {
        let (clip, local, slot) = (at.clip, placing.local, placing.slot);
        let size = (slot.2, slot.3);
        // Drawn for a canvas as much larger as it is shown (including any
        // internal scale from `text.animate` or `karaoke.active_scale`), so
        // that it is not enlarged where it is placed.
        let scale = placing.largest() * super::sprite::inner_scale(clip, at.frame, placing.fps);
        let canvas = self.sprite_canvas(at, scale, size)?;
        self.refresh_sprite(at, local, size, canvas)?;
        let sprite = &self.sprites[&slot].1;
        let anchor = self.anchors.get(&slot).copied().unwrap_or(0.0);
        self.background.fill_first(surface.picture, cleared);
        let mut layer = sprite.layer();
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
        // Sprites are drawn at the scale of the canvas they are drawn for.
        let curves = curves_at(clip, local);
        let mut look = look_at(clip, &curves, local, placing.fps, canvas.1 as f32);
        let picture = (sprite.width, sprite.height);
        look.pixelate.origin = mosaic_origin(clip.mask.as_ref(), local, picture);
        let mut grown = 0;
        if !look.is_neutral() {
            grown = look::apply(&layer, &look, &mut scratch.looked);
            layer = scratch.looked.layer();
        }
        // Placed on that canvas, then brought back to this one, pivoted about
        // the unscaled box's `anchor`.
        let base_rect = onto(
            super::sprite::placed(clip, sprite, anchor, [1.0, 1.0], [0.0, 0.0], local, canvas),
            canvas,
            size,
        );
        let base = [base_rect.width, base_rect.height];
        let rect_at = |sample: Sample| {
            let rect = super::sprite::placed(
                clip,
                sprite,
                anchor,
                sample.scale,
                sample.position,
                local,
                canvas,
            );
            let rect = widened(
                onto(rect, canvas, size),
                (sprite.width, sprite.height),
                grown,
            );
            anchored(rect, base, sample.scale, sample.anchor, sample.angle)
        };
        let samples = placing.samples(rect_at);
        placing.paint(surface, &layer, rect_at, samples, easel!(scratch));
        Ok(())
    }
}

pub(super) fn projection(clip: &Clip, local: f64, anchor: [f32; 2]) -> Option<Projection> {
    let plane = clip.plane.as_ref()?;
    let camera = &plane.camera;
    let pose = camera.sample(local)?;
    let degrees = |v: f64| v.to_radians() as f32;
    Some(Projection {
        tilt: plane.tilt.at(local)?.map(degrees),
        camera_tilt: pose.tilt.map(degrees),
        camera_xy: pose.position.map(|n| n as f32),
        distance: (1.0 + plane.depth.at(local)? - pose.depth) as f32,
        near: camera.near as f32,
        focal: 0.5 / (degrees(pose.fov) * 0.5).tan(),
        anchor,
    })
}

// Estimate the scale at the plane center. The existing sprite and composition
// budgets still limit raster size when the camera moves close.
fn magnification(clip: &Clip, local: f64) -> f32 {
    projection(clip, local, [0.; 2])
        .map_or(1., |p| (p.focal / p.distance.max(p.near)).clamp(1., 4.))
}

/// The largest axis magnitude a clip at `scale` is shown at during its frame,
/// when the shutter of its motion blur `sweep`s it along.
fn largest(scale: [f32; 2], sweep: Option<&Sweep>) -> f32 {
    let here = scale[0].abs().max(scale[1].abs());
    sweep.map_or(here, |sweep| sweep.largest().max(here))
}

/// Whether `clip`, of a timeline at `fps` drawn on a canvas of `size`, is
/// shown more than [`SHARP`] times the size it is drawn at during any of
/// `frames`, so that a text, shape or visualizer has its sprite drawn for
/// a larger canvas then, and a composition its canvas.
pub(crate) fn drawn_larger(
    clip: &Clip,
    fps: FrameRate,
    frames: Range<i64>,
    size: (u32, u32),
) -> bool {
    let composition = match &clip.source {
        Source::Composition(nested) if nested.fitted && !nested.sharp => return false,
        Source::Composition(nested) => Some(composition_canvas(nested, size)),
        Source::Text { .. } | Source::Scene(_) | Source::Shape(_) | Source::Visualizer(_) => None,
        Source::Media(_) | Source::Adjustment => return false,
    };
    frames.into_iter().any(|frame| {
        let local = clip.local_seconds(frame, fps);
        let scale = Sample::of(clip.pose_at(local, size)).scale;
        let sweep = Sweep::of(clip, local, fps.frame_time(1).as_secs_f64(), size);
        let max_scale = largest(scale, sweep.as_ref()) * magnification(clip, local);
        match composition {
            Some(canvas) => shown_larger(clip, [max_scale, max_scale], local, canvas, size) > SHARP,
            None => max_scale * super::sprite::inner_scale(clip, frame, fps) > SHARP,
        }
    })
}

/// The canvas the composition `nested` is drawn on, played on a canvas of
/// `size`, before it is drawn larger: that one, or for a variant the
/// project's own, which it then fits.
fn composition_canvas(nested: &Nested, size: (u32, u32)) -> (u32, u32) {
    match nested.fitted {
        true => (nested.timeline.width, nested.timeline.height),
        false => size,
    }
}

/// How many times larger than its own pixels the picture of the
/// composition `clip` plays, drawn on a canvas of `canvas`, is shown on
/// one of `size` at `scale`, `local` seconds into the clip: its scale, and
/// as much more as its crop and fit enlarge it.
fn shown_larger(
    clip: &Clip,
    scale: [f32; 2],
    local: f64,
    canvas: (u32, u32),
    size: (u32, u32),
) -> f32 {
    let crop = clip.crop.as_ref().and_then(|crop| crop.at(local));
    let (_, _, width, height) = crop_rect(crop, canvas.0, canvas.1);
    let rect = placement(clip.fit, scale, [0.0, 0.0], (width, height), size);
    (rect.width / width as f32).max(rect.height / height as f32)
}

/// How one clip's layer goes onto the canvas.
#[derive(Clone, Copy)]
pub(super) struct Brush {
    projection: Option<Projection>,
    /// Pixels the layer is moved by.
    shift: [f32; 2],
    shadow: Option<cpu::Shadow>,
    /// Radians clockwise.
    pub(super) angle: f32,
    pub(super) opacity: f32,
    /// How the layer combines with what is beneath it.
    blend: cpu::Blend,
}

impl Brush {
    /// Paints `layer` over `rect` (before the brush's shift) of what
    /// `surface` holds; with a `matte`, a plane of how much it lets
    /// through for each pixel of the canvas, only through it, drawn by
    /// itself first on the canvas that comes with it.
    fn paint(
        &self,
        surface: &mut Surface<'_, '_>,
        layer: &Yuv420<'_>,
        rect: Rect,
        white: &mut Vec<u8>,
        blending: &mut Blending,
        matte: Option<(&[u8], &mut Blending)>,
    ) {
        if let Some(projection) = self.projection {
            let size = (surface.picture.width, surface.picture.height);
            if let Some((sprite, placed)) = projection.project(layer, rect, self.angle, size) {
                let flat = Brush {
                    projection: None,
                    angle: 0.0,
                    ..*self
                };
                flat.paint(surface, &sprite.layer(), placed, white, blending, matte);
            }
            return;
        }
        let rect = Rect {
            x: rect.x + self.shift[0],
            y: rect.y + self.shift[1],
            ..rect
        };
        if let Some((plane, matted)) = matte {
            // Placed, turned and faded by itself over nothing, the layer
            // as it lands on the canvas; the matte then takes away from
            // what it covers, and that goes on with the shadow it now
            // casts and the blend mode.
            let size = (surface.picture.width, surface.picture.height);
            {
                let solid = solid(white, layer);
                let (mut picture, mut covered) = matted.canvases(size);
                self.draw(&mut picture, layer, rect, None);
                self.draw(&mut covered, &solid, rect, None);
            }
            own_colors(&mut matted.picture, &matted.cover);
            for (cover, &through) in matted.cover[0].iter_mut().zip(plane) {
                *cover = ((*cover as u32 * through as u32 + 127) / 255) as u8;
            }
            let whole = Brush {
                shift: [0.0; 2],
                angle: 0.0,
                opacity: 1.0,
                ..*self
            };
            let canvas = Rect {
                x: 0.0,
                y: 0.0,
                width: size.0 as f32,
                height: size.1 as f32,
            };
            whole.paint(surface, &matted.layer(), canvas, white, blending, None);
            return;
        }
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
    pub(super) picture: [Vec<u8>; 3],
    pub(super) cover: [Vec<u8>; 3],
}

impl Blending {
    /// Both canvases, cleared: black, and nothing covered.
    pub(super) fn canvases(
        &mut self,
        (width, height): (u32, u32),
    ) -> (Yuv420Mut<'_>, Yuv420Mut<'_>) {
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

/// The shadow `clip` casts at `scale` and `opacity` on a canvas of `size`:
/// its lengths are set at scale 1, like `radius`.
fn shadow_at(clip: &Clip, scale: [f32; 2], opacity: f32, size: (u32, u32)) -> Option<cpu::Shadow> {
    clip.shadow.as_ref().map(|shadow| {
        let unit = size.1 as f32 * scale[0].abs().max(scale[1].abs());
        cpu::Shadow {
            color: cpu::rgb_to_yuv709(shadow.color.0),
            opacity: shadow.opacity as f32 * opacity,
            offset: shadow.offset.map(|v| v as f32 * unit),
            blur: shadow.blur as f32 * unit,
        }
    })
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

/// The shutter of the motion blur of a clip's footage `local` seconds into
/// it, in 256ths of an output frame; 0 when it does not blur its footage.
fn footage_shutter(clip: &Clip, local: f64) -> u32 {
    match (clip.blurs_footage(), &clip.motion_blur) {
        (true, Some(blur)) => (blur.shutter_at(local) * 256.0).round() as u32,
        _ => 0,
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

/// A clip's luma key `local` seconds into it.
fn luma_key_at(key: &LumaKey, local: f64) -> look::LumaKey {
    let at = |value: &Animated<f64>, default: f64| {
        value.at(local).unwrap_or(default).clamp(0.0, 1.0) as f32
    };
    look::LumaKey {
        keep_dark: key.keep == LumaKeep::Dark,
        threshold: at(&key.threshold, 0.1),
        softness: at(&key.softness, 0.2),
        unmultiply: key.unmultiply,
    }
}

/// Where and how one clip's picture goes onto the canvas.
pub(super) struct Placing<'c> {
    pub(super) slot: Slot,
    pub(super) clip: &'c Clip,
    /// Seconds into the clip.
    pub(super) local: f64,
    /// The frame rate of the timeline it is on.
    pub(super) fps: FrameRate,
    pub(super) scale: [f32; 2],
    pub(super) position: [f32; 2],
    pub(super) anchor: [f32; 2],
    background: Background,
    pub(super) brush: Brush,
    /// How it moves while the shutter of its motion blur is open, if it does.
    pub(super) sweep: Option<Sweep>,
    /// How much its track matte lets through, for each pixel of the
    /// canvas, if it has one.
    pub(super) matte: Option<Vec<u8>>,
}

impl Placing<'_> {
    fn sample(&self) -> Sample {
        Sample {
            scale: self.scale,
            position: self.position,
            anchor: self.anchor,
            angle: self.brush.angle,
            projection: self.brush.projection,
        }
    }

    /// The largest axis scale the clip is shown at during its frame: at the
    /// frame's time, and while the shutter of its motion blur is open.
    pub(super) fn largest(&self) -> f32 {
        largest(self.scale, self.sweep.as_ref()) * magnification(self.clip, self.local)
    }

    /// For a clip that plays a composition drawn on a canvas of `canvas`,
    /// how many times larger than that the composition's picture is shown
    /// during its frame (see [`shown_larger`]).
    fn shown_larger(&self, canvas: (u32, u32)) -> f32 {
        let size = (self.slot.2, self.slot.3);
        let max_scale = self.largest();
        shown_larger(self.clip, [max_scale, max_scale], self.local, canvas, size)
    }

    /// The moments of the exposure to draw the clip's picture at, placed
    /// over `rect_at` for a `Sample`: `None` to draw it once, as it is at
    /// the frame's time.
    pub(super) fn samples(&self, rect_at: impl Fn(Sample) -> Rect) -> Option<Vec<Sample>> {
        self.sweep.as_ref()?.samples(self.clip, rect_at)
    }

    /// Paints `layer` placed over `rect_at` for the clip's pose, with its
    /// brush, over what `surface` holds: drawn once, or with `samples`, at
    /// each of those moments and averaged, by itself, before it goes on as
    /// one picture with the clip's blend mode. A shadow is part of that
    /// picture. Negative scale axes mirror `layer` via `easel.flipped`.
    fn paint(
        &self,
        surface: &mut Surface<'_, '_>,
        layer: &Yuv420<'_>,
        rect_at: impl Fn(Sample) -> Rect,
        samples: Option<Vec<Sample>>,
        easel: Easel<'_>,
    ) {
        let brush = &self.brush;
        let Easel {
            white,
            blending,
            matted,
            exposure,
            exposed,
            flipped,
        } = easel;
        let matte = self.matte.as_deref().map(|plane| (plane, matted));
        let Some(samples) = samples else {
            let sample = self.sample();
            if !sample.visible() {
                return;
            }
            let rect = rect_at(sample);
            if sample.scale[0] < 0.0 || sample.scale[1] < 0.0 {
                flipped.flip_from(layer, sample.scale[0] < 0.0, sample.scale[1] < 0.0);
                brush.paint(surface, &flipped.layer(), rect, white, blending, matte);
            } else {
                brush.paint(surface, layer, rect, white, blending, matte);
            }
            return;
        };
        let canvas_size = (self.slot.2, self.slot.3);
        let buf = (surface.picture.width, surface.picture.height);
        exposure.start(buf.0, buf.1);
        for sample in samples {
            let (mut picture, mut cover) = exposure.moment();
            if !sample.visible() {
                continue;
            }
            let moment = Brush {
                projection: sample.projection,
                shadow: shadow_at(self.clip, sample.scale, brush.opacity, canvas_size),
                angle: sample.angle,
                blend: cpu::Blend::Normal,
                ..*brush
            };
            let mut alone = Surface {
                picture: &mut picture,
                cover: Some(&mut cover),
                canvas: canvas_size,
            };
            let rect = rect_at(sample);
            if sample.scale[0] < 0.0 || sample.scale[1] < 0.0 {
                flipped.flip_from(layer, sample.scale[0] < 0.0, sample.scale[1] < 0.0);
                moment.paint(&mut alone, &flipped.layer(), rect, white, blending, None);
            } else {
                moment.paint(&mut alone, layer, rect, white, blending, None);
            }
        }
        exposure.finish(exposed);
        let whole = Brush {
            shift: [0.0; 2],
            shadow: None,
            projection: None,
            angle: 0.0,
            opacity: 1.0,
            blend: brush.blend,
        };
        let canvas = Rect {
            x: 0.0,
            y: 0.0,
            width: buf.0 as f32,
            height: buf.1 as f32,
        };
        whole.paint(surface, &exposed.layer(), canvas, white, blending, matte);
    }

    /// Whether the clip shows the composition `nested` exactly as it is,
    /// so that its clips can go straight onto the canvas.
    fn untouched(&self, nested: &Nested) -> bool {
        let (clip, brush) = (self.clip, &self.brush);
        let size = (self.slot.2, self.slot.3);
        let base = [size.0 as f32, size.1 as f32];
        let still = self
            .samples(|sample| {
                let rect = placement(clip.fit, sample.scale, sample.position, size, size);
                anchored(rect, base, sample.scale, sample.anchor, sample.angle)
            })
            .is_none();
        still
            && clip.plane.is_none()
            && !nested.fitted
            && self.scale == [1.0, 1.0]
            && self.position == [0.0, 0.0]
            && brush.angle == 0.0
            && brush.opacity >= 1.0
            && brush.shadow.is_none()
            && clip.crop.is_none()
            && radius_at(clip, self.local) <= 0.0
            && clip.mask.is_none()
            && look_at(clip, &curves_at(clip, self.local), self.local, self.fps, 1.0).is_neutral()
            && clip.chroma_key.is_none()
            && clip.luma_key.is_none()
            && clip.matte.is_none()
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
        self.place_as(
            whole,
            (whole.width, whole.height),
            surface,
            cleared,
            scratch,
        );
    }

    /// [`Self::place`] for a `whole` picture that stands for one of size
    /// `natural`: a composition drawn for a larger canvas lands where it
    /// would drawn at its own, and its lengths grow with its pixels.
    fn place_as(
        &self,
        whole: &Yuv420<'_>,
        natural: (u32, u32),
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
        let (_, _, w, h) = crop_rect(crop, natural.0, natural.1);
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
        if clip.chroma_key.is_some() || clip.luma_key.is_some() {
            scratch.keyed.copy_from(&layer);
            if let Some(key) = &clip.chroma_key {
                look::chroma_key(&mut scratch.keyed, &key_at(key, local));
            }
            if let Some(key) = &clip.luma_key {
                look::luma_key(&mut scratch.keyed, &luma_key_at(key, local));
            }
            layer = scratch.keyed.layer();
        }
        let fit = clip.fit;
        // Picture pixels per canvas pixel at scale 1, for lengths
        // that are set at scale 1 and grow with the picture.
        let unscaled = placement(fit, [1.0, 1.0], self.position, (w, h), size);
        let base = [unscaled.width, unscaled.height];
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
        let curves = curves_at(clip, local);
        let mut look = look_at(clip, &curves, local, self.fps, size.1 as f32 * density);
        look.pixelate.origin = mosaic_origin(clip.mask.as_ref(), local, (width, height));
        let mut grown = 0;
        if !look.is_neutral() {
            grown = look::apply(&layer, &look, &mut scratch.looked);
            layer = scratch.looked.layer();
        }
        let rect_at = |sample: Sample| {
            let rect = placement(fit, sample.scale, sample.position, (w, h), size);
            let rect = anchored(rect, base, sample.scale, sample.anchor, sample.angle);
            widened(rect, (width, height), grown)
        };
        let samples = self.samples(rect_at);
        let covers = clip.plane.is_none()
            && rect_at(self.sample()) == canvas
            && samples.is_none()
            && brush.shift == [0.0, 0.0]
            && brush.opacity >= 1.0
            && layer.alpha.is_none()
            && brush.angle == 0.0
            && brush.shadow.is_none()
            && brush.blend == cpu::Blend::Normal
            && self.matte.is_none();
        if !*cleared && !covers {
            self.background.fill(surface.picture);
        }
        *cleared = true;
        self.paint(surface, &layer, rect_at, samples, easel!(scratch));
    }

    /// Whether only the visible sub-window of this composition needs to be
    /// drawn: true when nothing on the outer clip reads pixels outside the
    /// visible region, flips an axis, or depends on full-frame coordinates.
    fn can_window(&self) -> bool {
        let clip = self.clip;
        if clip.plane.is_some()
            || self.brush.shadow.is_some()
            || radius_at(clip, self.local) > 0.0
            || clip.mask.is_some()
            || self.scale[0] <= 0.0
            || self.scale[1] <= 0.0
            || self.sweep.as_ref().is_some_and(|sweep| {
                sweep
                    .probes()
                    .iter()
                    .any(|p| p.scale[0] <= 0.0 || p.scale[1] <= 0.0)
            })
        {
            return false;
        }
        let curves = curves_at(clip, self.local);
        let look = look_at(clip, &curves, self.local, self.fps, 1.0);
        !look_is_spatial(&look)
    }

    /// The even-aligned sub-window `(x, y, width, height)` of `canvas`
    /// (standing for `natural`) that lands on the `dest` destination buffer,
    /// intersected with the clip's crop and padded for bilinear/chroma
    /// sampling. `None` when the composition lies completely outside `dest`.
    fn visible_window(
        &self,
        natural: (u32, u32),
        canvas: (u32, u32),
        dest: (u32, u32),
    ) -> Option<(u32, u32, u32, u32)> {
        let clip = self.clip;
        let out_canvas = (self.slot.2, self.slot.3);
        let crop = clip.crop.as_ref().and_then(|crop| crop.at(self.local));
        let (cx0, cy0, cw, ch) = crop_rect(crop, canvas.0, canvas.1);
        let (_, _, nat_w, nat_h) = crop_rect(crop, natural.0, natural.1);
        let unscaled = placement(clip.fit, [1.0, 1.0], [0.0, 0.0], (nat_w, nat_h), out_canvas);
        let base = [unscaled.width, unscaled.height];
        let single = [self.sample()];
        let samples: &[Sample] = match &self.sweep {
            Some(sweep) => sweep.probes(),
            None => &single,
        };
        let [sx, sy] = self.brush.shift;
        let corners = [
            [-sx, -sy],
            [dest.0 as f32 - sx, -sy],
            [-sx, dest.1 as f32 - sy],
            [dest.0 as f32 - sx, dest.1 as f32 - sy],
        ];
        let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
        let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut any = false;
        for &sample in samples {
            if !sample.visible() {
                continue;
            }
            let full = anchored(
                placement(
                    clip.fit,
                    sample.scale,
                    sample.position,
                    (nat_w, nat_h),
                    out_canvas,
                ),
                base,
                sample.scale,
                sample.anchor,
                sample.angle,
            );
            if full.width <= 0.0 || full.height <= 0.0 {
                continue;
            }
            any = true;
            let (fcx, fcy) = (full.x + full.width / 2.0, full.y + full.height / 2.0);
            let (sin, cos) = sample.angle.sin_cos();
            for [ox, oy] in corners {
                let (dx, dy) = (ox - fcx, oy - fcy);
                let u = dx * cos + dy * sin;
                let v = -dx * sin + dy * cos;
                let px = cx0 as f32 + (u / full.width + 0.5) * cw as f32;
                let py = cy0 as f32 + (v / full.height + 0.5) * ch as f32;
                min_x = min_x.min(px);
                max_x = max_x.max(px);
                min_y = min_y.min(py);
                max_y = max_y.max(py);
            }
        }
        if !any {
            return None;
        }
        // Pad by 4 px for bilinear luma + chroma taps and turned edge AA, then
        // clamp to the cropped composition and align outward to even pixels.
        let pad = 4.0;
        let (cx1, cy1) = (cx0 + cw, cy0 + ch);
        let x0 = ((min_x - pad).floor().max(cx0 as f32) as u32) & !1;
        let y0 = ((min_y - pad).floor().max(cy0 as f32) as u32) & !1;
        let x1 = (((max_x + pad).ceil().min(cx1 as f32).max(0.0) as u32).div_ceil(2) * 2).min(cx1);
        let y1 = (((max_y + pad).ceil().min(cy1 as f32).max(0.0) as u32).div_ceil(2) * 2).min(cy1);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1 - x0, y1 - y0))
    }

    /// Places a visible sub-window `window` of a composition drawn for
    /// `full_canvas` (standing for `natural`) onto `surface`, matching
    /// [`Self::place_as`] on the full picture.
    #[allow(clippy::too_many_arguments)]
    fn place_window(
        &self,
        part: &Yuv420<'_>,
        window: (u32, u32, u32, u32),
        full_canvas: (u32, u32),
        natural: (u32, u32),
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        scratch: &mut Scratch,
    ) {
        let (clip, local) = (self.clip, self.local);
        let size = (self.slot.2, self.slot.3);
        let crop = clip.crop.as_ref().and_then(|crop| crop.at(local));
        let crop_full = crop_rect(crop, full_canvas.0, full_canvas.1);
        let (_, _, nat_w, nat_h) = crop_rect(crop, natural.0, natural.1);
        let unscaled = placement(clip.fit, [1.0, 1.0], [0.0, 0.0], (nat_w, nat_h), size);
        let base = [unscaled.width, unscaled.height];
        let mut layer = Yuv420 {
            width: part.width,
            height: part.height,
            planes: part.planes,
            strides: part.strides,
            alpha: part.alpha,
        };
        if clip.chroma_key.is_some() || clip.luma_key.is_some() {
            scratch.keyed.copy_from(&layer);
            if let Some(key) = &clip.chroma_key {
                look::chroma_key(&mut scratch.keyed, &key_at(key, local));
            }
            if let Some(key) = &clip.luma_key {
                look::luma_key(&mut scratch.keyed, &luma_key_at(key, local));
            }
            layer = scratch.keyed.layer();
        }
        let curves = curves_at(clip, local);
        let look = look_at(clip, &curves, local, self.fps, 1.0);
        if !look.is_neutral() {
            look::apply(&layer, &look, &mut scratch.looked);
            layer = scratch.looked.layer();
        }
        let fit = clip.fit;
        let full_at = |sample: Sample| {
            let rect = placement(fit, sample.scale, sample.position, (nat_w, nat_h), size);
            anchored(rect, base, sample.scale, sample.anchor, sample.angle)
        };
        let samples = self.samples(full_at);
        self.background.fill_first(surface.picture, cleared);
        self.paint(
            surface,
            &layer,
            |sample| sub_rect(full_at(sample), crop_full, window, sample.angle),
            samples,
            easel!(scratch),
        );
    }
}

/// Maps `window` inside `crop` onto the sub-rectangle of `full` rotated
/// clockwise by `angle` about `full`'s center.
fn sub_rect(
    full: Rect,
    (cx0, cy0, cw, ch): (u32, u32, u32, u32),
    (wx, wy, ww, wh): (u32, u32, u32, u32),
    angle: f32,
) -> Rect {
    let (u0, v0) = ((wx - cx0) as f32 / cw as f32, (wy - cy0) as f32 / ch as f32);
    let (du, dv) = (ww as f32 / cw as f32, wh as f32 / ch as f32);
    let (sub_w, sub_h) = (du * full.width, dv * full.height);
    if angle == 0.0 {
        return Rect {
            x: full.x + u0 * full.width,
            y: full.y + v0 * full.height,
            width: sub_w,
            height: sub_h,
        };
    }
    let dx = (u0 + du / 2.0 - 0.5) * full.width;
    let dy = (v0 + dv / 2.0 - 0.5) * full.height;
    let (sin, cos) = angle.sin_cos();
    let cx = full.x + full.width / 2.0 + dx * cos - dy * sin;
    let cy = full.y + full.height / 2.0 + dx * sin + dy * cos;
    Rect {
        x: cx - sub_w / 2.0,
        y: cy - sub_h / 2.0,
        width: sub_w,
        height: sub_h,
    }
}

/// Whether `look` reads neighbouring pixels or depends on pixel coordinates
/// within the full frame (unlike per-pixel `grade` and `tone`).
fn look_is_spatial(look: &Look<'_>) -> bool {
    look.lens != 0.0
        || look.displace.amount != 0.0
        || look.rgb_split.distance != 0.0
        || look.sharpen != 0.0
        || look.glow.amount != 0.0
        || look.vignette != 0.0
        || look.blur != 0.0
        || look.directional_blur.length != 0.0
        || look.zoom_blur.amount != 0.0
        || look.spin_blur.angle != 0.0
        || look.pixelate.size != 0.0
        || look.glitch.amount != 0.0
        || look.scan_lines.amount != 0.0
        || look.grain.amount != 0.0
}

/// Whether `timeline` at `frame` has any active transition or adjustment clip
/// (including inside nested compositions) that reads the whole canvas.
fn has_full_canvas_clip(timeline: &Timeline, frame: i64) -> bool {
    for track in &timeline.tracks {
        match track.playing(frame) {
            None => {}
            Some(Playing::Transition { .. }) => return true,
            Some(Playing::Clip(_, clip)) if clip.plane.is_some() => return true,
            Some(Playing::Clip(_, clip)) => match &clip.source {
                Source::Adjustment => return true,
                Source::Composition(nested) => {
                    let inside = nested.frame_at(frame, clip.start_frame);
                    if has_full_canvas_clip(&nested.timeline, inside) {
                        return true;
                    }
                }
                _ => {}
            },
        }
    }
    false
}

/// The points of a clip's curves `local` seconds into it, `master`, `r`,
/// `g` and `b`: borrowed from the clip when they do not move, so a fixed
/// curve costs what it did before curves could be animated.
pub(super) fn curves_at(clip: &Clip, local: f64) -> [Cow<'_, [[f64; 2]]>; 4] {
    clip.grade.curves.all().map(|(_, curve)| match curve {
        Animated::Fixed(points) => Cow::Borrowed(points.as_slice()),
        keys => Cow::Owned(keys.at(local).unwrap_or_default()),
    })
}

/// A clip's color correction and effects `local` seconds into it, with
/// its `curves` as [`curves_at`] gives them, for a picture with `unit`
/// pixels per canvas height at scale 1, on a timeline at `fps`: its grain
/// and glitch change with the frame of the clip.
pub(super) fn look_at<'a>(
    clip: &'a Clip,
    curves: &'a [Cow<'a, [[f64; 2]]>; 4],
    local: f64,
    fps: FrameRate,
    unit: f32,
) -> Look<'a> {
    let grade = &clip.grade;
    let effects = &clip.effects;
    // Kept within each setting's range, which an overshooting ease can leave.
    let at = |value: &Animated<f64>, neutral: f64| value.at(local).unwrap_or(neutral) as f32;
    let within = |name: &str, value: &Animated<f64>, neutral: f64| {
        let (low, high, _) = look_range(name);
        value.at(local).unwrap_or(neutral).clamp(low, high) as f32
    };
    let [master, r, g, b] = curves;
    Look {
        tone: Tone {
            curves: Curves { master, r, g, b },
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
        lens: within("lens", &effects.lens, 0.0),
        displace: effects
            .displace
            .as_ref()
            .map_or_else(Default::default, |displace| {
                let (pattern, evolution) = displace.sample_at(local, fps);
                look::Displace {
                    amount: within("displace/amount", &displace.amount, 0.0) * unit,
                    size: within("displace/size", &displace.size, 0.06) * unit,
                    seed: displace.seed,
                    pattern,
                    evolution,
                }
            }),
        rgb_split: effects
            .rgb_split
            .as_ref()
            .map_or_else(Default::default, |split| look::Split {
                distance: within("rgb_split/amount", &split.amount, 0.0) * unit,
                angle: at(&split.angle, 0.0),
            }),
        sharpen: within("sharpen", &effects.sharpen, 0.0),
        glow: effects
            .glow
            .as_ref()
            .map_or_else(Default::default, |glow| look::Glow {
                amount: within("glow/amount", &glow.amount, 0.0),
                radius: within("glow/radius", &glow.radius, 0.0) * unit,
                threshold: within("glow/threshold", &glow.threshold, 1.0),
            }),
        vignette: within("vignette", &effects.vignette, 0.0),
        blur: within("blur", &effects.blur, 0.0) * unit,
        directional_blur: (effects.directional_blur.as_ref()).map_or_else(
            Default::default,
            |blur| look::Streak {
                length: within("directional_blur/amount", &blur.amount, 0.0) * unit,
                angle: at(&blur.angle, 0.0),
            },
        ),
        zoom_blur: effects
            .zoom_blur
            .as_ref()
            .map_or_else(Default::default, |blur| look::Zoom {
                amount: within("zoom_blur/amount", &blur.amount, 0.0),
                center: center_at(&blur.center, local),
            }),
        spin_blur: effects
            .spin_blur
            .as_ref()
            .map_or_else(Default::default, |blur| look::Spin {
                angle: within("spin_blur/angle", &blur.angle, 0.0),
                center: center_at(&blur.center, local),
            }),
        // Laid out from where the caller says; see `region::mosaic_origin`.
        pixelate: look::Pixelate {
            size: within("pixelate", &effects.pixelate, 0.0) * unit,
            origin: [0.0; 2],
        },
        posterize: (effects.posterize.as_ref()).map_or_else(Default::default, |p| {
            look::Posterize {
                levels: within("posterize/levels", &p.levels, 6.0),
                softness: within("posterize/softness", &p.softness, 0.0),
                amount: within("posterize/amount", &p.amount, 1.0),
            }
        }),
        glitch: (effects.glitch.as_ref()).map_or_else(Default::default, |glitch| look::Glitch {
            amount: within("glitch/amount", &glitch.amount, 0.0),
            split: within("glitch/split", &glitch.split, 0.0),
            blocks: within("glitch/blocks", &glitch.blocks, 0.0),
            unit,
            seed: glitch.seed,
            pattern: glitch.pattern_at(local, fps),
        }),
        scan_lines: look::ScanLines {
            amount: within("scan_lines", &effects.scan_lines, 0.0),
            unit,
        },
        grain: (effects.grain.as_ref()).map_or_else(Default::default, |grain| look::Grain {
            amount: within("grain/amount", &grain.amount, 0.0),
            size: within("grain/size", &grain.size, 0.0) * unit,
            chroma: within("grain/chroma", &grain.chroma, 0.0),
            response: within("grain/response", &grain.response, 0.0),
            seed: grain.seed,
            frame: grain.frame_at(local, fps),
        }),
    }
}

/// A zoom or spin blur's center `local` seconds into its clip, kept inside
/// the picture.
fn center_at(center: &Animated<[f64; 2]>, local: f64) -> [f32; 2] {
    center
        .at(local)
        .unwrap_or([0.0, 0.0])
        .map(|v| v.clamp(-1.0, 1.0) as f32)
}

/// `rect` on a canvas of size `from`, at the same place on one of size `to`.
fn onto(rect: Rect, from: (u32, u32), to: (u32, u32)) -> Rect {
    if from == to {
        return rect;
    }
    let (x, y) = (to.0 as f32 / from.0 as f32, to.1 as f32 / from.1 as f32);
    Rect {
        x: rect.x * x,
        y: rect.y * y,
        width: rect.width * x,
        height: rect.height * y,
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
    scale: [f32; 2],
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
    centered(
        width * scale[0].abs(),
        height * scale[1].abs(),
        position,
        canvas,
    )
}

/// Shifts `rect` (already sized to `base * |scale|`) so the point `anchor`
/// (`[-1..1]` of the unscaled picture) stays fixed at its rest position while
/// scaling by `scale` and turning clockwise by `angle` radians.
pub(super) fn anchored(
    rect: Rect,
    base: [f32; 2],
    scale: [f32; 2],
    anchor: [f32; 2],
    angle: f32,
) -> Rect {
    if anchor == [0.0, 0.0] {
        return rect;
    }
    let (px, py) = (anchor[0] * base[0] / 2.0, anchor[1] * base[1] / 2.0);
    let (dx, dy) = (-px * scale[0], -py * scale[1]);
    let (sin, cos) = angle.sin_cos();
    Rect {
        x: rect.x + px + dx * cos - dy * sin,
        y: rect.y + py + dx * sin + dy * cos,
        ..rect
    }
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
