//! Text, captions, shapes and gradients, rasterized into sprites, and
//! where those land on the canvas.

use std::collections::hash_map::Entry;
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::caption::{Timing, WordsAt};
use dukcut_core::project::{
    Align, Entrance, FillRule, Gradient, GradientKind, Moves, Phase, Shape, ShapeKind, Text, Unit,
    UnitPose,
};
use dukcut_core::{Clip, Font, FrameRate, Source, Visualizer};
use dukcut_render::cpu::Rect;
use dukcut_render::{caption, gradient, reveal, shape, text};

use super::Compositor;
use super::clip::{ClipAt, centered};
use super::mask::{contained, mapped, outlines};
use crate::listen::Hearing;

/// Everything about a reveal that may change between two cached sprites.
#[derive(Clone, PartialEq)]
pub(super) struct UnitFrame {
    poses: Vec<reveal::Pose>,
    room: [u32; 2],
    cursor: bool,
}

/// Up to this scale a text, shape or visualizer clip is drawn for the canvas
/// as it is, and enlarged where it is placed: a pop that overshoots its size
/// by a few percent is not drawn again for so little.
pub(crate) const SHARP: f32 = 1.1;

/// The most pixels a sprite drawn for an enlarged canvas may have, in
/// canvases: twice the canvas each way. Drawn for a canvas `r` times
/// larger, a sprite is shown between `1/√2` and `1` times its size, so one
/// this large shows over two canvases of itself, at least half of it off
/// the canvas; at 1080p it is 8.3 million pixels, about 20 MB, drawn in
/// tens of milliseconds each time it is drawn for another canvas. A
/// composition drawn for a larger canvas takes its pixels from the same
/// budget, and leaves what is left to what it holds (see
/// `clip::draw_composition`).
pub(crate) const BUDGET: f32 = 4.0;

/// How many times a clip shown at most `scale` times its size has the
/// canvas its sprite is drawn for enlarged by √2: none up to [`SHARP`],
/// and above it the fewest that make it at least `scale` times larger, so
/// that placing the sprite shrinks it rather than enlarging it, and by no
/// more than √2, which bilinear sampling does without losing detail.
pub(crate) fn steps(scale: f32) -> i32 {
    match scale > SHARP {
        // A hair under a whole step, so a scale of exactly 2 takes 2.
        true => (2.0 * scale.log2() - 1e-4).ceil().clamp(1.0, 64.0) as i32,
        false => 0,
    }
}

/// √2 to the power of `steps`: how many times larger the canvas a sprite
/// is drawn for is.
pub(crate) fn enlargement(steps: i32) -> f32 {
    let whole = 2f32.powi(steps / 2);
    match steps % 2 {
        0 => whole,
        _ => whole * std::f32::consts::SQRT_2,
    }
}

/// [`steps`] for a picture as large as its canvas shown at most `scale`
/// times its size, or fewer while it would have more pixels than `budget`
/// canvases: each step doubles them.
pub(crate) fn steps_within(scale: f32, budget: f32) -> i32 {
    let mut steps = steps(scale);
    while steps > 0 && 2f32.powi(steps) > budget {
        steps -= 1;
    }
    steps
}

impl Compositor<'_> {
    /// The canvas the sprite of the clip `at` is drawn for on a canvas of
    /// `size`, where it is shown at most `scale` times its size: the
    /// canvas enlarged [`steps`] times by √2, or fewer while the sprite
    /// would have more pixels than the compositor's budget, [`BUDGET`]
    /// canvases unless a composition drawn larger took some. Its lengths are
    /// fractions of the canvas, so they all grow with it: font size,
    /// outline, radius, the effects' lengths. Where it is placed on the
    /// real canvas comes from the same canvas, made smaller again (see
    /// `clip::draw_sprite`).
    pub(super) fn sprite_canvas(
        &mut self,
        at: ClipAt<'_>,
        scale: f32,
        size: (u32, u32),
    ) -> Result<(u32, u32)> {
        let mut steps = steps(scale);
        if steps == 0 {
            return Ok(size);
        }
        let extent = match self.extents.entry((at.track, at.index, size.0, size.1)) {
            Entry::Occupied(slot) => *slot.get(),
            Entry::Vacant(slot) => *slot.insert(
                extent(at.clip, size, self.timeline.fps)
                    .with_context(|| format!("clip {}", at.clip.id))?,
            ),
        };
        // Each step doubles its pixels.
        let budget = self.budget * size.0 as f32 * size.1 as f32;
        while steps > 0 && extent.max(1.0) * 2f32.powi(steps) > budget {
            steps -= 1;
        }
        let by = enlargement(steps);
        Ok((
            (size.0 as f32 * by).round() as u32,
            (size.1 as f32 * by).round() as u32,
        ))
    }
}

