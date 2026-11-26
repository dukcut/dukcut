//! Draws one frame of a timeline, and mixes one frame's worth of its audio.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use dukcut_core::caption::{Timing, WordsAt};
use dukcut_core::path;
use dukcut_core::project::{
    Align, Animated, BlendMode, ChromaKey, Direction, Entrance, FillRule, Gradient, GradientKind,
    Mask, MaskKind, Shape, ShapeKind, Text, Transition,
};
use dukcut_core::timeline::look_range;
use dukcut_core::{Clip, Fit, FrameRate, Playing, Source, Timeline};
use dukcut_media::{AudioReader, ReverseAudioReader, VideoReader};
use dukcut_render::cpu::{self, Rect, Yuv420Mut};
use dukcut_render::look::{self, Curves, Grade, Look, Lut, Picture, Tone};
use dukcut_render::{Yuv420, caption, gradient, shape, text};

use crate::interpolate;
use crate::sound::{self, Processor};
use crate::speed::{Pace, Sped};

/// A clip drawn at one canvas size: track, clip, width and height.
type Slot = (usize, usize, u32, u32);

/// What a text or shape sprite was drawn for: its color, how far the
/// words of a caption had got, and a shape's gradient.
type Drawn = ([u8; 3], Option<WordsAt>, Option<gradient::Gradient>);

/// A rounded-corner mask, with the picture width and height and the radius
/// (as bits) it was made for.
type Corners = ((u32, u32, u32), Vec<u8>);

/// Draws frames of a timeline onto a canvas of any size.
///
/// Decoders stay open between calls, so drawing frames in increasing order
/// decodes each source sequentially.
pub struct Compositor<'a> {
    timeline: &'a Timeline,
    background: Background,
    /// Decoders by track, each with the file it reads and the clip it last
    /// read for. One per track, or two on a track with transitions.
    pictures: Vec<Vec<(PathBuf, usize, VideoReader)>>,
    /// The compositions being played, by track and clip.
    groups: HashMap<(usize, usize), Box<Group<'a>>>,
    /// A second canvas for transitions that combine two pictures, made the
    /// first time one is drawn, and one for what they cover.
    spare: Spare,
    spare_cover: Spare,
    /// Rendered text and shapes, by track, clip and canvas size, each
    /// with the color it was drawn in.
    sprites: HashMap<Slot, (Drawn, text::Sprite)>,
    /// Text clips with words, laid out, by track, clip and canvas size.
    captions: HashMap<Slot, caption::Caption>,
    scratch: Scratch,
    /// Threads each decoder may use; 0 for every core.
    decoder_threads: usize,
}

/// Buffers kept from one clip and one frame to the next.
#[derive(Default)]
struct Scratch {
    /// Rounded-corner masks of pictures, by track, clip and canvas size,
    /// each with the picture size and radius it was made for.
    corners: HashMap<Slot, Corners>,
    /// A picture's own transparency combined with its rounded corners.
    combined: Vec<u8>,
    /// Masks of clips, by track, clip and canvas size, each with the size
    /// of the picture and the settings it was made for.
    masks: HashMap<Slot, (MaskAt, Vec<u8>)>,
    /// A picture's transparency and corners combined with its mask.
    masked: Vec<u8>,
    /// A clip's picture with its color correction and effects applied.
    looked: Picture,
    /// A plane of nothing but 255: any layer, as the area it covers.
    white: Vec<u8>,
    /// A clip's picture with its chroma key applied.
    keyed: Picture,
    /// A picture with a blend mode, drawn by itself first.
    blending: Blending,
    /// What the canvas holds, for an adjustment clip to change.
    canvas: Picture,
    /// Source frames being mixed, for a clip with `frames: blend`, and
    /// their mix.
    mix: cpu::Mix,
    tween: Picture,
}

/// What a frame is drawn on: the picture, and when the clips of a
/// composition are drawn apart from what is under them, how much of each
/// pixel they have covered so far. That one is a picture too, black where
/// nothing was drawn and white where the clips hide everything; its
/// half-size planes hold the same for the half-size color planes.
struct Surface<'s, 'p> {
    picture: &'s mut Yuv420Mut<'p>,
    cover: Option<&'s mut Yuv420Mut<'p>>,
}

/// A composition one clip plays: what draws it, and the canvas it is drawn
/// on by itself when the clip does more than show it as it is.
struct Group<'a> {
    compositor: Compositor<'a>,
    picture: [Vec<u8>; 3],
    cover: [Vec<u8>; 3],
}

