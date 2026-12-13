//! Draws one frame of a timeline, and mixes one frame's worth of its audio.
//!
//! [`Compositor`] goes through the tracks of a frame here; how one clip goes
//! onto the canvas is in `clip`, its mask in `mask`, text and shapes in
//! `sprite`, adjustment clips in `adjust`, and transitions in
//! `transition`. [`Mixer`] is in `mixer`.

mod adjust;
mod blur;
mod clip;
mod crossing;
mod layers;
pub(crate) use layers::LayerCache;
mod mask;
mod matte;
mod mixer;
mod montage;
pub(crate) mod region;
mod sprite;
mod transition;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use dukcut_core::caption::WordsAt;
use dukcut_core::{FrameRate, Media, Playing, Timeline, project};
use dukcut_media::VideoReader;
use dukcut_render::cpu::{self, Yuv420Mut};
use dukcut_render::look::Picture;
use dukcut_render::{Yuv420, caption, gradient, reveal, text};

use clip::{Blending, ClipAt};
use mask::MaskAt;
use transition::Spare;

pub(crate) use clip::drawn_larger;
pub(crate) use clip::{crop_rect, placement};
pub use mixer::Mixer;
pub(crate) use sprite::{
    BUDGET, Fonts, enlargement, gradient_at, sprite_rect, steps, steps_within, text_picture,
};

/// A clip drawn at one canvas size: track, clip, width and height.
type Slot = (usize, usize, u32, u32);
/// What a decoder reads: a file, or an image sequence at its rate.
type Reading = (PathBuf, Option<FrameRate>);

/// What a text or shape sprite was drawn for: its color, how far the
/// words of a caption had got, a shape's gradient, its evaluated geometry/trim,
/// the text with its number as it was, its units where they were while they
/// moved, and the canvas it was drawn for (see [`Compositor::sprite_canvas`]).
type Drawn = (
    [u8; 3],
    Option<WordsAt>,
    Option<gradient::Gradient>,
    Option<sprite::ShapeState>,
    Option<String>,
    Option<sprite::UnitFrame>,
    (u32, u32),
);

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
    pictures: Vec<Vec<(Reading, usize, VideoReader)>>,
    /// The compositions being played, by track and clip.
    groups: HashMap<(usize, usize), Box<Group<'a>>>,
    /// A second canvas for transitions that combine two pictures, made the
    /// first time one is drawn, and one for what they cover.
    spare: Spare,
    spare_cover: Spare,
    /// The planes a `zoom`, `whip` or `spin` makes, before they go onto
    /// the canvas.
    moved: [Vec<u8>; 3],
    /// Rendered text, shapes and visualizers, by track, clip and canvas
    /// size, each with what it was drawn for.
    sprites: HashMap<Slot, (Drawn, text::Sprite)>,
    /// How many pixels their sprites have when drawn for the canvas as it
    /// is, for those drawn for a larger one, by track, clip and canvas size.
    extents: HashMap<Slot, f32>,
    /// Text clips with words, laid out, by track, clip and canvas size.
    captions: HashMap<Slot, caption::Caption>,
    /// Text clips with `animate` split into the units that move, by track,
    /// clip and canvas size, with how they were split and their color.
    units: HashMap<Slot, ((reveal::Split, [u8; 3]), reveal::Units)>,
    /// How wide a text with a number gets at its widest, by track, clip and
    /// canvas size, and how far its sprite is moved sideways now so that
    /// it grows from the edge it is aligned to.
    widest: HashMap<Slot, u32>,
    anchors: HashMap<Slot, f32>,
    /// The sound each visualizer shows, by track and clip, and the bars
    /// and how many were played that its sprite was last drawn with.
    hearings: HashMap<(usize, usize), crate::listen::Hearing>,
    heard: HashMap<Slot, (Vec<f32>, Option<usize>)>,
    scratch: Scratch,
    /// Threads each decoder may use; 0 for every core.
    decoder_threads: usize,
    /// The fraction of their own size sources are read at: below 1 for a
    /// timeline scaled down from a larger one (see `crate::preview`).
    source_scale: f64,
    scene_cache: Box<dukcut_render::scene::Cache<'a>>,
    layers: Option<LayerCache>,
    scene_keys: HashMap<(usize, usize), String>,
    /// How many times the pixels of the canvas it draws on a picture drawn
    /// for a larger one may have: [`sprite::BUDGET`], less inside a
    /// composition drawn for a larger canvas, which used up part of it.
    budget: f32,
    spent: Spent,
}

