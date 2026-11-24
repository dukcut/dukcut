//! Draws one frame of a timeline, and mixes one frame's worth of its audio.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dukcut_core::project::{Align, Shape, ShapeKind, Text};
use dukcut_core::{Clip, Fit, Source, Timeline};
use dukcut_media::{AudioReader, VideoReader, alpha_plane};
use dukcut_render::cpu::{self, Rect, Yuv420Mut};
use dukcut_render::{Yuv420, shape, text};

use crate::speed::Sped;

/// Draws frames of a timeline onto a canvas of any size.
///
/// Decoders stay open between calls, so drawing frames in increasing order
/// decodes each source sequentially.
pub struct Compositor<'a> {
    timeline: &'a Timeline,
    background: [u8; 3],
    /// One decoder per track at a time: clips on a track never overlap.
    pictures: Vec<Option<(PathBuf, VideoReader)>>,
    /// Rendered text and shapes, by track, clip and canvas size.
    sprites: HashMap<(usize, usize, u32, u32), text::Sprite>,
    /// Rounded-corner masks of pictures, by track, clip and canvas size.
    corners: HashMap<(usize, usize, u32, u32), Vec<u8>>,
    /// A picture's own transparency combined with its rounded corners.
    combined: Vec<u8>,
    /// Threads each decoder may use; 0 for every core.
    decoder_threads: usize,
}

impl<'a> Compositor<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Compositor {
            timeline,
            background: cpu::rgb_to_yuv709(timeline.background),
            pictures: timeline.tracks.iter().map(|_| None).collect(),
            sprites: HashMap::new(),
            corners: HashMap::new(),
            combined: Vec::new(),
            decoder_threads: 0,
        }
    }

    /// Limits each decoder to `threads` threads, for when several
    /// compositors work side by side.
    pub fn with_decoder_threads(mut self, threads: usize) -> Self {
        self.decoder_threads = threads;
        self
    }

    /// Paints output frame `frame` over the whole of `canvas`.
    pub fn draw(&mut self, frame: i64, canvas: &mut Yuv420Mut<'_>) -> Result<()> {
        let fps = self.timeline.fps;
        let size = (canvas.width, canvas.height);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width: size.0 as f32,
            height: size.1 as f32,
        };
        // Filling the canvas is wasted work when the first layer covers it all.
        let mut cleared = false;
        for (track_index, track) in self.timeline.tracks.iter().enumerate() {
            let Some((clip_index, clip)) = track.clip_at(frame) else {
                continue;
            };
            let opacity = clip.opacity_at(frame, fps) as f32;
            if !clip.shows_picture() || opacity <= 0.0 {
                continue;
            }
            let local = clip.local_seconds(frame, fps);
            let scale = clip.scale.at(local).unwrap_or(1.0) as f32;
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
            let paint = |canvas: &mut Yuv420Mut<'_>, layer: &Yuv420<'_>, rect: Rect| {
                if let Some(shadow) = &shadow {
                    cpu::draw_shadow(
                        canvas,
                        layer.alpha,
                        (layer.width, layer.height),
                        rect,
                        angle,
                        shadow,
                    );
                }
                match angle == 0.0 {
                    true => cpu::draw(canvas, layer, rect, opacity),
                    false => cpu::draw_rotated(canvas, layer, rect, angle, opacity),
                }
            };

            match &clip.source {
                Source::Media(media) => {
                    let slot = &mut self.pictures[track_index];
                    if slot.as_ref().is_none_or(|(path, _)| *path != media.path) {
                        *slot = Some((
                            media.path.clone(),
                            VideoReader::open_with_threads(&media.path, self.decoder_threads)?,
                        ));
                    }
                    let reader = &mut slot.as_mut().unwrap().1;
                    let picture = reader
                        .frame_at(clip.source_time(frame, fps))
                        .with_context(|| format!("clip {}", clip.id))?;
                    let (x0, y0, width, height) =
                        crop_rect(clip.crop, picture.width(), picture.height());
                    fn offset(plane: &[u8], stride: usize, x: u32, y: u32) -> &[u8] {
                        &plane[y as usize * stride + x as usize..]
                    }
                    let at =
                        |plane, stride, shift: u32| offset(plane, stride, x0 >> shift, y0 >> shift);
                    let strides = [0, 1, 2].map(|p| picture.stride(p));
                    let mut layer = Yuv420 {
                        width,
                        height,
                        planes: [
                            at(picture.data(0), strides[0], 0),
                            at(picture.data(1), strides[1], 1),
                            at(picture.data(2), strides[2], 1),
                        ],
                        strides: strides.map(|stride| stride as u32),
                        alpha: alpha_plane(picture)
                            .map(|(plane, stride)| (at(plane, stride, 0), stride as u32)),
                    };
                    let rect = placement(clip.fit, scale, position, (width, height), size);
                    if clip.radius > 0.0 {
                        let key = (track_index, clip_index, size.0, size.1);
                        let corners = self.corners.entry(key).or_insert_with(|| {
                            // The radius is set at scale 1 and grows with the picture.
                            let unscaled =
                                placement(clip.fit, 1.0, position, (width, height), size);
                            let radius = clip.radius as f32 * size.1 as f32 * height as f32
                                / unscaled.height;
                            shape::mask(shape::Kind::Rect, width, height, radius)
                        });
                        layer.alpha = Some(match layer.alpha {
                            None => (corners.as_slice(), width),
                            Some((own, stride)) => {
                                self.combined.clear();
                                for row in 0..height as usize {
                                    let own = &own[row * stride as usize..][..width as usize];
                                    let corner = &corners[row * width as usize..][..width as usize];
                                    self.combined.extend(
                                        own.iter().zip(corner).map(|(&a, &b)| {
                                            ((a as u32 * b as u32 + 127) / 255) as u8
                                        }),
                                    );
                                }
                                (self.combined.as_slice(), width)
                            }
                        });
                    }
                    let covers = rect == whole
                        && opacity >= 1.0
                        && layer.alpha.is_none()
                        && angle == 0.0
                        && shadow.is_none();
                    if !cleared && !covers {
                        cpu::clear(canvas, self.background);
                    }
                    cleared = true;
                    paint(canvas, &layer, rect);
                }
                Source::Text { .. } | Source::Shape(_) => {
                    let key = (track_index, clip_index, size.0, size.1);
                    if let Entry::Vacant(slot) = self.sprites.entry(key) {
                        slot.insert(match &clip.source {
                            Source::Text { text, font } => text_sprite(text, font.as_deref(), size)
                                .with_context(|| format!("clip {}", clip.id))?,
                            Source::Shape(shape) => shape_sprite(shape, size),
                            Source::Media(_) => unreachable!(),
                        });
                    }
                    let sprite = &self.sprites[&key];
                    if !cleared {
                        cpu::clear(canvas, self.background);
                        cleared = true;
                    }
                    paint(
                        canvas,
                        &sprite.layer(),
                        sprite_rect(sprite, scale, position, size),
                    );
                }
            }
        }
        if !cleared {
            cpu::clear(canvas, self.background);
        }
        Ok(())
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