/// How many pixels the sprite of the text, shape or visualizer clip `clip`
/// has when drawn for a canvas of `size`, about: drawn for a canvas `r`
/// times larger it has `r²` times as many, a few more or less at its edges.
fn extent(clip: &Clip, size: (u32, u32), fps: FrameRate) -> Result<f32> {
    let [width, height] = match &clip.source {
        Source::Text {
            text,
            font,
            word_fonts,
        } => {
            let fonts = Fonts::of(font, word_fonts);
            let picture = text_picture(text, [255; 3], &fonts, size, fps)?;
            [picture.width as f32, picture.height as f32]
        }
        Source::Scene(_) => [size.0 as f32, size.1 as f32],
        Source::Shape(shape) => match shape.kind {
            ShapeKind::Line | ShapeKind::Arrow => {
                let max_width = shape.width.swept().into_iter().fold(0.0, f64::max).max(0.0);
                let (_, (width, height)) = line_box_at(shape, max_width, size);
                [width as f32, height as f32]
            }
            _ => {
                let [mw, mh] = shape
                    .size
                    .swept()
                    .into_iter()
                    .fold([0.0f64; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
                box_size_of([mw.max(0.0), mh.max(0.0)], size)
            }
        },
        Source::Visualizer(visualizer) => {
            let [width, height] = visualizer.look.size;
            [
                (width * size.0 as f64) as f32,
                (height * size.1 as f64) as f32,
            ]
        }
        _ => unreachable!(),
    };
    Ok(width * height)
}

impl<'a> Compositor<'a> {
    /// Makes sure the sprite of the text, shape or visualizer clip `at` on
    /// a canvas of `size`, `local` seconds into it, is the one it shows
    /// now, drawn for `canvas` (see [`Compositor::sprite_canvas`]): drawn
    /// again only while its color or gradient moves, its words change, or
    /// it is drawn for another canvas.
    pub(super) fn refresh_sprite(
        &mut self,
        at: ClipAt<'a>,
        local: f64,
        size: (u32, u32),
        canvas: (u32, u32),
    ) -> Result<()> {
        let (clip, fps) = (at.clip, self.timeline.fps);
        let key = (at.track, at.index, size.0, size.1);
        // Laid out again for another canvas.
        if self
            .sprites
            .get(&key)
            .is_some_and(|(drawn, _)| drawn.6 != canvas)
        {
            self.captions.remove(&key);
            self.units.remove(&key);
            self.widest.remove(&key);
        }
        if let Source::Scene(scene) = &clip.source {
            let exposure = clip
                .motion_blur
                .as_ref()
                .filter(|b| b.footage)
                .map_or(0., |b| {
                    b.shutter_at(local) * fps.frame_time(1).as_secs_f64()
                });
            let mut draw = || self.scene_cache.draw(scene, local, canvas, exposure);
            let sprite = if let Some(cache) = &self.layers {
                let scene_key = self
                    .scene_keys
                    .entry((at.track, at.index))
                    .or_insert_with(|| crate::pieces::hash(&format!("{scene:?}")));
                let id = crate::pieces::hash(&format!(
                    "layer1 {scene_key} {canvas:?} {} {}",
                    local.to_bits(),
                    exposure.to_bits()
                ));
                cache.sprite(&id, canvas, draw)
            } else {
                draw()
            };
            self.sprites.insert(
                key,
                (([0; 3], None, None, None, None, None, canvas), sprite),
            );
            return Ok(());
        }
        if let Source::Visualizer(visualizer) = &clip.source {
            return self
                .refresh_visualizer(key, at, visualizer, local, canvas)
                .with_context(|| format!("clip {}", clip.id));
        }
        let color = match &clip.source {
            Source::Text { text, .. } => text.color.at(local),
            Source::Shape(shape) => shape.color.at(local),
            _ => unreachable!(),
        }
        .map_or([255; 3], |color| color.0);
        // How far a caption's words have got.
        let words = clip.words_at(at.frame, fps);
        let fill = match &clip.source {
            Source::Shape(shape) => shape
                .gradient
                .as_ref()
                .map(|gradient| gradient_at(gradient, local)),
            _ => None,
        };
        let geom = match &clip.source {
            Source::Shape(shape) => Some(shape_state(shape, local)),
            _ => None,
        };
        // What a text's number shows now.
        let shown = match &clip.source {
            Source::Text { text, .. } if text.number.is_some() => {
                Some(text.shown_at(local).into_owned())
            }
            _ => None,
        };
        // Where its units are while they come in or go out.
        let moving = match &clip.source {
            Source::Text { text, font, .. } if text.words.is_empty() => self
                .unit_poses(
                    key,
                    at,
                    text,
                    font.as_ref().and_then(dukcut_core::Font::face),
                    color,
                    canvas,
                )
                .with_context(|| format!("clip {}", clip.id))?,
            _ => None,
        };
        let drawn = (color, words, fill, geom, shown, moving.clone(), canvas);
        if let Entry::Occupied(slot) = self.sprites.entry(key)
            && slot.get().0 == drawn
        {
            return Ok(());
        }
        let sprite = match &clip.source {
            // Put together from its units, each where it is now.
            Source::Text { text, .. } if let Some(frame) = &moving => {
                let cursor = frame
                    .cursor
                    .then_some(((text.size * canvas.1 as f64) as f32, color));
                self.units[&key]
                    .1
                    .draw_with_cursor(&frame.poses, frame.room, cursor)
            }
            // Laid out once; then only put together again. With a
            // number, laid out again for each value it shows.
            Source::Text {
                text,
                font,
                word_fonts,
            } if !text.words.is_empty() => {
                if text.number.is_some() {
                    self.captions.remove(&key);
                }
                let fonts = Fonts::of(font, word_fonts);
                let caption = match self.captions.entry(key) {
                    Entry::Occupied(slot) => slot.into_mut(),
                    Entry::Vacant(slot) => slot.insert(
                        caption_for(
                            text,
                            &fonts,
                            canvas,
                            text.number
                                .as_ref()
                                .map(|number| number.at(local))
                                .as_deref(),
                        )
                        .with_context(|| format!("clip {}", clip.id))?,
                    ),
                };
                let sprite = caption.draw(color, &word_looks(text, drawn.1.as_ref(), fps));
                if text.number.is_some() && text.align != Align::Center {
                    let widest = match self.widest.entry(key) {
                        Entry::Occupied(slot) => *slot.get(),
                        Entry::Vacant(slot) => *slot.insert(
                            widest_caption(text, &fonts, canvas)
                                .with_context(|| format!("clip {}", clip.id))?
                                .width,
                        ),
                    };
                    let side = match text.align {
                        Align::Left => -1.0,
                        _ => 1.0,
                    };
                    let room = widest.saturating_sub(sprite.width) as f32;
                    self.anchors.insert(key, side * room / 2.0);
                }
                sprite
            }
            Source::Text { text, font, .. } => {
                let content = drawn.4.as_deref().unwrap_or(&text.content);
                let sprite = text_sprite(
                    text,
                    content,
                    color,
                    font.as_ref().and_then(dukcut_core::Font::face),
                    canvas,
                )
                .with_context(|| format!("clip {}", clip.id))?;
                // A number that changes width grows from the edge its
                // text is aligned to, as wide as it ever gets.
                if text.number.is_some() && text.align != Align::Center {
                    let widest = match self.widest.entry(key) {
                        Entry::Occupied(slot) => *slot.get(),
                        Entry::Vacant(slot) => *slot.insert(
                            widest_text(
                                text,
                                font.as_ref().and_then(dukcut_core::Font::face),
                                canvas,
                            )
                            .with_context(|| format!("clip {}", clip.id))?
                            .width,
                        ),
                    };
                    let side = match text.align {
                        Align::Left => -1.0,
                        _ => 1.0,
                    };
                    let room = widest.saturating_sub(sprite.width) as f32;
                    self.anchors.insert(key, side * room / 2.0);
                }
                sprite
            }
            Source::Shape(shape) => {
                let state = drawn.3.expect("shape has evaluated state");
                let start = box_start(clip, shape, state.size, canvas);
                shape_sprite(shape, state, color, drawn.2.as_ref(), canvas, start)
            }
            _ => unreachable!(),
        };
        self.sprites.insert(key, (drawn, sprite));
        Ok(())
    }
}

impl Compositor<'_> {
    /// Makes sure the sprite of the visualizer clip `at` in `key`, drawn
    /// for `canvas`, `local` seconds into it, shows the sound at its frame:
    /// drawn again whenever its bars or its color change.
    fn refresh_visualizer(
        &mut self,
        key: super::Slot,
        at: ClipAt<'_>,
        visualizer: &Visualizer,
        local: f64,
        canvas: (u32, u32),
    ) -> Result<()> {
        let look = &visualizer.look;
        let color = look.color.at(local).map_or([255; 3], |color| color.0);
        let fill = look
            .gradient
            .as_ref()
            .map(|gradient| gradient_at(gradient, local));
        let hearing = match self.hearings.entry((at.track, at.index)) {
            Entry::Occupied(slot) => slot.into_mut(),
            Entry::Vacant(slot) => slot.insert(Hearing::of(self.timeline, visualizer.hears)?),
        };
        let (values, played) =
            crate::listen::values(hearing, visualizer, at.clip, at.frame, self.timeline.fps)?;
        let drawn = (color, None, fill, None, None, None, canvas);
        let heard = (values, played);
        if self.sprites.get(&key).is_some_and(|(was, _)| *was == drawn)
            && self.heard.get(&key) == Some(&heard)
        {
            return Ok(());
        }
        let sprite =
            crate::listen::sprite(look, &heard.0, heard.1, color, drawn.2.as_ref(), canvas);
        self.sprites.insert(key, (drawn, sprite));
        self.heard.insert(key, heard);
        Ok(())
    }

    /// How each unit of the text of the clip `at`, whose letters are in
    /// `color`, looks at its frame while its `animate` moves them, and
    /// the room its picture needs around it for that: `None` when every
    /// unit is in its place, where the text is drawn as it is without
    /// `animate`.
    fn unit_poses(
        &mut self,
        key: super::Slot,
        at: ClipAt<'_>,
        text: &Text,
        font: Option<(&Path, u32)>,
        color: [u8; 3],
        size: (u32, u32),
    ) -> Result<Option<UnitFrame>> {
        let Some(animate) = text.animation() else {
            return Ok(None);
        };
        let phase = at.clip.text_phase(at.frame, self.timeline.fps);
        let reveal = match phase {
            Phase::Rest => return Ok(None),
            Phase::In(_) => animate.enter.as_ref(),
            Phase::Out(_) => animate.out.as_ref(),
        };
        let Some(moves) = reveal.map(|reveal| reveal.moves()) else {
            return Ok(None);
        };
        let split = match moves.by {
            Unit::Letter => reveal::Split::Letter,
            Unit::Word => reveal::Split::Word,
            Unit::Line => reveal::Split::Line,
        };
        if self
            .units
            .get(&key)
            .is_none_or(|(made, _)| *made != (split, color))
        {
            let units = reveal::split(&text_style(text, &text.content, color, font, size), split)?;
            self.units.insert(key, ((split, color), units));
        }
        let units = &self.units[&key].1;
        let Some((_, poses)) = animate.poses(phase, |_| units.len()) else {
            return Ok(None);
        };
        let cursor = animate.cursor && matches!(phase, Phase::In(_));
        if !cursor && poses.iter().all(|pose| *pose == UnitPose::REST) {
            return Ok(None);
        }
        let em = text.size * size.1 as f64;
        let poses = poses
            .iter()
            .map(|pose| reveal::Pose {
                opacity: pose.opacity as f32,
                offset: pose.offset.map(|v| (v * em) as f32),
                scale: pose.scale as f32,
                angle: pose.rotation.to_radians() as f32,
            })
            .collect();
        // As far as the ease takes them, past their place included.
        let (farthest, largest) = reveal_reach(&moves);
        let room = units.room(
            moves.offset.map(|v| (v * em * farthest) as f32),
            largest as f32,
            moves.rotation != 0.0,
        );
        let room = if cursor {
            room.map(|n| n.max((em.ceil() as u32).div_ceil(2) * 2))
        } else {
            room
        };
        Ok(Some(UnitFrame {
            poses,
            room,
            cursor,
        }))
    }
}

/// How far and how large `moves` takes a unit across its ease, overshoot
/// included.
fn reveal_reach(moves: &Moves) -> (f64, f64) {
    let (mut farthest, mut largest) = (0f64, moves.scale.max(1.0));
    for step in 0..=64 {
        let eased = moves.ease.apply(step as f64 / 64.0);
        farthest = farthest.max((1.0 - eased).abs());
        largest = largest.max(moves.scale + (1.0 - moves.scale) * eased);
    }
    (farthest, largest)
}

/// Extra enlargement a sprite applies inside itself at `frame` on a timeline
/// at `fps`: karaoke's `active_scale` for timed captions, or the largest unit
/// scale during a `text.animate` entrance or exit. `1.0` when nothing inside
/// the sprite scales past its own size.
pub(super) fn inner_scale(clip: &Clip, frame: i64, fps: FrameRate) -> f32 {
    let Source::Text { text, .. } = &clip.source else {
        return 1.0;
    };
    if !text.words.is_empty() {
        if text.is_timed()
            && let Some(karaoke) = &text.karaoke
        {
            return karaoke.active_scale.max(1.0) as f32;
        }
        return 1.0;
    }
    let Some(animate) = text.animation() else {
        return 1.0;
    };
    let reveal = match clip.text_phase(frame, fps) {
        Phase::Rest => None,
        Phase::In(_) => animate.enter.as_ref(),
        Phase::Out(_) => animate.out.as_ref(),
    };
    reveal.map_or(1.0, |reveal| reveal_reach(&reveal.moves()).1 as f32)
}

/// The widest picture a text clip shows over its clip: with its number at
/// the widest it is written.
fn widest_text(
    text: &Text,
    font: Option<(&Path, u32)>,
    canvas: (u32, u32),
) -> Result<text::Sprite> {
    let mut widest: Option<text::Sprite> = None;
    for content in text.widest() {
        let sprite = text_sprite(text, &content, [255; 3], font, canvas)?;
        if widest
            .as_ref()
            .is_none_or(|w| (sprite.width, sprite.height) > (w.width, w.height))
        {
            widest = Some(sprite);
        }
    }
    widest.ok_or_else(|| anyhow::anyhow!("text has nothing to show"))
}

/// The fonts of a text clip: its own and its words', as files and faces.
pub(crate) struct Fonts<'a> {
    text: Option<(&'a Path, u32)>,
    words: Vec<Option<(&'a Path, u32)>>,
}

impl<'a> Fonts<'a> {
    pub(crate) fn of(font: &'a Option<Font>, words: &'a [Option<Font>]) -> Self {
        Fonts {
            text: font.as_ref().and_then(Font::face),
            words: words
                .iter()
                .map(|font| font.as_ref().and_then(Font::face))
                .collect(),
        }
    }
}

/// The widest picture a text clip with words and a number shows over its
/// clip, as [`widest_text`].
fn widest_caption(text: &Text, fonts: &Fonts<'_>, canvas: (u32, u32)) -> Result<text::Sprite> {
    let mut widest: Option<text::Sprite> = None;
    for number in text.number.iter().flat_map(|number| number.widest()) {
        let sprite = caption_for(text, fonts, canvas, Some(&number))?.draw([255; 3], &[]);
        if widest
            .as_ref()
            .is_none_or(|w| (sprite.width, sprite.height) > (w.width, w.height))
        {
            widest = Some(sprite);
        }
    }
    widest.ok_or_else(|| anyhow::anyhow!("text has nothing to show"))
}

/// Where the sprite of a text or shape clip lands on a canvas of the given
/// size: as [`sprite_rect`] has it, but moved sideways by `anchor` pixels
/// (at scale 1), and a line is where its points are and `position` moves
/// it from there. A rect or an ellipse is moved by however far its box
/// sits off the middle of its sprite (see [`box_start`]), so that the box
/// is centered on `position`.
/// Evaluated per-frame geometry and trim state of a shape clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ShapeState {
    pub size: [f64; 2],
    pub fill_opacity: f64,
    pub radius: f64,
    pub outline: f64,
    pub width: f64,
    pub trim_start: f64,
    pub trim_end: f64,
    pub morph: f64,
    pub trim_offset: f64,
}

fn shape_state(shape: &Shape, local: f64) -> ShapeState {
    let [sx, sy] = shape.size.at(local).unwrap_or([0.0, 0.0]);
    ShapeState {
        size: [sx.max(0.0), sy.max(0.0)],
        fill_opacity: shape.fill_opacity.at(local).unwrap_or(1.0).clamp(0.0, 1.0),
        radius: shape.radius.at(local).unwrap_or(0.0).max(0.0),
        outline: shape.outline.at(local).unwrap_or(0.0).max(0.0),
        width: shape.width.at(local).unwrap_or(0.01).max(0.0),
        trim_start: shape.trim_start.at(local).unwrap_or(0.0).clamp(0.0, 1.0),
        morph: shape.morph.at(local).unwrap_or_default().clamp(0.0, 1.0),
        trim_end: shape.trim_end.at(local).unwrap_or(1.0).clamp(0.0, 1.0),
        trim_offset: shape.trim_offset.at(local).unwrap_or(0.0),
    }
}

pub(super) fn placed(
    clip: &Clip,
    sprite: &text::Sprite,
    anchor: f32,
    scale: [f32; 2],
    position: [f32; 2],
    local: f64,
    canvas: (u32, u32),
) -> Rect {
    let mut rect = sprite_rect(sprite, scale, position, canvas);
    rect.x += anchor * scale[0].abs();
    let Source::Shape(shape) = &clip.source else {
        return rect;
    };
    let state = shape_state(shape, local);
    match shape.kind {
        ShapeKind::Line | ShapeKind::Arrow => {
            if state.width <= 0.0 {
                return rect;
            }
            let (corner, drawn) = line_box_at(shape, state.width, canvas);
            rect.x += corner[0] + (drawn.0 as f32 - canvas.0 as f32) / 2.0;
            rect.y += corner[1] + (drawn.1 as f32 - canvas.1 as f32) / 2.0;
        }
        ShapeKind::Rect | ShapeKind::Ellipse => {
            if state.size[0] <= 0.0 || state.size[1] <= 0.0 {
                return rect;
            }
            let size = box_size_of(state.size, canvas);
            let start = box_start(clip, shape, state.size, canvas);
            let off = [0, 1]
                .map(|i| shape::room(size[i], start[i]) as f32 / 2.0 - start[i] - size[i] / 2.0);
            rect.x += off[0] * scale[0].abs();
            rect.y += off[1] * scale[1].abs();
        }
        ShapeKind::Polygon | ShapeKind::Star | ShapeKind::Path => {}
    }
    rect
}

/// Where the box of a rect or an ellipse starts in its sprite, across and
/// down, for a canvas of the given size (see [`shape::room`]).
///
/// On a whole pixel, so that edges that fall on whole pixels of the canvas
/// stay sharp: where the clip stays put, the one that puts its sprite on
/// an even pixel so that its chroma lines up with the canvas's, and
/// otherwise the one nearest the middle. A clip that is ever turned (by
/// `rotation` or its shake) has its box in the middle, so that it turns
/// about its own middle.
fn box_start(clip: &Clip, shape: &Shape, state_size: [f64; 2], canvas: (u32, u32)) -> [f32; 2] {
    let size = box_size_of(state_size, canvas);
    let turns = clip.rotation.fixed() != Some(0.0)
        || clip
            .shake
            .as_ref()
            .is_some_and(|shake| shake.rotation.fixed() != Some(0.0));
    if turns {
        return size.map(shape::middle);
    }
    let rest = clip
        .position
        .fixed()
        .filter(|_| clip.shake.is_none() && shape.size.fixed().is_some());
    let length = [canvas.0 as f32, canvas.1 as f32];
    [0, 1].map(|i| match rest {
        // Where its left or top edge falls at scale 1.
        Some(position) => {
            let edge = (1.0 + position[i] as f32) * length[i] / 2.0 - size[i] / 2.0;
            edge.round().rem_euclid(2.0)
        }
        None => shape::middle(size[i]).round(),
    })
}

/// The width and height of a rect or an ellipse on a canvas of the given
/// size, in pixels.
fn box_size_of(size: [f64; 2], canvas: (u32, u32)) -> [f32; 2] {
    [
        (size[0] * canvas.0 as f64) as f32,
        (size[1] * canvas.1 as f64) as f32,
    ]
}

/// The points of a line or an arrow in canvas pixels, and its thickness.
fn line_points_at(shape: &Shape, width: f64, canvas: (u32, u32)) -> (Vec<[f32; 2]>, f32) {
    let points = shape.points.iter().map(|point| {
        [
            ((1.0 + point[0]) * canvas.0 as f64 / 2.0) as f32,
            ((1.0 + point[1]) * canvas.1 as f64 / 2.0) as f32,
        ]
    });
    (points.collect(), (width * canvas.1 as f64) as f32)
}

/// The part of the canvas that the sprite of a line or an arrow covers at
/// scale 1 with no `position`: its top-left corner, on an even pixel so
/// that its chroma lines up with the canvas's, and its width and height,
/// both even.
fn line_box_at(shape: &Shape, width: f64, canvas: (u32, u32)) -> ([f32; 2], (u32, u32)) {
    let (points, thickness) = line_points_at(shape, width, canvas);
    let margin = shape::margin(thickness, shape.kind == ShapeKind::Arrow)
        .max(shape.marker_radius as f32 * canvas.1 as f32)
        + 1.0;
    let low = |i: usize| points.iter().map(|p| p[i]).fold(f32::MAX, f32::min);
    let high = |i: usize| points.iter().map(|p| p[i]).fold(f32::MIN, f32::max);
    let corner = [0, 1].map(|i| ((low(i) - margin) / 2.0).floor() * 2.0);
    let side = |i: usize| ((high(i) + margin - corner[i]).ceil().max(2.0) as u32).div_ceil(2) * 2;
    (corner, (side(0), side(1)))
}

/// A shape's gradient as it is `local` seconds into its clip.
pub(crate) fn gradient_at(gradient: &Gradient, local: f64) -> gradient::Gradient {
    let kind = match gradient.kind {
        GradientKind::Linear => gradient::Kind::Linear {
            angle: gradient.angle.at(local).unwrap_or(180.0) as f32,
        },
        GradientKind::Radial => gradient::Kind::Radial {
            center: gradient
                .center
                .at(local)
                .unwrap_or([0.5, 0.5])
                .map(|v| v as f32),
            // An ease that overshoots can take it below 0: no circle.
            radius: gradient
                .radius
                .as_ref()
                .and_then(|radius| radius.at(local))
                .map(|v| v.max(0.0) as f32),
        },
    };
    let stops = gradient
        .positions(local)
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

/// Renders a shape clip in `color`, or `fill` when it has a gradient, for
/// a canvas of the given size: exactly its size, in a sprite of even size.
/// A rect or an ellipse starts at `start` in it (see [`box_start`]); the
/// other shapes are in its middle.
fn shape_sprite(
    shape: &Shape,
    state: ShapeState,
    color: [u8; 3],
    fill: Option<&gradient::Gradient>,
    canvas: (u32, u32),
    start: [f32; 2],
) -> text::Sprite {
    let [width, height] = box_size_of(state.size, canvas);
    let radius = (state.radius * canvas.1 as f64) as f32;
    let border = (state.outline * canvas.1 as f64) as f32;
    let fill_opacity = state.fill_opacity as f32;
    let trim_start = state.trim_start as f32;
    let trim_end = state.trim_end as f32;
    let trim_offset = state.trim_offset as f32;
    let outline = (state.outline > 0.0).then_some((shape.outline_color.0, border));
    let trimmed = state.trim_start > 0.0 || state.trim_end < 1.0 || state.trim_offset != 0.0;
    let opaque_fill = state.fill_opacity >= 1.0;
    let painted = |w: u32, h: u32, depths: &[f32]| match fill {
        Some(fill) => shape::gradient_sprite(w, h, depths, fill, outline),
        None => shape::sprite(w, h, depths, color, outline),
    };
    let composed = |w: u32, h: u32, depths: &[f32], outline_depths: Option<&[f32]>| {
        let border_layer = outline_depths.map(|od| (shape.outline_color.0, od));
        match fill {
            Some(fill) => {
                shape::gradient_sprite_composed(w, h, depths, fill, fill_opacity, border_layer)
            }
            None => shape::sprite_composed(w, h, depths, color, fill_opacity, border_layer),
        }
    };
    let untrimmed_border = |depths: &[f32]| -> Option<Vec<f32>> {
        (border > 0.0).then(|| depths.iter().map(|&d| d.min(border - d)).collect())
    };
    let kind = match shape.kind {
        ShapeKind::Rect => shape::Kind::Rect,
        ShapeKind::Ellipse => shape::Kind::Ellipse,
        ShapeKind::Line | ShapeKind::Arrow => {
            if state.width <= 0.0 {
                return shape::empty_sprite(2, 2);
            }
            let (corner, (w, h)) = line_box_at(shape, state.width, canvas);
            let (mut points, thickness) = line_points_at(shape, state.width, canvas);
            for point in &mut points {
                *point = [point[0] - corner[0], point[1] - corner[1]];
            }
            let head = shape.kind == ShapeKind::Arrow;
            let sub;
            let stroke = if trimmed {
                let s = (trim_start + trim_offset).clamp(0.0, 1.0);
                let e = (trim_end + trim_offset).clamp(0.0, 1.0);
                sub = shape::trim_open(&points, s, e);
                if sub.len() < 2 {
                    return shape::empty_sprite(w, h);
                }
                &sub
            } else {
                &points
            };
            let mut depths = shape::stroke_depths(w, h, stroke, thickness, head);
            if shape.marker_radius > 0.0
                && let Some(&[x, y]) = stroke.last()
            {
                let radius = shape.marker_radius as f32 * canvas.1 as f32;
                for j in (y - radius - 1.0) as u32..h.min((y + radius + 1.0) as u32) {
                    for i in (x - radius - 1.0) as u32..w.min((x + radius + 1.0) as u32) {
                        let d = &mut depths[(j * w + i) as usize];
                        *d = d.max(radius - (i as f32 + 0.5 - x).hypot(j as f32 + 0.5 - y));
                    }
                }
            }
            if opaque_fill {
                return painted(w, h, &depths);
            }
            let od = untrimmed_border(&depths);
            return composed(w, h, &depths, od.as_deref());
        }
        ShapeKind::Path => {
            if width <= 0.0 || height <= 0.0 {
                return shape::empty_sprite(2, 2);
            }
            let (mut contours, view) = outlines(shape.path.as_deref(), shape.view);
            if state.morph > 0.0
                && let Some(target) = shape.morph_to.as_deref()
            {
                let (other, _) = outlines(Some(target), Some(view));
                for (a, b) in contours
                    .iter_mut()
                    .flatten()
                    .zip(other.into_iter().flatten())
                {
                    for i in 0..2 {
                        a[i] = a[i] * (1.0 - state.morph) + b[i] * state.morph;
                    }
                }
            }
            let (w, h) = contained(view, width, height);
            let [x, y] = [w, h].map(shape::middle);
            let (sw, sh) = (shape::room(w, x), shape::room(h, y));
            let placed = mapped(&contours, view, [x, y, w, h]);
            let depths = shape::polygon_depths(
                sw,
                sh,
                &placed,
                shape.fill_rule == FillRule::Evenodd,
                border + 1.0,
            );
            if !trimmed && opaque_fill {
                return painted(sw, sh, &depths);
            }
            let od: Option<Vec<f32>> = (border > 0.0).then(|| {
                if trimmed {
                    let strokes: Vec<Vec<[f32; 2]>> = placed
                        .iter()
                        .flat_map(|c| shape::trim_closed(c, trim_start, trim_end, trim_offset))
                        .collect();
                    let stroke_d = shape::stroke_polylines_depths(sw, sh, &strokes, 2.0 * border);
                    depths
                        .iter()
                        .zip(&stroke_d)
                        .map(|(&fd, &sd)| fd.min(sd))
                        .collect()
                } else {
                    depths.iter().map(|&d| d.min(border - d)).collect()
                }
            });
            return composed(sw, sh, &depths, od.as_deref());
        }
        ShapeKind::Polygon | ShapeKind::Star => {
            if width <= 0.0 || height <= 0.0 {
                return shape::empty_sprite(2, 2);
            }
            let inner = (shape.kind == ShapeKind::Star).then(|| shape.inner_ratio() as f32);
            let corners = shape::polygon(shape.corners(), inner);
            let low = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min);
            let high = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max);
            let view = [low(0), low(1), high(0) - low(0), high(1) - low(1)];
            // As large as fits, regular, in the middle of a box of even size.
            let by = (width / view[2]).min(height / view[3]);
            let offset = [view[2] * by, view[3] * by].map(shape::middle);
            let (w, h) = (
                shape::room(view[2] * by, offset[0]),
                shape::room(view[3] * by, offset[1]),
            );
            let placed: Vec<[f32; 2]> = corners
                .iter()
                .map(|c| [0, 1].map(|i| offset[i] + (c[i] - view[i]) * by))
                .collect();
            let contour = shape::rounded(&placed, radius);
            let depths =
                shape::polygon_depths(w, h, std::slice::from_ref(&contour), false, border + 1.0);
            if !trimmed && opaque_fill {
                return painted(w, h, &depths);
            }
            let od: Option<Vec<f32>> = (border > 0.0).then(|| {
                if trimmed {
                    let strokes = shape::trim_closed(&contour, trim_start, trim_end, trim_offset);
                    let stroke_d = shape::stroke_polylines_depths(w, h, &strokes, 2.0 * border);
                    depths
                        .iter()
                        .zip(&stroke_d)
                        .map(|(&fd, &sd)| fd.min(sd))
                        .collect()
                } else {
                    depths.iter().map(|&d| d.min(border - d)).collect()
                }
            });
            return composed(w, h, &depths, od.as_deref());
        }
    };
    if width <= 0.0 || height <= 0.0 {
        return shape::empty_sprite(2, 2);
    }
    let [x, y] = start;
    let (w, h) = (shape::room(width, x), shape::room(height, y));
    if !trimmed && opaque_fill {
        if let Some(fill) = fill {
            let depths = shape::box_depths(kind, w, h, [x, y, width, height], radius);
            return shape::gradient_sprite(w, h, &depths, fill, outline);
        }
        return match outline {
            Some(outline) => {
                shape::rasterize_outlined(kind, width, height, radius, color, outline, start)
            }
            None => shape::rasterize(kind, width, height, radius, color, start),
        };
    }
    let depths = shape::box_depths(kind, w, h, [x, y, width, height], radius);
    let od: Option<Vec<f32>> = (border > 0.0).then(|| {
        if trimmed {
            let contour = match kind {
                shape::Kind::Rect => {
                    shape::rect_contour([x, y, width, height], radius, border / 2.0)
                }
                shape::Kind::Ellipse => shape::ellipse_contour([x, y, width, height], border / 2.0),
            };
            let strokes = shape::trim_closed(&contour, trim_start, trim_end, trim_offset);
            let stroke_d = shape::stroke_polylines_depths(w, h, &strokes, border);
            depths
                .iter()
                .zip(&stroke_d)
                .map(|(&fd, &sd)| fd.min(sd))
                .collect()
        } else {
            depths.iter().map(|&d| d.min(border - d)).collect()
        }
    });
    composed(w, h, &depths, od.as_deref())
}