/// Where a compositor's time has gone, for `dukcut bench`.
#[derive(Clone, Debug, Default)]
pub struct Spent {
    /// Opening, seeking and decoding sources, the compositions' included.
    pub decoding: Duration,
    /// Drawing each clip of the timeline, its decoding included and the
    /// background under it not, by track and clip. The frames of a
    /// transition count for both its clips, and its time is shared
    /// between them.
    pub clips: Vec<Vec<ClipTime>>,
    /// Filling the canvas with the background, on the frames where no
    /// clip covered it first.
    pub background: ClipTime,
}

/// How long drawing one clip took, and on how many frames it was drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClipTime {
    pub time: Duration,
    pub frames: i64,
}

impl Spent {
    fn of(timeline: &Timeline) -> Self {
        Spent {
            decoding: Duration::ZERO,
            clips: (timeline.tracks.iter())
                .map(|track| vec![ClipTime::default(); track.clips.len()])
                .collect(),
            background: ClipTime::default(),
        }
    }

    fn drew(&mut self, track: usize, clip: usize, time: Duration) {
        let spent = &mut self.clips[track][clip];
        spent.time += time;
        spent.frames += 1;
    }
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
    /// A clip's picture flipped horizontally and/or vertically for negative scale.
    flipped: Picture,
    /// A plane of nothing but 255: any layer, as the area it covers.
    white: Vec<u8>,
    /// A clip's picture with its chroma key applied.
    keyed: Picture,
    /// A picture with a blend mode, drawn by itself first.
    blending: Blending,
    /// A track matte's track drawn by itself, how much it lets through,
    /// and the picture it lets through, drawn by itself first.
    matte: Blending,
    matte_plane: Vec<u8>,
    matted: Blending,
    /// What the canvas holds, for an adjustment clip to change.
    canvas: Picture,
    /// What is beneath an adjustment clip, moved by its scale, position
    /// and rotation.
    moved: adjust::Moved,
    /// Source frames being mixed, for a clip with `frames: blend` or
    /// `flow`, and their mix.
    mix: cpu::Mix,
    tween: Picture,
    /// The motion between source frames, by track and clip, for clips
    /// with `frames: flow` or motion blur of their footage.
    flows: HashMap<(usize, usize), crate::interpolate::Flow>,
    /// A clip's picture drawn at moments of a frame's exposure, and their
    /// average, for motion blur.
    exposure: cpu::Exposure,
    exposed: Picture,
    /// Source frames smeared along their motion, for motion blur of
    /// footage.
    smeared: [Picture; 2],
    /// What the clips of a frame drawn over nothing cover.
    cover: [Vec<u8>; 3],
}