/// Renders a shape clip for a canvas of the given size.
fn shape_sprite(shape: &Shape, canvas: (u32, u32)) -> text::Sprite {
    let kind = match shape.kind {
        ShapeKind::Rect => shape::Kind::Rect,
        ShapeKind::Ellipse => shape::Kind::Ellipse,
    };
    let width = (shape.size[0] * canvas.0 as f64) as f32;
    let height = (shape.size[1] * canvas.1 as f64) as f32;
    let radius = (shape.radius * canvas.1 as f64) as f32;
    match shape.outline > 0.0 {
        true => shape::rasterize_outlined(
            kind,
            width,
            height,
            radius,
            shape.color.0,
            (
                shape.outline_color.0,
                (shape.outline * canvas.1 as f64) as f32,
            ),
        ),
        false => shape::rasterize(kind, width, height, radius, shape.color.0),
    }
}

/// Renders a text clip for a canvas of the given size.
pub(crate) fn text_sprite(
    text: &Text,
    font: Option<&Path>,
    canvas: (u32, u32),
) -> Result<text::Sprite> {
    text::rasterize(&text::Style {
        content: &text.content,
        size: (text.size * canvas.1 as f64) as f32,
        color: text.color.0,
        align: match text.align {
            Align::Left => text::Align::Left,
            Align::Center => text::Align::Center,
            Align::Right => text::Align::Right,
        },
        max_width: (text.max_width * canvas.0 as f64) as f32,
        background: text
            .background
            .map(|color| (color.0, text.background_opacity as f32)),
        highlight: text
            .highlight
            .as_deref()
            .map(|part| (part, text.highlight_color.0)),
        line_height: text.line_height.map(|height| height as f32),
        outline: (text.outline > 0.0).then_some((
            text.outline_color.0,
            (text.outline * text.size * canvas.1 as f64) as f32,
        )),
        font,
    })
}