/// The picture a text clip shows with its letters in `color` for a canvas
/// of the given size, its words (if it has any) as they look before the
/// first is said, its number (if it has one) at its widest, in white.
pub(crate) fn text_picture(
    text: &Text,
    color: [u8; 3],
    fonts: &Fonts<'_>,
    canvas: (u32, u32),
    fps: FrameRate,
) -> Result<text::Sprite> {
    let font = fonts.text;
    match text.words.is_empty() {
        // Its number at its widest: where it reaches farthest.
        true if text.number.is_some() => widest_text(text, font, canvas),
        true => text_sprite(text, &text.content, color, font, canvas),
        false if text.number.is_some() => widest_caption(text, fonts, canvas),
        false => {
            let words = Timing::of(text, fps).map(|timing| timing.at(-1));
            Ok(caption_for(text, fonts, canvas, None)?
                .draw(color, &word_looks(text, words.as_ref(), fps)))
        }
    }
}

/// Lays out a text clip that has `words` for a canvas of the given size,
/// its number (if it has one) written `number`: every word's place is
/// fixed from then on, whatever it looks like.
fn caption_for(
    text: &Text,
    fonts: &Fonts<'_>,
    canvas: (u32, u32),
    number: Option<&str>,
) -> Result<caption::Caption> {
    let (content, ranges) = text
        .drawn_words(number)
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
    // A popping word grows at most 5% past its size, the word being said
    // as well as the one before it, still popping in.
    let room = karaoke.map_or(caption::Room::default(), |karaoke| {
        let pop = match karaoke.entrance {
            Entrance::Pop => 1.06,
            Entrance::None | Entrance::Fade => 1.0,
        };
        caption::Room {
            scale: karaoke.active_scale.max(1.0) as f32 * pop,
            others: pop,
            pills: karaoke.active_background.is_some(),
        }
    });
    caption::lay_out_with_fonts(
        &text_style(text, &content, [255; 3], fonts.text, canvas),
        &spans,
        &fonts.words,
        &owners,
        room,
    )
}