/// What a frame is drawn on: the picture, and when the clips of a
/// composition are drawn apart from what is under them, how much of each
/// pixel they have covered so far. That one is a picture too, black where
/// nothing was drawn and white where the clips hide everything; its
/// half-size planes hold the same for the half-size color planes.
/// `canvas` is the logical canvas size clips are laid out on, which matches
/// `(picture.width, picture.height)` except when drawing only a visible
/// sub-window of a composition into a smaller buffer.
struct Surface<'s, 'p> {
    picture: &'s mut Yuv420Mut<'p>,
    cover: Option<&'s mut Yuv420Mut<'p>>,
    canvas: (u32, u32),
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

/// [`own_colors`] for a picture whose rows are `strides` apart.
fn own_colors_strided(picture: &mut Yuv420Mut<'_>, cover: &[Vec<u8>; 3]) {
    for p in 0..3 {
        let under = UNDER[p] as i32;
        let (width, height) = match p {
            0 => (picture.width as usize, picture.height as usize),
            _ => (picture.width as usize / 2, picture.height as usize / 2),
        };
        let stride = picture.strides[p] as usize;
        for row in 0..height {
            let values = &mut picture.planes[p][row * stride..][..width];
            let covers = &cover[p.min(1)][row * width..][..width];
            for (value, &cover) in values.iter_mut().zip(covers) {
                if cover != 0 && cover != 255 {
                    let (over, cover) = ((*value as i32 - under) * 255, cover as i32);
                    let own = under + (over + over.signum() * cover / 2) / cover;
                    *value = own.clamp(0, 255) as u8;
                }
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
            moved: Default::default(),
            sprites: HashMap::new(),
            extents: HashMap::new(),
            captions: HashMap::new(),
            units: HashMap::new(),
            widest: HashMap::new(),
            anchors: HashMap::new(),
            hearings: HashMap::new(),
            heard: HashMap::new(),
            scratch: Scratch::default(),
            decoder_threads: 0,
            source_scale: 1.0,
            scene_cache: Box::default(),
            layers: None,
            scene_keys: HashMap::new(),
            budget: sprite::BUDGET,
            spent: Spent::of(timeline),
        }
    }

    pub(crate) fn with_layers(mut self, layers: Option<LayerCache>) -> Self {
        self.layers = layers;
        self
    }

    /// Where the time drawing frames has gone so far.
    pub fn spent(&self) -> &Spent {
        &self.spent
    }

    /// Limits each decoder to `threads` threads, for when several
    /// compositors work side by side.
    pub fn with_decoder_threads(mut self, threads: usize) -> Self {
        self.decoder_threads = threads;
        self
    }

    /// Reads every source at `scale` of its own size, for a timeline that
    /// [`crate::preview::scaled`] made `scale` times smaller: each source
    /// keeps the pixels per canvas pixel it has at full size.
    pub fn with_source_scale(mut self, scale: f64) -> Self {
        self.source_scale = scale;
        self
    }

    /// Paints output frame `frame` over the whole of `canvas`.
    pub fn draw(&mut self, frame: i64, canvas: &mut Yuv420Mut<'_>) -> Result<()> {
        self.background
            .at(self.timeline.fps.frame_time(frame).as_secs_f64());
        let before = self.background.filled();
        // Filling the canvas is wasted work when the first layer covers it all.
        let mut cleared = false;
        let mut surface = Surface {
            canvas: (canvas.width, canvas.height),
            picture: canvas,
            cover: None,
        };
        self.draw_on(frame, &mut surface, &mut cleared, [0.0; 2])?;
        self.background.fill_first(canvas, &mut cleared);
        let (time, fills) = self.background.filled();
        if fills > before.1 {
            self.spent.background.time += time.saturating_sub(before.0);
            self.spent.background.frames += 1;
        }
        Ok(())
    }

    /// Paints output frame `frame` over nothing, for an output that keeps
    /// transparency: `canvas` gets the colours of what is drawn (straight,
    /// not premultiplied) and `alpha`, a plane of the canvas's size with
    /// rows `stride` apart, how much of each pixel it covers. The way a
    /// composition is drawn apart from what is under it.
    pub fn draw_transparent(
        &mut self,
        frame: i64,
        canvas: &mut Yuv420Mut<'_>,
        alpha: &mut [u8],
        stride: usize,
    ) -> Result<()> {
        let (width, height) = (canvas.width as usize, canvas.height as usize);
        let half = (width / 2) * (height / 2);
        let mut cover = std::mem::take(&mut self.scratch.cover);
        for (p, size) in [width * height, half, half].into_iter().enumerate() {
            cover[p].clear();
            cover[p].resize(size, 0);
        }
        cpu::clear(canvas, UNDER);
        let drawn = {
            let strides = canvas.strides;
            let [y, u, v] = &mut canvas.planes;
            let mut picture = Yuv420Mut {
                width: canvas.width,
                height: canvas.height,
                planes: [&mut **y, &mut **u, &mut **v],
                strides,
            };
            let [y, u, v] = &mut cover;
            let mut covered = Yuv420Mut {
                width: canvas.width,
                height: canvas.height,
                planes: [y, u, v],
                strides: [width as u32, (width / 2) as u32, (width / 2) as u32],
            };
            let mut surface = Surface {
                canvas: (picture.width, picture.height),
                picture: &mut picture,
                cover: Some(&mut covered),
            };
            self.draw_on(frame, &mut surface, &mut true, [0.0; 2])
        };
        if drawn.is_ok() {
            own_colors_strided(canvas, &cover);
            for row in 0..height {
                alpha[row * stride..][..width].copy_from_slice(&cover[0][row * width..][..width]);
            }
        }
        self.scratch.cover = cover;
        drawn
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
        // Only participating planes change order. Screen overlays, adjustments
        // and transitions separate runs. Preserve track order on depth ties.
        let mut planes = Vec::new();
        for (index, track) in timeline.tracks.iter().enumerate() {
            if track.matte {
                continue;
            }
            let Some(playing) = track.playing(frame) else {
                continue;
            };
            if let Playing::Clip(_, clip) = playing {
                if !clip.changes_picture() {
                    continue;
                }
                if let Some(plane) = clip.plane.as_ref().filter(|p| p.depth_sort) {
                    let t = clip.local_seconds(frame, timeline.fps);
                    planes.push((index, plane.depth.at(t).unwrap_or_default()));
                    continue;
                }
            }
            self.draw_planes(&mut planes, frame, surface, cleared, shift)?;
            self.draw_track(index, frame, surface, cleared, shift)?;
        }
        self.draw_planes(&mut planes, frame, surface, cleared, shift)
    }

    fn draw_planes(
        &mut self,
        planes: &mut Vec<(usize, f64)>,
        frame: i64,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        shift: [f32; 2],
    ) -> Result<()> {
        planes.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (index, _) in planes.drain(..) {
            self.draw_track(index, frame, surface, cleared, shift)?;
        }
        Ok(())
    }

    /// Draws what track `track_index` shows at `frame` over what `surface`
    /// holds, moved by `shift` pixels, as [`Self::draw_on`] does.
    fn draw_track(
        &mut self,
        track_index: usize,
        frame: i64,
        surface: &mut Surface<'_, '_>,
        cleared: &mut bool,
        shift: [f32; 2],
    ) -> Result<()> {
        let timeline = self.timeline;
        match timeline.tracks[track_index].playing(frame) {
            None => {}
            Some(Playing::Clip(index, clip)) => {
                let at = ClipAt {
                    track: track_index,
                    index,
                    clip,
                    frame,
                    shift,
                    busy: None,
                };
                let (started, filled) = (Instant::now(), self.background.filled().0);
                self.draw_clip(at, surface, cleared)?;
                let took = self.background.since(started, filled);
                self.spent.drew(track_index, index, took);
            }
            Some(Playing::Transition {
                from,
                to,
                entering,
                step,
            }) => {
                if !from.1.changes_picture() && !to.1.changes_picture() {
                    return Ok(());
                }
                // Each clip keeps the other's decoder for itself.
                let outgoing = ClipAt {
                    track: track_index,
                    index: from.0,
                    clip: from.1,
                    frame,
                    shift,
                    busy: Some(to.0),
                };
                let incoming = ClipAt {
                    index: to.0,
                    clip: to.1,
                    busy: Some(from.0),
                    ..outgoing
                };
                let (started, filled) = (Instant::now(), self.background.filled().0);
                self.draw_transition(
                    &entering.style,
                    entering.frames(),
                    entering.progress(step),
                    outgoing,
                    incoming,
                    surface,
                    cleared,
                )?;
                let half = self.background.since(started, filled) / 2;
                self.spent.drew(track_index, from.0, half);
                self.spent.drew(track_index, to.0, half);
            }
        }
        Ok(())
    }

    /// The decoder for clip `clip_index` among a track's `slots` (at most
    /// `most`), reusing one that reads the same file unless clip `busy`
    /// needs it during this frame.
    fn reader<'s>(
        slots: &'s mut Vec<(Reading, usize, VideoReader)>,
        most: usize,
        (threads, shrink): (usize, f64),
        clip_index: usize,
        media: &Media,
        busy: Option<usize>,
    ) -> Result<&'s mut VideoReader> {
        let path = &(media.path.clone(), media.rate);
        let found = slots
            .iter()
            .position(|slot| slot.1 == clip_index)
            .or_else(|| {
                // The one that read the latest clip is likely furthest along.
                (0..slots.len())
                    .filter(|&at| slots[at].0 == *path && Some(slots[at].1) != busy)
                    .max_by_key(|&at| slots[at].1)
            });
        let at = match found {
            Some(at) => at,
            None => {
                let mut reader = VideoReader::open_at_rate(&media.path, media.rate, threads)?;
                reader.shrink(shrink);
                let opened = (path.clone(), clip_index, reader);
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
}

impl Group<'_> {
    /// Draws frame `inside` of the composition by itself on a canvas of
    /// `size`, and gives it as a picture that is transparent wherever its
    /// clips drew nothing.
    fn draw(&mut self, inside: i64, size: (u32, u32)) -> Result<Yuv420<'_>> {
        self.draw_window(inside, size, (0, 0, size.0, size.1))
    }

    /// Draws only the even-aligned `window` `(x, y, width, height)` of frame
    /// `inside` laid out on `canvas`: allocates and paints only the window's
    /// pixels, shifted by `(-x, -y)`.
    fn draw_window(
        &mut self,
        inside: i64,
        canvas: (u32, u32),
        (wx, wy, ww, wh): (u32, u32, u32, u32),
    ) -> Result<Yuv420<'_>> {
        let (width, height) = (ww as usize, wh as usize);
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
        let strides = [ww, ww / 2, ww / 2];
        {
            let [y, u, v] = &mut self.picture;
            let mut picture = Yuv420Mut {
                width: ww,
                height: wh,
                planes: [y, u, v],
                strides,
            };
            let [y, u, v] = &mut self.cover;
            let mut cover = Yuv420Mut {
                width: ww,
                height: wh,
                planes: [y, u, v],
                strides,
            };
            let mut surface = Surface {
                picture: &mut picture,
                cover: Some(&mut cover),
                canvas,
            };
            self.compositor.draw_on(
                inside,
                &mut surface,
                &mut true,
                [-(wx as f32), -(wy as f32)],
            )?;
        }
        // What was drawn is blended with the black under it wherever it
        // only partly covers a pixel; as a layer, it needs its own colors.
        own_colors(&mut self.picture, &self.cover);
        let [y, u, v] = &self.picture;
        Ok(Yuv420 {
            width: ww,
            height: wh,
            planes: [y, u, v],
            strides,
            alpha: Some((&self.cover[0], ww)),
        })
    }
}