/// What the canvas of a composition holds where nothing is drawn: black.
/// Any color would do, it never shows.
const UNDER: [u8; 3] = [16, 128, 128];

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
struct Blending {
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

/// Gives what was drawn over [`UNDER`] its own colors wherever it only
/// partly covers a pixel, as `cover` says (unpadded planes, as made for a
/// composition): the colors of a layer with transparency.
fn own_colors(picture: &mut [Vec<u8>; 3], cover: &[Vec<u8>; 3]) {
    for p in 0..3 {
        let under = UNDER[p] as i32;
        for (value, &cover) in picture[p].iter_mut().zip(&cover[p.min(1)]) {
            if cover != 0 && cover != 255 {
                let (over, cover) = ((*value as i32 - under) * 255, cover as i32);
                let own = under + (over + over.signum() * cover / 2) / cover;
                *value = own.clamp(0, 255) as u8;
            }
        }
    }
}

impl<'a> Compositor<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Compositor {
            timeline,
            background: Background::of(timeline),
            pictures: timeline.tracks.iter().map(|_| Vec::new()).collect(),
            groups: HashMap::new(),
            spare: Spare::default(),
            spare_cover: Spare::default(),
            sprites: HashMap::new(),
            captions: HashMap::new(),
            scratch: Scratch::default(),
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
        // Filling the canvas is wasted work when the first layer covers it all.
        let mut cleared = false;
        let mut surface = Surface {
            picture: canvas,
            cover: None,
        };
        self.draw_on(frame, &mut surface, &mut cleared, [0.0; 2])?;
        if !cleared {
            self.background.fill(canvas);
        }
        Ok(())
    }

    /// Draws the timeline's clips at `frame` over what `surface` holds,
    /// moved by `shift` pixels. `cleared` tells whether the canvas has
    /// been filled yet, and is set once something is drawn.
    fn draw_on(
        &mut self,
        frame: i64,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        shift: [f32; 2],
    ) -> Result<()> {
        let timeline = self.timeline;
        // A composition's decoders close once its clip is over.
        self.groups.retain(|&(track, clip), _| {
            timeline.tracks[track].clips[clip].shown().contains(&frame)
        });
        for (track_index, track) in timeline.tracks.iter().enumerate() {
            let Some(now) = track.playing(frame) else {
                continue;
            };
            let Playing::Transition {
                from,
                to,
                entering,
                step,
            } = now
            else {
                let Playing::Clip(clip_index, clip) = now else {
                    unreachable!()
                };
                self.draw_clip(
                    track_index,
                    clip_index,
                    clip,
                    frame,
                    surface,
                    cleared,
                    shift,
                    None,
                )?;
                continue;
            };
            if !from.1.shows_picture() && !to.1.shows_picture() {
                continue;
            }
            // A transition works on the picture of everything up to its
            // track: each clip is drawn over what is below as it would be on
            // its own, then the two results are combined.
            if !*cleared {
                self.background.fill(surface.picture);
                *cleared = true;
            }
            let progress = entering.progress(step) as f32;
            let size = (surface.picture.width as f32, surface.picture.height as f32);
            let outgoing = |me: &mut Self, surface: &mut Surface<'_, '_>, shift| {
                me.draw_clip(
                    track_index,
                    from.0,
                    from.1,
                    frame,
                    surface,
                    &mut true,
                    shift,
                    Some(to.0),
                )
            };
            let incoming = |me: &mut Self, surface: &mut Surface<'_, '_>, shift| {
                me.draw_clip(
                    track_index,
                    to.0,
                    to.1,
                    frame,
                    surface,
                    &mut true,
                    shift,
                    Some(from.0),
                )
            };
            match &entering.style {
                Transition::Dip { color, .. } => {
                    let color = cpu::rgb_to_yuv709(color.0);
                    match progress < 0.5 {
                        true => outgoing(self, surface, shift)?,
                        false => incoming(self, surface, shift)?,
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
                    outgoing(self, surface, shift)?;
                    incoming(
                        self,
                        &mut Surface {
                            picture: &mut other,
                            cover: other_cover.as_mut(),
                        },
                        shift,
                    )?;
                    let combine =
                        |canvas: &mut Yuv420Mut<'_>, other: &Yuv420Mut<'_>| match &entering.style {
                            Transition::Wipe { direction, .. } => {
                                wipe(canvas, other, *direction, progress)
                            }
                            _ => mix(canvas, other, progress),
                        };
                    combine(surface.picture, &other);
                    if let (Some(cover), Some(other)) = (surface.cover.as_deref_mut(), &other_cover)
                    {
                        combine(cover, other);
                    }
                    self.spare = spare;
                    self.spare_cover = spare_cover;
                }
                Transition::Slide { direction, .. } | Transition::Push { direction, .. } => {
                    // Whole pixels, so pushed pictures meet without a seam.
                    let (unit, extent) = match direction {
                        Direction::Left => ([-1.0, 0.0], size.0),
                        Direction::Right => ([1.0, 0.0], size.0),
                        Direction::Up => ([0.0, -1.0], size.1),
                        Direction::Down => ([0.0, 1.0], size.1),
                    };
                    let moved = (progress * extent).round();
                    let at = |distance: f32| {
                        [shift[0] + unit[0] * distance, shift[1] + unit[1] * distance]
                    };
                    let pushed = matches!(entering.style, Transition::Push { .. });
                    outgoing(self, surface, at(if pushed { moved } else { 0.0 }))?;
                    incoming(self, surface, at(moved - extent))?;
                }
            }
        }
        Ok(())
    }

    /// The decoder for clip `clip_index` among a track's `slots` (at most
    /// `most`), reusing one that reads the same file unless clip `busy`
    /// needs it during this frame.
    fn reader<'s>(
        slots: &'s mut Vec<(PathBuf, usize, VideoReader)>,
        most: usize,
        threads: usize,
        clip_index: usize,
        path: &Path,
        busy: Option<usize>,
    ) -> Result<&'s mut VideoReader> {
        let found = slots
            .iter()
            .position(|slot| slot.1 == clip_index)
            .or_else(|| {
                // The one that read the latest clip is likely furthest along.
                (0..slots.len())
                    .filter(|&at| slots[at].0 == path && Some(slots[at].1) != busy)
                    .max_by_key(|&at| slots[at].1)
            });
        let at = match found {
            Some(at) => at,
            None => {
                let reader = VideoReader::open_with_threads(path, threads)?;
                let opened = (path.to_path_buf(), clip_index, reader);
                match slots.len() < most {
                    true => {
                        slots.push(opened);
                        slots.len() - 1
                    }
                    false => {
                        let free = slots
                            .iter()
                            .position(|slot| Some(slot.1) != busy)
                            .expect("one decoder is never busy");
                        slots[free] = opened;
                        free
                    }
                }
            }
        };
        slots[at].1 = clip_index;
        Ok(&mut slots[at].2)
    }

    /// Draws one clip as it looks at `frame`, moved by `shift` pixels.
    #[allow(clippy::too_many_arguments)]
    fn draw_clip(
        &mut self,
        track_index: usize,
        clip_index: usize,
        clip: &'a Clip,
        frame: i64,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        shift: [f32; 2],
        busy: Option<usize>,
    ) -> Result<()> {
        let fps = self.timeline.fps;
        let size = (surface.picture.width, surface.picture.height);
        let opacity = clip.opacity_at(frame, fps) as f32;
        if !clip.changes_picture() || opacity <= 0.0 {
            return Ok(());
        }
        let local = clip.local_seconds(frame, fps);
        // An ease that overshoots can take the scale to 0 and below: nothing shows.
        let scale = clip.scale.at(local).unwrap_or(1.0).max(0.0) as f32;
        if scale <= 0.0 {
            return Ok(());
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
        let brush = Brush {
            shift,
            shadow,
            angle,
            opacity,
            blend: blend_of(clip.blend),
        };
        let placing = Placing {
            slot: (track_index, clip_index, size.0, size.1),
            clip,
            local,
            scale,
            position,
            background: self.background.clone(),
        };

        match &clip.source {
            Source::Media(media) => {
                // A second decoder only for tracks with transitions.
                let most = match self.timeline.tracks[track_index]
                    .clips
                    .iter()
                    .any(|clip| clip.transition.is_some())
                {
                    true => 2,
                    false => 1,
                };
                let reader = Self::reader(
                    &mut self.pictures[track_index],
                    most,
                    self.decoder_threads,
                    clip_index,
                    &media.path,
                    busy,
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
                        placing.place(&tween.layer(), &brush, surface, cleared, &mut self.scratch);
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
                    &brush,
                    surface,
                    cleared,
                    &mut self.scratch,
                );
            }
            Source::Composition(nested) => {
                let inside = frame - clip.start_frame + nested.first;
                let key = (track_index, clip_index);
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
                // Shown as it is, its clips go straight onto the canvas.
                let as_it_is = scale == 1.0
                    && position == [0.0, 0.0]
                    && angle == 0.0
                    && opacity >= 1.0
                    && brush.shadow.is_none()
                    && clip.crop.is_none()
                    && radius_at(clip, local) <= 0.0
                    && clip.mask.is_none()
                    && look_at(clip, local, 1.0).is_neutral()
                    && clip.chroma_key.is_none()
                    && clip.blend == BlendMode::Normal
                    // Inside, they would see what is under the composition.
                    && !nested
                        .timeline
                        .tracks
                        .iter()
                        .flat_map(|track| &track.clips)
                        .any(Clip::uses_backdrop);
                let drawn = match as_it_is {
                    true => group.compositor.draw_on(inside, surface, cleared, shift),
                    // Otherwise they are drawn apart, on a canvas that
                    // remembers what they cover, and that goes on as one
                    // picture with transparency.
                    false => group.draw(inside, size).map(|whole| {
                        placing.place(&whole, &brush, surface, cleared, &mut self.scratch)
                    }),
                };
                self.groups.insert(key, group);
                drawn.with_context(|| format!("clip {}", clip.id))?;
            }
            Source::Text { .. } | Source::Shape(_) => {
                let key = (track_index, clip_index, size.0, size.1);
                let color = match &clip.source {
                    Source::Text { text, .. } => text.color.at(local),
                    Source::Shape(shape) => shape.color.at(local),
                    _ => unreachable!(),
                }
                .map_or([255; 3], |color| color.0);
                // How far a caption's words have got.
                let words = clip.words_at(frame, fps);
                let fill = match &clip.source {
                    Source::Shape(shape) => shape
                        .gradient
                        .as_ref()
                        .map(|gradient| gradient_at(gradient, local)),
                    _ => None,
                };
                // Drawn again only while the color or the gradient moves,
                // or the words change.
                let drawn = (color, words, fill);
                let fresh = match self.sprites.entry(key) {
                    Entry::Occupied(slot) => slot.get().0 != drawn,
                    Entry::Vacant(_) => true,
                };
                if fresh {
                    let sprite = match &clip.source {
                        // Laid out once; then only put together again.
                        Source::Text { text, font } if !text.words.is_empty() => {
                            let caption = match self.captions.entry(key) {
                                Entry::Occupied(slot) => slot.into_mut(),
                                Entry::Vacant(slot) => slot.insert(
                                    caption_for(text, font.as_deref(), size)
                                        .with_context(|| format!("clip {}", clip.id))?,
                                ),
                            };
                            caption.draw(color, &word_looks(text, drawn.1.as_ref(), fps))
                        }
                        Source::Text { text, font } => {
                            text_sprite(text, color, font.as_deref(), size)
                                .with_context(|| format!("clip {}", clip.id))?
                        }
                        Source::Shape(shape) => shape_sprite(shape, color, drawn.2.as_ref(), size),
                        _ => unreachable!(),
                    };
                    self.sprites.insert(key, (drawn, sprite));
                }
                let sprite = &self.sprites[&key].1;
                if !*cleared {
                    self.background.fill(surface.picture);
                    *cleared = true;
                }
                let mut layer = sprite.layer();
                let mut rect = sprite_rect(sprite, scale, position, size);
                if let Source::Shape(shape) = &clip.source
                    && is_stroke(shape)
                {
                    // A line is where its points are; `position` moves it from there.
                    let (corner, drawn) = line_box(shape, size);
                    rect.x += corner[0] + (drawn.0 as f32 - size.0 as f32) / 2.0;
                    rect.y += corner[1] + (drawn.1 as f32 - size.1 as f32) / 2.0;
                }
                if let Some(mask) = &clip.mask {
                    let made_for = mask_at(mask, local, sprite.width, sprite.height);
                    let entry = self.scratch.masks.entry(key).or_default();
                    if entry.0 != made_for {
                        *entry = (made_for, mask_plane(mask, &made_for));
                    }
                    layer.alpha = Some(cut(
                        layer.alpha,
                        &entry.1,
                        (sprite.width, sprite.height),
                        &mut self.scratch.masked,
                    ));
                }
                // Sprites are drawn at the canvas's own scale.
                let look = look_at(clip, local, size.1 as f32);
                if !look.is_neutral() {
                    let grown = look::apply(&layer, &look, &mut self.scratch.looked);
                    rect = widened(rect, (sprite.width, sprite.height), grown);
                    layer = self.scratch.looked.layer();
                }
                brush.paint(
                    surface,
                    &layer,
                    rect,
                    &mut self.scratch.white,
                    &mut self.scratch.blending,
                );
            }
            Source::Adjustment => {
                if !*cleared {
                    self.background.fill(surface.picture);
                    *cleared = true;
                }
                // Its picture is the canvas, at scale 1.
                let look = look_at(clip, local, size.1 as f32);
                if look.is_neutral() {
                    return Ok(());
                }
                let key = (track_index, clip_index, size.0, size.1);
                if let Some(mask) = &clip.mask {
                    let made_for = mask_at(mask, local, size.0, size.1);
                    let entry = self.scratch.masks.entry(key).or_default();
                    if entry.0 != made_for {
                        *entry = (made_for, mask_plane(mask, &made_for));
                    }
                }
                let Scratch {
                    masks,
                    canvas,
                    looked,
                    ..
                } = &mut self.scratch;
                let mask = clip.mask.as_ref().map(|_| masks[&key].1.as_slice());
                adjust(surface, &look, mask, opacity, canvas, looked);
            }
        }
        Ok(())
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

impl Group<'_> {
    /// Draws frame `inside` of the composition by itself on a canvas of
    /// `size`, and gives it as a picture that is transparent wherever its
    /// clips drew nothing.
    fn draw(&mut self, inside: i64, size: (u32, u32)) -> Result<Yuv420<'_>> {
        let (width, height) = (size.0 as usize, size.1 as usize);
        let sizes = [
            width * height,
            (width / 2) * (height / 2),
            (width / 2) * (height / 2),
        ];
        for p in 0..3 {
            self.picture[p].clear();
            self.picture[p].resize(sizes[p], UNDER[p]);
            self.cover[p].clear();
            self.cover[p].resize(sizes[p], 0);
        }
        let strides = [size.0, size.0 / 2, size.0 / 2];
        {
            let [y, u, v] = &mut self.picture;
            let mut picture = Yuv420Mut {
                width: size.0,
                height: size.1,
                planes: [y, u, v],
                strides,
            };
            let [y, u, v] = &mut self.cover;
            let mut cover = Yuv420Mut {
                width: size.0,
                height: size.1,
                planes: [y, u, v],
                strides,
            };
            let mut surface = Surface {
                picture: &mut picture,
                cover: Some(&mut cover),
            };
            self.compositor
                .draw_on(inside, &mut surface, &mut true, [0.0; 2])?;
        }
        // What was drawn is blended with the black under it wherever it
        // only partly covers a pixel; as a layer, it needs its own colors.
        own_colors(&mut self.picture, &self.cover);
        let [y, u, v] = &self.picture;
        Ok(Yuv420 {
            width: size.0,
            height: size.1,
            planes: [y, u, v],
            strides,
            alpha: Some((&self.cover[0], size.0)),
        })
    }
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
}