/// Where a text or shape sprite lands: centered on `position`, at its own size times `scale`.
pub(crate) fn sprite_rect(
    sprite: &text::Sprite,
    scale: f32,
    position: [f32; 2],
    canvas: (u32, u32),
) -> Rect {
    centered(
        sprite.width as f32 * scale,
        sprite.height as f32 * scale,
        position,
        canvas,
    )
}

fn centered(width: f32, height: f32, position: [f32; 2], canvas: (u32, u32)) -> Rect {
    let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
    Rect {
        x: (1.0 + position[0]) * cw / 2.0 - width / 2.0,
        y: (1.0 + position[1]) * ch / 2.0 - height / 2.0,
        width,
        height,
    }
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

/// Where a clip's sound comes from.
enum Sound {
    /// The source as it is, read from wherever the clip was joined.
    Plain(AudioReader),
    /// The source at another speed.
    Sped(Box<Sped>),
}

/// Produces the timeline's audio one video frame at a time, in order, each
/// track on its own. [`crate::mix::Master`] combines them into the mix.
pub struct Mixer<'a> {
    timeline: &'a Timeline,
    /// The clip being read on each track.
    sounds: Vec<Option<(usize, Sound)>>,
    /// Each track's sound during the last frame mixed.
    buses: Vec<Vec<f32>>,
    scratch: Vec<f32>,
}

impl<'a> Mixer<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Mixer {
            timeline,
            sounds: timeline.tracks.iter().map(|_| None).collect(),
            buses: timeline.tracks.iter().map(|_| Vec::new()).collect(),
            scratch: Vec::new(),
        }
    }

    /// Whether any clip of the timeline contributes sound.
    pub fn has_audio(timeline: &Timeline) -> bool {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(Clip::plays_audio)
    }

    /// The interleaved stereo samples each track plays during `frame`, in
    /// track order and all of the same length. Past the end of the timeline
    /// they are silent.
    pub fn tracks(&mut self, frame: i64) -> Result<&[Vec<f32>]> {
        let (fps, rate) = (self.timeline.fps, self.timeline.sample_rate);
        let time = fps.frame_time(frame);
        // Clip edges sit on frame boundaries, so a clip active at this frame
        // covers all of the frame's samples.
        let samples =
            (fps.frame_time(frame + 1).sample_index(rate) - time.sample_index(rate)) as usize;
        self.scratch.resize(samples * 2, 0.0);
        for ((track, slot), bus) in self
            .timeline
            .tracks
            .iter()
            .zip(&mut self.sounds)
            .zip(&mut self.buses)
        {
            bus.clear();
            bus.resize(samples * 2, 0.0);
            let Some((index, clip)) = track.clip_at(frame).filter(|(_, clip)| clip.plays_audio())
            else {
                continue;
            };
            let media = clip.media().expect("only media clips play audio");
            if slot.as_ref().is_none_or(|(open, _)| *open != index) {
                let sound = match clip.is_sped() {
                    false => Sound::Plain(AudioReader::open(
                        &media.path,
                        rate,
                        clip.source_time(frame, fps),
                    )?),
                    // Always from the clip's first sample, so that it sounds
                    // the same wherever the mix starts.
                    true => {
                        let mut sped =
                            Sped::open(&media.path, rate, media.source_in, clip.speed, clip.pitch)?;
                        let into = time.sample_index(rate)
                            - fps.frame_time(clip.start_frame).sample_index(rate);
                        sped.skip(into as usize)?;
                        Sound::Sped(Box::new(sped))
                    }
                };
                *slot = Some((index, sound));
            }
            let read = match &mut slot.as_mut().unwrap().1 {
                Sound::Plain(reader) => reader.read(&mut self.scratch),
                Sound::Sped(sped) => sped.read(&mut self.scratch).map(|()| samples),
            }
            .with_context(|| format!("clip {}", clip.id))?;
            // Gain is ramped across the frame so fades and animated volume
            // change smoothly rather than in steps.
            let position = (frame - clip.start_frame) as f64;
            let (from, to) = (
                clip.gain_at(position, fps) as f32,
                clip.gain_at(position + 1.0, fps) as f32,
            );
            let step = (to - from) / samples.max(1) as f32;
            for (n, (out, heard)) in bus
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(self.scratch[..read * 2].as_chunks::<2>().0)
                .enumerate()
            {
                let gain = from + step * n as f32;
                out[0] += heard[0] * gain;
                out[1] += heard[1] * gain;
            }
        }
        Ok(&self.buses)
    }
}