/// What the canvas shows where no clip covers it: one Y'CbCr color, or a
/// gradient drawn once for each size of canvas, and again only when it
/// has moved.
#[derive(Clone)]
struct Background {
    color: [u8; 3],
    gradient: Option<Arc<Painted>>,
    /// How long filling canvases with it has taken, in nanoseconds, and
    /// how many times it was done: shared by its copies, the
    /// compositions' among them, so the clip of a composition is not
    /// blamed for it.
    fills: Arc<[AtomicU64; 2]>,
}

/// A background gradient as written, the moment of the output frame being
/// drawn (shared with the compositors of compositions, which draw the
/// same background), and by canvas size the gradient last drawn with its
/// picture.
struct Painted {
    gradient: project::Gradient,
    seconds: AtomicU64,
    pictures: Mutex<HashMap<(u32, u32), BackgroundPicture>>,
}

/// A background gradient as it was last drawn, and its picture.
type BackgroundPicture = (gradient::Gradient, Arc<text::Sprite>);

impl Background {
    fn of(timeline: &Timeline) -> Self {
        Background {
            color: cpu::rgb_to_yuv709(timeline.background),
            gradient: timeline.background_gradient.as_ref().map(|gradient| {
                Arc::new(Painted {
                    gradient: gradient.clone(),
                    seconds: AtomicU64::new(0f64.to_bits()),
                    pictures: Mutex::new(HashMap::new()),
                })
            }),
            fills: Arc::default(),
        }
    }