impl Placing<'_> {
    /// Draws the clip's part of the `whole` picture of its source: cropped,
    /// fitted to the canvas, with its corners, color correction and effects.
    fn place(
        &self,
        whole: &Yuv420<'_>,
        brush: &Brush,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        scratch: &mut Scratch,
    ) {
        let (clip, local) = (self.clip, self.local);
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
            let made_for = mask_at(mask, local, width, height);
            let entry = scratch.masks.entry(self.slot).or_default();
            if entry.0 != made_for {
                *entry = (made_for, mask_plane(mask, &made_for));
            }
            layer.alpha = Some(cut(
                layer.alpha,
                &entry.1,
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

/// Planes the size of a canvas, kept between frames.
#[derive(Default)]
struct Spare {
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
/// uncovered at `progress`. The edge falls on an even pixel, so the
/// half-size chroma planes follow it exactly.
fn wipe(canvas: &mut Yuv420Mut<'_>, other: &Yuv420Mut<'_>, direction: Direction, progress: f32) {
    let (width, height) = (canvas.width as usize, canvas.height as usize);
    let along = match direction {
        Direction::Left | Direction::Right => width,
        Direction::Up | Direction::Down => height,
    };
    let edge = ((progress.clamp(0.0, 1.0) * along as f32 / 2.0).round() as usize) * 2;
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
            Direction::Left | Direction::Right => line[span.clone()].copy_from_slice(&from[span]),
            Direction::Up | Direction::Down if span.contains(&r) => line.copy_from_slice(from),
            _ => {}
        }
    });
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

/// The opacity `own` of a picture of the given size, if it has any,
/// multiplied by `mask`, which has one value per pixel. `scratch` holds
/// the result.
fn cut<'a>(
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

/// The outlines of SVG path data and the box of its coordinates,
/// `[x, y, width, height]`, that is shown: `view`, or the box around them.
fn outlines(data: Option<&str>, view: Option<[f64; 4]>) -> (Vec<path::Contour>, [f64; 4]) {
    // Resolving the project made sure it parses.
    let contours = path::parse(data.unwrap_or("")).unwrap_or_default();
    let view = view.unwrap_or_else(|| path::bounds(&contours));
    (contours, view)
}

/// The largest size with the proportions of `view` that fits in `width`×`height`.
fn contained(view: [f64; 4], width: f32, height: f32) -> (f32, f32) {
    let by = (width as f64 / view[2]).min(height as f64 / view[3]);
    ((view[2] * by) as f32, (view[3] * by) as f32)
}

/// Outlines moved from the `view` box of their own coordinates onto the
/// box `onto`, `[x, y, width, height]` in pixels.
fn mapped(contours: &[path::Contour], view: [f64; 4], onto: [f32; 4]) -> Vec<Vec<[f32; 2]>> {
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

/// A mask at one moment over a picture of one size: the picture's width
/// and height, and the mask's box (`[x, y, width, height]`), corner radius
/// and soft edge in the picture's pixels, as bits so they compare exactly.
type MaskAt = (u32, u32, [u32; 6]);

/// Where `mask` is `local` seconds into its clip, on a `width`×`height` picture.
fn mask_at(mask: &Mask, local: f64, width: u32, height: u32) -> MaskAt {
    let (w, h) = (width as f32, height as f32);
    // Kept within the ranges of their keys, which an overshooting ease can leave.
    let size = mask
        .size
        .at(local)
        .unwrap_or([1.0; 2])
        .map(|v| if v > 0.0 { v.min(4.0) } else { 1e-9 });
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

/// Whether a shape is a stroke through its points rather than a filled box.
fn is_stroke(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow)
}

/// The points of a line or an arrow in canvas pixels, and its thickness.
fn line_points(shape: &Shape, canvas: (u32, u32)) -> (Vec<[f32; 2]>, f32) {
    let points = shape.points.iter().map(|point| {
        [
            ((1.0 + point[0]) * canvas.0 as f64 / 2.0) as f32,
            ((1.0 + point[1]) * canvas.1 as f64 / 2.0) as f32,
        ]
    });
    (points.collect(), (shape.width * canvas.1 as f64) as f32)
}

/// The part of the canvas that the sprite of a line or an arrow covers at
/// scale 1 with no `position`: its top-left corner, on a whole pixel, and
/// its width and height, both even.
fn line_box(shape: &Shape, canvas: (u32, u32)) -> ([f32; 2], (u32, u32)) {
    let (points, thickness) = line_points(shape, canvas);
    let margin = shape::margin(thickness, shape.kind == ShapeKind::Arrow) + 1.0;
    let low = |i: usize| points.iter().map(|p| p[i]).fold(f32::MAX, f32::min);
    let high = |i: usize| points.iter().map(|p| p[i]).fold(f32::MIN, f32::max);
    let corner = [0, 1].map(|i| (low(i) - margin).floor());
    let side = |i: usize| ((high(i) + margin - corner[i]).ceil().max(2.0) as u32).div_ceil(2) * 2;
    (corner, (side(0), side(1)))
}

/// A shape's gradient as it is `local` seconds into its clip.
fn gradient_at(gradient: &Gradient, local: f64) -> gradient::Gradient {
    let kind = match gradient.kind {
        GradientKind::Linear => gradient::Kind::Linear {
            angle: gradient.angle.at(local).unwrap_or(180.0) as f32,
        },
        GradientKind::Radial => gradient::Kind::Radial {
            center: gradient.center.map(|v| v as f32),
            radius: gradient.radius.map(|v| v as f32),
        },
    };
    let stops = gradient
        .positions()
        .into_iter()
        .zip(&gradient.stops)
        .map(|(at, stop)| gradient::Stop {
            at: at as f32,
            color: stop.color_at(local).0,
            opacity: stop.opacity_at(local) as f32,
        })
        .collect();
    gradient::Gradient { kind, stops }
}

/// What the canvas shows where no clip covers it: one Y'CbCr color, or a
/// gradient drawn once for each size of canvas.
#[derive(Clone)]
struct Background {
    color: [u8; 3],
    gradient: Option<Arc<Painted>>,
}

/// A background gradient, and its pictures by canvas size.
struct Painted {
    gradient: gradient::Gradient,
    pictures: Mutex<HashMap<(u32, u32), Arc<text::Sprite>>>,
}

impl Background {
    fn of(timeline: &Timeline) -> Self {
        Background {
            color: cpu::rgb_to_yuv709(timeline.background),
            gradient: timeline.background_gradient.as_ref().map(|gradient| {
                Arc::new(Painted {
                    gradient: gradient_at(gradient, 0.0),
                    pictures: Mutex::new(HashMap::new()),
                })
            }),
        }
    }

    /// Fills the whole canvas with the background.
    fn fill(&self, canvas: &mut Yuv420Mut<'_>) {
        let Some(painted) = &self.gradient else {
            cpu::clear(canvas, self.color);
            return;
        };
        let (width, height) = (canvas.width, canvas.height);
        let picture = painted
            .pictures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry((width, height))
            .or_insert_with(|| {
                let even = |side: u32| side.max(2).div_ceil(2) * 2;
                Arc::new(gradient::picture(
                    &painted.gradient,
                    even(width),
                    even(height),
                ))
            })
            .clone();
        let layer = picture.layer();
        for p in 0..3 {
            let (w, h) = match p {
                0 => (width as usize, height as usize),
                _ => (width.div_ceil(2) as usize, height.div_ceil(2) as usize),
            };
            let (from, to) = (layer.strides[p] as usize, canvas.strides[p] as usize);
            for row in 0..h {
                canvas.planes[p][row * to..row * to + w]
                    .copy_from_slice(&layer.planes[p][row * from..row * from + w]);
            }
        }
    }
}

/// Renders a shape clip in `color`, or `fill` when it has a gradient, for
/// a canvas of the given size.
fn shape_sprite(
    shape: &Shape,
    color: [u8; 3],
    fill: Option<&gradient::Gradient>,
    canvas: (u32, u32),
) -> text::Sprite {
    let width = (shape.size[0] * canvas.0 as f64) as f32;
    let height = (shape.size[1] * canvas.1 as f64) as f32;
    let radius = (shape.radius * canvas.1 as f64) as f32;
    let border = (shape.outline * canvas.1 as f64) as f32;
    let outline = (shape.outline > 0.0).then_some((shape.outline_color.0, border));
    let even = |pixels: f32| (pixels.ceil().max(2.0) as u32).div_ceil(2) * 2;
    let painted = |w: u32, h: u32, depths: &[f32]| match fill {
        Some(fill) => shape::gradient_sprite(w, h, depths, fill, outline),
        None => shape::sprite(w, h, depths, color, outline),
    };
    let kind = match shape.kind {
        ShapeKind::Rect => shape::Kind::Rect,
        ShapeKind::Ellipse => shape::Kind::Ellipse,
        ShapeKind::Line | ShapeKind::Arrow => {
            let (corner, (w, h)) = line_box(shape, canvas);
            let (mut points, thickness) = line_points(shape, canvas);
            for point in &mut points {
                *point = [point[0] - corner[0], point[1] - corner[1]];
            }
            let head = shape.kind == ShapeKind::Arrow;
            let depths = shape::stroke_depths(w, h, &points, thickness, head);
            return painted(w, h, &depths);
        }
        ShapeKind::Path => {
            let (contours, view) = outlines(shape.path.as_deref(), shape.view);
            let (w, h) = contained(view, width, height);
            let (w, h) = (even(w), even(h));
            let depths = shape::polygon_depths(
                w,
                h,
                &mapped(&contours, view, [0.0, 0.0, w as f32, h as f32]),
                shape.fill_rule == FillRule::Evenodd,
                border + 1.0,
            );
            return painted(w, h, &depths);
        }
        ShapeKind::Polygon | ShapeKind::Star => {
            let inner = (shape.kind == ShapeKind::Star).then(|| shape.inner_ratio() as f32);
            let corners = shape::polygon(shape.corners(), inner);
            let low = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min);
            let high = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max);
            let view = [low(0), low(1), high(0) - low(0), high(1) - low(1)];
            // As large as fits, regular, in the middle of a box of even size.
            let by = (width / view[2]).min(height / view[3]);
            let (w, h) = (even(view[2] * by), even(view[3] * by));
            let offset = [
                (w as f32 - view[2] * by) / 2.0,
                (h as f32 - view[3] * by) / 2.0,
            ];
            let placed: Vec<[f32; 2]> = corners
                .iter()
                .map(|c| [0, 1].map(|i| offset[i] + (c[i] - view[i]) * by))
                .collect();
            let depths = shape::polygon_depths(
                w,
                h,
                &[shape::rounded(&placed, radius)],
                false,
                border + 1.0,
            );
            return painted(w, h, &depths);
        }
    };
    if let Some(fill) = fill {
        let (w, h) = (even(width), even(height));
        let depths = shape::box_depths(kind, w, h, [0.0, 0.0, w as f32, h as f32], radius);
        return shape::gradient_sprite(w, h, &depths, fill, outline);
    }
    match outline {
        Some(outline) => shape::rasterize_outlined(kind, width, height, radius, color, outline),
        None => shape::rasterize(kind, width, height, radius, color),
    }
}

/// The picture a text clip shows with its letters in `color` for a canvas
/// of the given size, its words (if it has any) as they look before the
/// first is said.
pub(crate) fn text_picture(
    text: &Text,
    color: [u8; 3],
    font: Option<&Path>,
    canvas: (u32, u32),
    fps: FrameRate,
) -> Result<text::Sprite> {
    match text.words.is_empty() {
        true => text_sprite(text, color, font, canvas),
        false => {
            let words = Timing::of(text, fps).map(|timing| timing.at(-1));
            Ok(
                caption_for(text, font, canvas)?
                    .draw(color, &word_looks(text, words.as_ref(), fps)),
            )
        }
    }
}

/// Lays out a text clip that has `words` for a canvas of the given size:
/// every word's place is fixed from then on, whatever it looks like.
pub(crate) fn caption_for(
    text: &Text,
    font: Option<&Path>,
    canvas: (u32, u32),
) -> Result<caption::Caption> {
    let ranges = text
        .word_ranges()
        .map_err(|index| anyhow::anyhow!("word {index} is not part of the text"))?;
    let spans: Vec<caption::Span> = text
        .words
        .iter()
        .zip(ranges)
        .map(|(word, range)| caption::Span {
            range,
            color: word.color.map(|color| color.0),
            size: word.size as f32,
            background: word.background.map(|color| color.0),
        })
        .collect();
    let karaoke = text.karaoke.as_ref().filter(|_| text.is_timed());
    let owners = match karaoke {
        Some(_) => text.word_owners(),
        None => Vec::new(),
    };
    // A popping word grows at most 5% past its size.
    let room = karaoke.map_or(caption::Room::default(), |karaoke| caption::Room {
        scale: karaoke.active_scale.max(1.0) as f32
            * match karaoke.entrance {
                Entrance::Pop => 1.06,
                Entrance::None | Entrance::Fade => 1.0,
            },
        pills: karaoke.active_background.is_some(),
    });
    caption::lay_out(
        &text_style(text, [255; 3], font, canvas),
        &spans,
        &owners,
        room,
    )
}

/// How each word of a caption looks when its words have got to `words`.
pub(crate) fn word_looks(
    text: &Text,
    words: Option<&WordsAt>,
    fps: FrameRate,
) -> Vec<caption::Look> {
    let (Some(karaoke), Some(words)) = (&text.karaoke, words) else {
        return Vec::new();
    };
    let entrance = Timing::of(text, fps).map_or(0, |timing| timing.entrance);
    (0..text.words.len())
        .map(|index| {
            let mut look = caption::Look::default();
            if words.active == Some(index) {
                look.color = Some(karaoke.active_color.0);
                look.over_spans = true;
                look.scale = karaoke.active_scale as f32;
                look.pill = karaoke.active_background.map(|color| color.0);
                look.front = true;
            } else if index < words.started {
                look.color = karaoke.spoken_color.map(|color| color.0);
            } else {
                look.color = karaoke.unspoken_color.map(|color| color.0);
                look.opacity = match karaoke.entrance {
                    Entrance::None => karaoke.unspoken_opacity as f32,
                    Entrance::Pop | Entrance::Fade => 0.0,
                };
            }
            if let Some(&(_, step)) = words.entering.iter().find(|(word, _)| *word == index) {
                // Sampled mid-frame, like fades.
                let progress = ((step as f32 + 0.5) / entrance.max(1) as f32).min(1.0);
                match karaoke.entrance {
                    Entrance::Pop => {
                        look.scale *= 0.5 + 0.5 * back_out(progress);
                        look.opacity *= (2.0 * progress).min(1.0);
                    }
                    Entrance::Fade => look.opacity *= progress,
                    Entrance::None => {}
                }
                look.front = true;
            }
            look
        })
        .collect()
}

/// An ease that overshoots its end by about 10% before settling.
fn back_out(progress: f32) -> f32 {
    let (c1, c3) = (1.70158, 2.70158);
    let t = progress - 1.0;
    1.0 + c3 * t * t * t + c1 * t * t
}

fn text_style<'a>(
    text: &'a Text,
    color: [u8; 3],
    font: Option<&'a Path>,
    canvas: (u32, u32),
) -> text::Style<'a> {
    text::Style {
        content: &text.content,
        size: (text.size * canvas.1 as f64) as f32,
        color,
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
    }
}