/// How each word of a caption looks when its words have got to `words`.
fn word_looks(text: &Text, words: Option<&WordsAt>, fps: FrameRate) -> Vec<caption::Look> {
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
    content: &'a str,
    color: [u8; 3],
    font: Option<(&'a Path, u32)>,
    canvas: (u32, u32),
) -> text::Style<'a> {
    text::Style {
        content,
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
        letter_spacing: (text.letter_spacing * text.size * canvas.1 as f64) as f32,
        shadow: text.shadow.as_ref().map(|shadow| {
            let size = text.size * canvas.1 as f64;
            text::Shadow {
                color: shadow.color.0,
                opacity: shadow.opacity as f32,
                offset: shadow.offset.map(|v| (v * size) as f32),
                blur: (shadow.blur * size) as f32,
            }
        }),
        tabular: text.tabular(),
    }
}

/// Renders a text clip showing `content` with its letters in `color` for
/// a canvas of the given size.
fn text_sprite(
    text: &Text,
    content: &str,
    color: [u8; 3],
    font: Option<(&Path, u32)>,
    canvas: (u32, u32),
) -> Result<text::Sprite> {
    text::rasterize(&text_style(text, content, color, font, canvas))
}

/// Where a text or shape sprite lands: centered on `position`, at its own size times `scale`.
pub(crate) fn sprite_rect(
    sprite: &text::Sprite,
    scale: [f32; 2],
    position: [f32; 2],
    canvas: (u32, u32),
) -> Rect {
    centered(
        sprite.width as f32 * scale[0].abs(),
        sprite.height as f32 * scale[1].abs(),
        position,
        canvas,
    )
}