    /// How long filling canvases with the background has taken so far,
    /// and how many times it was done.
    fn filled(&self) -> (Duration, u64) {
        let [nanos, count] = &*self.fills;
        (
            Duration::from_nanos(nanos.load(Ordering::Relaxed)),
            count.load(Ordering::Relaxed),
        )
    }

    /// The time since `started`, but for what filling canvases with the
    /// background took after it had taken `filled`.
    fn since(&self, started: Instant, filled: Duration) -> Duration {
        let filling = self.filled().0.saturating_sub(filled);
        started.elapsed().saturating_sub(filling)
    }

    /// Shows the background as it is `seconds` into the output, for a
    /// gradient that moves.
    fn at(&self, seconds: f64) {
        if let Some(painted) = &self.gradient {
            painted.seconds.store(seconds.to_bits(), Ordering::Relaxed);
        }
    }

    /// Fills the canvas with the background unless `cleared` says that
    /// was done already, and notes that it was.
    fn fill_first(&self, canvas: &mut Yuv420Mut<'_>, cleared: &mut bool) {
        if !*cleared {
            self.fill(canvas);
            *cleared = true;
        }
    }

    /// Fills the whole canvas with the background, and counts the time
    /// it takes.
    fn fill(&self, canvas: &mut Yuv420Mut<'_>) {
        let started = Instant::now();
        self.paint(canvas);
        let [nanos, count] = &*self.fills;
        nanos.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        count.fetch_add(1, Ordering::Relaxed);
    }