/// Renders a text clip with its letters in `color` for a canvas of the given size.
pub(crate) fn text_sprite(
    text: &Text,
    color: [u8; 3],
    font: Option<&Path>,
    canvas: (u32, u32),
) -> Result<text::Sprite> {
    text::rasterize(&text_style(text, color, font, canvas))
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

/// How the two sounds of a transition trade places.
#[derive(Clone, Copy)]
enum Crossfade {
    /// Gains add up to 1: for two parts of the same recording, whose sound
    /// adds up in phase, so the level neither dips nor bumps.
    Linear,
    /// Powers add up to 1: for unrelated sounds, which add up in power.
    EqualPower,
    /// Out over the first half, in over the second, through silence.
    Dip,
}

impl Crossfade {
    fn of(style: &Transition, outgoing: &Clip, incoming: &Clip) -> Self {
        let path = |clip: &Clip| clip.media().map(|media| media.path.clone());
        match style {
            Transition::Dip { .. } => Crossfade::Dip,
            _ if path(outgoing).is_some() && path(outgoing) == path(incoming) => Crossfade::Linear,
            _ => Crossfade::EqualPower,
        }
    }

    /// Gain of the incoming sound when the transition is `at` of the way through.
    fn incoming(self, at: f64) -> f32 {
        let at = at.clamp(0.0, 1.0);
        (match self {
            Crossfade::Linear => at,
            Crossfade::EqualPower => (at * std::f64::consts::FRAC_PI_2).sin(),
            Crossfade::Dip => (2.0 * at - 1.0).max(0.0),
        }) as f32
    }

    fn outgoing(self, at: f64) -> f32 {
        let at = at.clamp(0.0, 1.0);
        (match self {
            Crossfade::Linear => 1.0 - at,
            Crossfade::EqualPower => (at * std::f64::consts::FRAC_PI_2).cos(),
            Crossfade::Dip => (1.0 - 2.0 * at).max(0.0),
        }) as f32
    }
}

/// Where a clip's sound comes from.
enum Sound<'a> {
    /// The source as it is, read from wherever the clip was joined.
    Plain(AudioReader),
    /// The source backwards at normal speed.
    Reverse(ReverseAudioReader),
    /// The source at another speed, or backwards at another speed.
    Sped(Box<Sped>),
    /// The mix of the composition the clip plays.
    Nested(Box<Mixer<'a>>),
}

/// Produces the timeline's audio one video frame at a time, in order, each
/// track on its own. [`crate::mix::Master`] combines them into the mix.
pub struct Mixer<'a> {
    timeline: &'a Timeline,
    /// The clips being read on each track, by index: two during a
    /// transition. Each with its own filters, gate and compressor.
    sounds: Vec<Vec<(usize, Sound<'a>, Option<Processor>)>>,
    /// Each track's own filters, gate and compressor, on its summed sound.
    processors: Vec<Option<Processor>>,
    /// Each track's sound during the last frame mixed.
    buses: Vec<Vec<f32>>,
    scratch: Vec<f32>,
}

impl<'a> Mixer<'a> {
    pub fn new(timeline: &'a Timeline) -> Self {
        Mixer {
            timeline,
            sounds: timeline.tracks.iter().map(|_| Vec::new()).collect(),
            processors: timeline
                .tracks
                .iter()
                .map(|track| Processor::new(track.audio.chain(), timeline.sample_rate))
                .collect(),
            buses: timeline.tracks.iter().map(|_| Vec::new()).collect(),
            scratch: Vec::new(),
        }
    }

    /// Whether the timeline's sound has filters, gates or compressors,
    /// whose state carries from one frame to the next: then what a stretch
    /// sounds like depends on what came before it, as with ducking.
    pub fn remembers(timeline: &Timeline) -> bool {
        timeline.tracks.iter().any(|track| {
            !track.audio.chain().is_empty()
                || track.clips.iter().filter(|clip| clip.plays_audio()).any(|clip| {
                    !clip.audio.chain().is_empty()
                        || matches!(&clip.source, Source::Composition(nested) if Mixer::remembers(&nested.timeline))
                })
        })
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
        self.fill(frame, samples)?;
        Ok(&self.buses)
    }

    /// Fills each track's bus with the `samples` stereo samples it plays
    /// from the start of `frame`. Whoever plays this timeline as a
    /// composition decides how many samples its own frame holds.
    fn fill(&mut self, frame: i64, samples: usize) -> Result<()> {
        let (fps, rate) = (self.timeline.fps, self.timeline.sample_rate);
        let time = fps.frame_time(frame);
        self.scratch.clear();
        self.scratch.resize(samples * 2, 0.0);
        for (((track, voices), bus), processor) in self
            .timeline
            .tracks
            .iter()
            .zip(&mut self.sounds)
            .zip(&mut self.buses)
            .zip(&mut self.processors)
        {
            bus.clear();
            bus.resize(samples * 2, 0.0);
            let heard: Vec<((usize, &Clip), [f32; 2])> = match track.playing(frame) {
                None => Vec::new(),
                Some(Playing::Clip(index, clip)) => vec![((index, clip), [1.0, 1.0])],
                Some(Playing::Transition {
                    from,
                    to,
                    entering,
                    step,
                }) => {
                    let curve = Crossfade::of(&entering.style, from.1, to.1);
                    // From the start of this frame to the start of the next.
                    let at = |step: i64| step as f64 / entering.frames() as f64;
                    let (start, end) = (at(step), at(step + 1));
                    vec![
                        (from, [curve.outgoing(start), curve.outgoing(end)]),
                        (to, [curve.incoming(start), curve.incoming(end)]),
                    ]
                }
            };
            let heard: Vec<_> = heard
                .into_iter()
                .filter(|((_, clip), _)| clip.plays_audio())
                .collect();
            voices.retain(|(open, ..)| heard.iter().any(|((index, _), _)| index == open));
            for ((index, clip), weight) in heard {
                let voice = match voices.iter().position(|(open, ..)| *open == index) {
                    Some(at) => at,
                    None => {
                        let sound = match (&clip.source, clip.is_sped()) {
                            (Source::Composition(nested), _) => {
                                Sound::Nested(Box::new(Mixer::new(&nested.timeline)))
                            }
                            (Source::Text { .. } | Source::Shape(_) | Source::Adjustment, _) => {
                                unreachable!("text, shapes and adjustments play no audio")
                            }
                            (Source::Media(media), false) => Sound::Plain(AudioReader::open(
                                &media.path,
                                rate,
                                clip.source_time(frame, fps),
                            )?),
                            // Backwards at normal speed: sample n after the
                            // clip's start is the one n + 1 below the top of
                            // its stretch of source, as at speed 1 it is n
                            // above `in`.
                            (Source::Media(media), true) if clip.speed.fixed() == Some(-1.0) => {
                                let length = fps.frame_time(clip.end_frame)
                                    - fps.frame_time(clip.start_frame);
                                let top = (media.source_in + length).sample_index(rate);
                                let into = time.sample_index(rate)
                                    - fps.frame_time(clip.start_frame).sample_index(rate);
                                Sound::Reverse(ReverseAudioReader::open(
                                    &media.path,
                                    rate,
                                    top - into,
                                )?)
                            }
                            // Always from the clip's first sample, so that it
                            // sounds the same wherever the mix starts.
                            (Source::Media(media), true) => {
                                let first = clip.shown().start;
                                let elapsed =
                                    fps.frame_time(first) - fps.frame_time(clip.start_frame);
                                let mut sped = Sped::open(
                                    &media.path,
                                    rate,
                                    clip.source_position(elapsed, fps),
                                    Pace::new(
                                        &clip.speed.magnitude(),
                                        clip.local_seconds(first, fps),
                                        rate,
                                    ),
                                    clip.pitch,
                                    clip.reversed(),
                                )?;
                                let into = time.sample_index(rate)
                                    - fps.frame_time(first).sample_index(rate);
                                sped.skip(into as usize)?;
                                Sound::Sped(Box::new(sped))
                            }
                        };
                        // Each clip's chain starts from silence where it is first heard.
                        let processor = Processor::new(clip.audio.chain(), rate);
                        voices.push((index, sound, processor));
                        voices.len() - 1
                    }
                };
                self.scratch.fill(0.0);
                let (_, sound, own) = &mut voices[voice];
                let read = match sound {
                    Sound::Plain(reader) => reader.read(&mut self.scratch),
                    Sound::Reverse(reader) => reader.read(&mut self.scratch).map(|()| samples),
                    Sound::Sped(sped) => sped.read(&mut self.scratch).map(|()| samples),
                    Sound::Nested(mixer) => {
                        let inside = clip.nested(frame).map_or(frame, |(_, inside)| inside);
                        mixer.fill(inside, samples).map(|()| {
                            for bus in &mixer.buses {
                                for (out, heard) in self.scratch.iter_mut().zip(bus) {
                                    *out += heard;
                                }
                            }
                            samples
                        })
                    }
                }
                .with_context(|| format!("clip {}", clip.id))?;
                let heard = &mut self.scratch[..read * 2];
                sound::select(clip.audio.channels, heard);
                if let Some(own) = own {
                    own.process(heard);
                }
                // Gain is ramped across the frame so fades and animated volume
                // change smoothly rather than in steps.
                let position = (frame - clip.start_frame) as f64;
                let (from, to) = (
                    clip.gain_at(position, fps) as f32 * weight[0],
                    clip.gain_at(position + 1.0, fps) as f32 * weight[1],
                );
                let step = (to - from) / samples.max(1) as f32;
                let pairs = bus
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(heard.as_chunks::<2>().0)
                    .enumerate();
                if clip.audio.pan == Animated::Fixed(0.0) {
                    for (n, (out, heard)) in pairs {
                        let gain = from + step * n as f32;
                        out[0] += heard[0] * gain;
                        out[1] += heard[1] * gain;
                    }
                    continue;
                }
                // Pan last, ramped across the frame like the gain.
                let (start, end) = (
                    sound::pan_gains(clip.pan_at(position, fps)),
                    sound::pan_gains(clip.pan_at(position + 1.0, fps)),
                );
                let steps = [0, 1].map(|c| (end[c] - start[c]) / samples.max(1) as f32);
                for (n, (out, heard)) in pairs {
                    let gain = from + step * n as f32;
                    out[0] += heard[0] * gain * (start[0] + steps[0] * n as f32);
                    out[1] += heard[1] * gain * (start[1] + steps[1] * n as f32);
                }
            }
            if let Some(processor) = processor {
                processor.process(bus);
            }
        }
        Ok(())
    }
}