    /// Fills the whole canvas with the background.
    fn paint(&self, canvas: &mut Yuv420Mut<'_>) {
        let Some(painted) = &self.gradient else {
            cpu::clear(canvas, self.color);
            return;
        };
        let (width, height) = (canvas.width, canvas.height);
        let seconds = f64::from_bits(painted.seconds.load(Ordering::Relaxed));
        let shown = sprite::gradient_at(&painted.gradient, seconds);
        let picture = {
            let mut pictures = painted
                .pictures
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match pictures.get(&(width, height)) {
                // Where it holds still, the picture already drawn.
                Some((drawn, picture)) if *drawn == shown => picture.clone(),
                _ => {
                    let even = |side: u32| side.max(2).div_ceil(2) * 2;
                    let picture = Arc::new(gradient::picture(&shown, even(width), even(height)));
                    pictures.insert((width, height), (shown, picture.clone()));
                    picture
                }
            }
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_frames_are_independent_of_seek_and_piece_boundaries() {
        use crate::stills::Canvas;
        let json = r#"{"version":1,"output":{"width":160,"height":90,"fps":24},
            "tracks":[{"id":"v","kind":"video","clips":[{"id":"c","start":0,"duration":4,
              "plane":{"tilt":[15,25],"camera":{"depth":[{"t":0,"v":0},{"t":4,"v":1.1}]}},
              "shape":{"size":[0.5,0.5]},"mask":{"kind":"ellipse","size":[0.8,0.8]}}]}]}"#;
        let project = dukcut_core::Project::parse(json).unwrap();
        let timeline =
            dukcut_core::resolve(&project, std::path::Path::new("."), &mut |_| unreachable!())
                .unwrap();
        let draw = |start, end| {
            let mut canvas = Canvas::for_timeline(&timeline, None);
            let mut compositor = canvas.compositor(&timeline);
            for frame in start..=end {
                canvas.draw(&mut compositor, frame).unwrap();
            }
            canvas.planes
        };
        for frame in [47, 48, 49, 86] {
            let full = draw(0, frame);
            assert_eq!(full, draw(frame, frame));
            assert_eq!(full, draw(42, frame));
            if frame == 48 {
                assert!(full[0].contains(&235));
                assert!(full[0].contains(&16));
            }
        }
    }

    #[test]
    fn compositions_in_one_drawn_larger_are_drawn_within_what_it_leaves() {
        // One composition at scale 1.5 playing one at 2 playing one at 2:
        // the outer is shown larger than √2 times its size, so it is drawn
        // on a canvas twice as large, four canvases of pixels, all of the
        // budget; those inside are drawn on canvases no larger, though
        // shown larger still.
        let json = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "compositions": {
                "dot": {"tracks": [{"id": "d", "kind": "video", "clips": [
                    {"id": "s", "shape": {"size": [0.1, 0.1]}, "start": 0, "duration": 1}]}]},
                "middle": {"tracks": [{"id": "m", "kind": "video", "clips": [
                    {"id": "b", "composition": "dot", "start": 0, "duration": 1, "scale": 2}]}]},
                "outer": {"tracks": [{"id": "o", "kind": "video", "clips": [
                    {"id": "a", "composition": "middle", "start": 0, "duration": 1, "scale": 2}]}]}},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "c", "composition": "outer", "start": 0, "duration": 1, "scale": 1.5}]}]}"#;
        let project = dukcut_core::Project::parse(json).unwrap();
        let timeline =
            dukcut_core::resolve(&project, std::path::Path::new("."), &mut |_| unreachable!())
                .unwrap();
        let mut compositor = Compositor::new(&timeline);
        let [mut y, mut u, mut v] = [320 * 180, 160 * 90, 160 * 90].map(|size| vec![0; size]);
        let mut canvas = Yuv420Mut {
            width: 320,
            height: 180,
            planes: [&mut y, &mut u, &mut v],
            strides: [320, 160, 160],
        };
        compositor.draw(0, &mut canvas).unwrap();
        let outer = &compositor.groups[&(0, 0)];
        let middle = &outer.compositor.groups[&(0, 0)];
        let inner = &middle.compositor.groups[&(0, 0)];
        for group in [outer, middle, inner] {
            // The outer composition takes all of the budget (virtual 640×360),
            // and visible-window clipping allocates strictly fewer pixels than
            // the full 640×360 canvas at every level.
            assert!(group.picture[0].len() < 640 * 360);
            assert_eq!(group.compositor.budget, 1.0);
        }
        // Each deeper zoom shows a smaller window still.
        assert!(middle.picture[0].len() < outer.picture[0].len());
        assert!(inner.picture[0].len() < middle.picture[0].len());
    }

    #[test]
    fn sharp_variant_and_offscreen_zoomed_composition_use_visible_window() {
        // A 9:16 sharp cover variant of a 16:9 canvas (320×180 → 180×320)
        // enlarges the virtual canvas to 640×360 (230,400 px), but only the
        // center vertical strip (~210×360 ≈ 76k px) is visible and allocated.
        let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 10},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "dot", "shape": {"kind": "ellipse", "size": [0.25, 0.4], "color": "#ffffff"},
                 "start": 0, "duration": 1}]}],
            "variants": {"tall": {"width": 180, "height": 320}}}"##;
        let project = dukcut_core::Project::parse(json).unwrap();
        let base =
            dukcut_core::resolve(&project, std::path::Path::new("."), &mut |_| unreachable!())
                .unwrap();
        let timeline = dukcut_core::timeline::variant::fit(base, &project.variants["tall"], true);
        let mut compositor = Compositor::new(&timeline);
        let [mut y, mut u, mut v] = [180 * 320, 90 * 160, 90 * 160].map(|n| vec![0; n]);
        let mut canvas = Yuv420Mut {
            width: 180,
            height: 320,
            planes: [&mut y, &mut u, &mut v],
            strides: [180, 90, 90],
        };
        compositor.draw(0, &mut canvas).unwrap();
        let group = &compositor.groups[&(0, 0)];
        // Full enlarged canvas would be 640×360 = 230,400 px; the visible
        // window is less than half of that.
        assert!(
            group.picture[0].len() < 640 * 360 / 2,
            "expected visible window < half of 640×360, got {} px",
            group.picture[0].len()
        );

        // A zoomed composition panned completely off-screen allocates nothing.
        let offscreen = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 10},
            "compositions": {"card": {"tracks": [{"id": "c", "kind": "video", "clips": [
                {"id": "s", "shape": {"size": [1, 1]}, "start": 0, "duration": 1}]}]}},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "away", "composition": "card", "start": 0, "duration": 1,
                 "scale": 2, "position": [6, 0]}]}]}"#;
        let project = dukcut_core::Project::parse(offscreen).unwrap();
        let timeline =
            dukcut_core::resolve(&project, std::path::Path::new("."), &mut |_| unreachable!())
                .unwrap();
        let mut compositor = Compositor::new(&timeline);
        let [mut y, mut u, mut v] = [320 * 180, 160 * 90, 160 * 90].map(|n| vec![0; n]);
        let mut canvas = Yuv420Mut {
            width: 320,
            height: 180,
            planes: [&mut y, &mut u, &mut v],
            strides: [320, 160, 160],
        };
        compositor.draw(0, &mut canvas).unwrap();
        assert!(compositor.groups[&(0, 0)].picture[0].is_empty());
    }
}
