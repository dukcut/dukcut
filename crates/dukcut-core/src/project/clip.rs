//! A clip on a track and how it plays.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Animated, BlendMode, ChromaKey, ClipAudio, Color, Effects, Grade, LumaKey, Marker, Mask, Matte,
    MotionBlur, Scale, Shake, Shape, Text, Transition, Visualizer, black, fixed_one, fixed_origin,
    fixed_scale_one, fixed_zero, is_black, is_default, is_fixed_one, is_fixed_origin,
    is_fixed_scale_one, is_fixed_zero, is_zero,
};

/// Something placed on the timeline: a stretch of an asset, a piece of
/// text, a shape, a composition, or an adjustment of what is beneath it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// Unique among all clips. Stays the same across edits.
    #[serde(default)]
    pub id: String,
    /// Id of the asset to play. A clip has exactly one of `asset`, `text`, `shape`, `scene`, `visualizer`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Text to draw. A clip has exactly one of `asset`, `text`, `shape`, `scene`, `visualizer`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
    /// A shape to draw. A clip has exactly one of `asset`, `text`, `shape`, `scene`, `visualizer`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// Objects rendered together with depth testing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Box<super::Scene>>,
    /// Pictures that follow the sound: a waveform, spectrum bars or a
    /// level, drawn like a shape. A clip has exactly one of `asset`,
    /// `text`, `shape`, `scene`, `visualizer`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visualizer: Option<Visualizer>,
    /// Id of the composition to play: its clips, drawn and heard as one
    /// unit that this clip's `scale`, `position`, `opacity`, `rotation`,
    /// `shake`, `grade`, `effects`, fades, transition, `gain_db` and `audio` apply
    /// to as a whole. A clip has exactly one of `asset`, `text`, `shape`,
    /// `visualizer`, `composition` and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composition: Option<String>,
    /// Values for the composition's `params`, by name; the others keep
    /// the composition's own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// Makes the clip an adjustment clip: it draws nothing of its own and
    /// applies its `scale`, `position`, `rotation`, `shake`, `grade` and
    /// `effects` to everything drawn beneath it, inside its `mask`, mixed in by its
    /// `opacity` and fades. A clip has
    /// exactly one of `asset`, `text`, `shape`, `scene`, `visualizer`, `composition`
    /// and `adjustment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjustment: Option<Adjustment>,
    /// Where the clip begins on the timeline, in seconds.
    pub start: f64,
    /// Offset into the asset or composition where playback begins, in seconds.
    #[serde(rename = "in", default, skip_serializing_if = "is_zero")]
    pub source_in: f64,
    /// How long the clip plays, in seconds.
    pub duration: f64,
    /// Playback speed: `2` plays the asset twice as fast, `0.5` at half
    /// speed. `duration` stays the clip's length on the timeline, so it reads
    /// `duration × speed` seconds of the asset from `in`. `0` holds the
    /// frame at `in` for the whole clip, silently (a freeze frame).
    /// Otherwise between 0.1 and 10, or between -10 and -0.1 to play
    /// backwards: `-1` plays the same stretch of the asset, `in` to
    /// `in + duration × 1`, from its end back to `in`. Can be animated for
    /// a speed ramp, with every keyframe between 0.1 and 10 or every one
    /// between -10 and -0.1: the clip then reads as much of the asset as
    /// the speeds along it add up to.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub speed: Animated<f64>,
    /// How the sound of a sped-up or slowed-down clip follows `speed`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub pitch: Pitch,
    /// How the pictures of an asset are made where output frames and
    /// source frames do not line up one to one: in slow motion, along a
    /// ramp, played faster, or from a source with another frame rate.
    #[serde(default, skip_serializing_if = "is_default")]
    pub frames: Frames,
    /// The part of the asset's picture, or of a composition, to show, as
    /// `[x, y, width, height]` fractions of it: `[0.5, 0, 0.5, 1]` is its
    /// right half. The whole picture when omitted. Can be animated; its
    /// edges fall on even pixels of the asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Animated<[f64; 4]>>,
    /// How the picture is sized onto the canvas before `scale` applies.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: Fit,
    /// Rounds the corners of the picture of an asset or a composition, as a fraction of the canvas
    /// height at scale 1. Past half the picture's shorter side the corners
    /// meet, so a large value turns a square picture into a circle. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub radius: Animated<f64>,
    /// Size multiplier applied after `fit`: one number (`1.5`) or `[sx, sy]`
    /// per axis. Negative values flip across that axis (`[-1, 1]` mirrors
    /// horizontally, `[1, -1]` flips vertically). Can be animated.
    #[serde(
        default = "fixed_scale_one",
        skip_serializing_if = "is_fixed_scale_one"
    )]
    pub scale: Animated<Scale>,
    /// Center offset from the canvas center: `[1, 1]` is the bottom-right corner. Can be animated.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub position: Animated<[f64; 2]>,
    /// Pivot point for `scale` and `rotation`, relative to the picture's
    /// center: `[0, 0]` is the middle (default), `[-1, -1]` is the top-left
    /// corner, `[1, 1]` is the bottom-right corner. Can be animated.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub anchor: Animated<[f64; 2]>,
    /// From 0 (invisible) to 1 (opaque). Can be animated.
    #[serde(default = "fixed_one", skip_serializing_if = "is_fixed_one")]
    pub opacity: Animated<f64>,
    /// Turns the picture about its own center, in degrees clockwise. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub rotation: Animated<f64>,
    /// Project this clip through a perspective camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<Box<Plane>>,
    /// Jitters the picture like a shaken camera, about where `position`,
    /// `rotation` and `scale` put it; on an adjustment clip, everything
    /// beneath it. `{}` is a typical shake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shake: Option<Shake>,
    /// Blurs what moves during each frame along the way it moves, as a
    /// camera's open shutter would: the motion of `scale`, `position`,
    /// `rotation` and `shake` (on an adjustment clip, of everything beneath
    /// it), and the motion inside its footage. `{}` blurs both at a
    /// half-frame shutter. Takes the place of `output.motion_blur`;
    /// `{"shutter": 0}` turns that off for this clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<MotionBlur>,
    /// Shows only the part of what the clip draws that lies inside a
    /// shape, which can move and change size. It applies before `grade` and `effects`, and the shadow
    /// follows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
    /// A soft shadow cast by what the clip draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// Color correction of what the clip draws: brightness, contrast,
    /// saturation, white balance and so on. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "Grade::is_neutral")]
    pub grade: Grade,
    /// Filters over what the clip draws: blur, sharpen, vignette. None when
    /// omitted.
    #[serde(default, skip_serializing_if = "Effects::is_neutral")]
    pub effects: Effects,
    /// Makes a color of the picture transparent, such as a green or blue
    /// screen. Applies first, before `mask`, `grade` and everything else
    /// that follows the clip's outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chroma_key: Option<ChromaKey>,
    /// Makes the dark (or bright) parts of the picture transparent, such
    /// as the black around smoke or sparks. Applies after `chroma_key` and
    /// before everything else that follows the clip's outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luma_key: Option<LumaKey>,
    /// Shows the picture only where another video track's picture says, at
    /// the same moment: through animated text, a moving shape, a logo, a
    /// brush stroke. That track is not drawn itself. Applies to the
    /// picture as it lands on the canvas: placed, faded and motion
    /// blurred, before its shadow and blend mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte: Option<Matte>,
    /// How the picture combines with what is beneath it, defined on
    /// R'G'B': `normal` (the default) covers it, `multiply` darkens,
    /// `screen` lightens and so on. Mixed in by the picture's own
    /// transparency and `opacity`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: BlendMode,
    /// Seconds over which picture and sound fade in at the start of the clip.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: f64,
    /// Seconds over which picture and sound fade out at the end of the clip.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: f64,
    /// How the clip takes over from the clip that ends where it starts on
    /// the same track. The transition is centred on the cut: both clips
    /// play on into their spare source for half of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    /// Volume change in decibels. Can be animated.
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub gain_db: Animated<f64>,
    /// Silences the clip's own audio.
    #[serde(default, skip_serializing_if = "is_default")]
    pub mute: bool,
    /// Plays the asset over and over for the clip's whole `duration`:
    /// past the asset's end it starts again from its beginning (`in` is
    /// only where the first pass starts), so a short animated GIF or a
    /// few seconds of video can fill any length. For moving pictures
    /// only; a looping clip plays no sound.
    #[serde(rename = "loop", default, skip_serializing_if = "is_default")]
    pub looped: bool,
    /// Sound processing of the clip: which channels of its source it
    /// plays, filters, EQ, a noise gate, a compressor and pan, in that
    /// order, before the track's own `audio`. Unchanged when omitted.
    #[serde(default, skip_serializing_if = "is_default")]
    pub audio: ClipAudio,
    /// Free text about the clip. Changes nothing that is rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Markers on moments of the clip's source, in the seconds of its asset
    /// or composition (like `in`): they move with the clip, are hidden
    /// while trimmed away and go with the half that shows them when it is
    /// split.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

impl Clip {
    /// Where the clip ends on the timeline.
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    /// Seconds of the asset that the first `seconds` of the clip play,
    /// whichever way it plays them; negative before its start.
    pub fn source_seconds(&self, seconds: f64) -> f64 {
        match self.speed.reverses() {
            true => -self.speed.integral(seconds),
            false => self.speed.integral(seconds),
        }
    }

    /// Whether the clip plays its asset backwards: its speed is negative.
    pub fn reversed(&self) -> bool {
        self.speed.reverses()
    }

    /// The second of its source (the seconds of `in`) the clip shows
    /// `seconds` after its start, whichever way it plays; outside the
    /// clip too. A freeze frame counts as playing at speed 1 here, so
    /// that each of its moments has a place.
    pub fn source_at(&self, seconds: f64) -> f64 {
        if self.speed == Animated::Fixed(0.0) {
            return self.source_in + seconds;
        }
        match self.reversed() {
            true => {
                self.source_in + self.source_seconds(self.duration) - self.source_seconds(seconds)
            }
            false => self.source_in + self.source_seconds(seconds),
        }
    }

    /// Seconds from the clip's start at which it shows `source` seconds of
    /// its source: the inverse of [`Self::source_at`]. Negative, or past
    /// its duration, when that moment is trimmed away.
    pub fn seconds_showing(&self, source: f64) -> f64 {
        if self.speed == Animated::Fixed(0.0) {
            return source - self.source_in;
        }
        let pace = self.speed.magnitude();
        match self.reversed() {
            true => pace.seconds_for(self.source_in + self.source_seconds(self.duration) - source),
            false => pace.seconds_for(source - self.source_in),
        }
    }

    /// The `in` of what is left of the clip when `head` seconds are taken
    /// off its start and `tail` off its end (negative lengthens it), so
    /// that it shows the same frames where it still plays. Forwards, `in`
    /// follows the head; played backwards, the clip ends on `in`, so it
    /// follows the tail.
    pub fn in_after_trim(&self, head: f64, tail: f64) -> f64 {
        match self.reversed() {
            true => {
                self.source_in + self.source_seconds(self.duration)
                    - self.source_seconds(self.duration - tail)
            }
            false => self.source_in + self.source_seconds(head),
        }
    }

    /// Moves every animation key by `seconds`, keeping animations in place
    /// on the timeline when the clip's start moves the other way.
    pub fn shift_keys(&mut self, seconds: f64) {
        self.scale.shift(seconds);
        self.position.shift(seconds);
        self.anchor.shift(seconds);
        self.opacity.shift(seconds);
        self.rotation.shift(seconds);
        if let Some(plane) = &mut self.plane {
            plane.depth.shift(seconds);
            plane.tilt.shift(seconds);
            plane.camera.shift_keys(seconds);
        }
        if let Some(scene) = &mut self.scene {
            scene.shift_keys(seconds);
        }
        self.gain_db.shift(seconds);
        self.audio.pan.shift(seconds);
        self.speed.shift(seconds);
        self.radius.shift(seconds);
        if let Some(crop) = &mut self.crop {
            crop.shift(seconds);
        }
        if let Some(shake) = &mut self.shake {
            shake.shift(seconds);
        }
        if let Some(blur) = &mut self.motion_blur {
            blur.shift(seconds);
        }
        if let Some(text) = &mut self.text {
            text.color.shift(seconds);
            text.shift_keys(seconds);
        }
        if let Some(shape) = &mut self.shape {
            shape.shift_keys(seconds);
        }
        if let Some(visualizer) = &mut self.visualizer {
            visualizer.color.shift(seconds);
            if let Some(gradient) = &mut visualizer.gradient {
                gradient.shift(seconds);
            }
        }
        if let Some(mask) = &mut self.mask {
            mask.size.shift(seconds);
            mask.position.shift(seconds);
            mask.radius.shift(seconds);
            mask.feather.shift(seconds);
        }
        self.grade
            .values_mut()
            .into_iter()
            .for_each(|(_, value)| value.shift(seconds));
        self.effects.shift(seconds);
        if let Some(lut) = &mut self.grade.lut {
            lut.intensity.shift(seconds);
        }
        for curve in self.grade.curves.all_mut() {
            curve.shift(seconds);
        }
        if let Some(key) = &mut self.chroma_key {
            key.tolerance.shift(seconds);
            key.softness.shift(seconds);
            key.spill.shift(seconds);
        }
        if let Some(key) = &mut self.luma_key {
            key.shift(seconds);
        }
    }

    /// After an edit changed where the clip begins or ends (its keys
    /// already shifted): the timed words of its text that are no longer
    /// inside it are dropped, see [`Text::keep_words_within`]. `false`
    /// when none would be left.
    pub fn keep_words(&mut self) -> bool {
        let duration = self.duration;
        self.text
            .as_mut()
            .is_none_or(|text| text.keep_words_within(duration))
    }
}

/// What an adjustment clip is: it has no settings of its own, `{}`. Its
/// `scale`, `position`, `rotation`, `shake`, `grade`, `effects`, `mask`,
/// `opacity` and fades say what it does.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Adjustment {}

/// A soft shadow cast by a clip's visible shape: the letters of text, the
/// outline of a shape, the rounded rectangle of a picture. Lengths are
/// fractions of the canvas height at scale 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    #[serde(default = "black", skip_serializing_if = "is_black")]
    pub color: Color,
    /// From 0 to 1, before the clip's own opacity.
    #[serde(
        default = "default_shadow_opacity",
        skip_serializing_if = "is_default_shadow_opacity"
    )]
    pub opacity: f64,
    /// How far the shadow falls from the clip, `[right, down]`. It keeps
    /// this direction when the clip rotates.
    #[serde(
        default = "default_shadow_offset",
        skip_serializing_if = "is_default_shadow_offset"
    )]
    pub offset: [f64; 2],
    /// How soft its edge is, like the blur radius of a CSS shadow. 0 is a sharp copy of the shape.
    #[serde(
        default = "default_shadow_blur",
        skip_serializing_if = "is_default_shadow_blur"
    )]
    pub blur: f64,
}

fn default_shadow_opacity() -> f64 {
    0.5
}

fn is_default_shadow_opacity(opacity: &f64) -> bool {
    *opacity == default_shadow_opacity()
}

fn default_shadow_offset() -> [f64; 2] {
    [0.0, 0.01]
}

fn is_default_shadow_offset(offset: &[f64; 2]) -> bool {
    *offset == default_shadow_offset()
}

fn default_shadow_blur() -> f64 {
    0.01
}

fn is_default_shadow_blur(blur: &f64) -> bool {
    *blur == default_shadow_blur()
}

/// How a clip's sound follows its `speed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Pitch {
    /// The sound is stretched in time and keeps its pitch, as editors do by
    /// default. Best between speeds 0.5 and 2.
    #[default]
    Keep,
    /// The sound is resampled, so its pitch rises and falls with the speed,
    /// like a tape played faster or slower.
    Shift,
}

/// How a clip's pictures follow its `speed` and its source's frame rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Frames {
    /// Each output frame shows the source frame on screen at its time:
    /// slow motion repeats frames and fast motion skips them.
    #[default]
    Nearest,
    /// Between two source frames, a mix of both weighted by how close
    /// each is; an output frame that spans several source frames (fast
    /// motion, a source with more frames per second) is their average,
    /// of at most 8. A time on a source frame shows that frame as it is.
    Blend,
    /// Between two source frames, a picture made by following the motion
    /// between them, so a moving thing shows once, part of the way along,
    /// instead of twice, faded; where the motion cannot be followed, the
    /// mix `blend` shows. Fast motion averages frames as `blend` does, and
    /// a time on a source frame shows that frame as it is.
    Flow,
}

impl Frames {
    pub fn name(self) -> &'static str {
        match self {
            Frames::Nearest => "nearest",
            Frames::Blend => "blend",
            Frames::Flow => "flow",
        }
    }
}

/// How a picture is sized onto the canvas before `scale` applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Largest size that fits entirely, keeping aspect ratio.
    #[default]
    Contain,
    /// Smallest size that covers the canvas, keeping aspect ratio.
    Cover,
    /// Exactly the canvas size, ignoring aspect ratio.
    Stretch,
}

/// A flat picture in perspective, with distances in canvas heights.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plane {
    /// Sort a run of participating planes back to front by animated depth.
    #[serde(default, skip_serializing_if = "is_default")]
    pub depth_sort: bool,
    #[serde(default = "fixed_zero", skip_serializing_if = "is_fixed_zero")]
    pub depth: Animated<f64>,
    /// Pitch and yaw in degrees.
    #[serde(default = "fixed_origin", skip_serializing_if = "is_fixed_origin")]
    pub tilt: Animated<[f64; 2]>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub camera: Camera,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<super::CameraPath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orbit: Option<super::Orbit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focal_mm: Option<Animated<f64>>,
    pub sensor_height_mm: f64,
    pub position: Animated<[f64; 2]>,
    pub depth: Animated<f64>,
    pub tilt: Animated<[f64; 2]>,
    /// Vertical field of view in degrees.
    pub fov: Animated<f64>,
    pub near: f64,
}

impl Plane {
    pub fn is_fixed(&self) -> bool {
        self.depth.fixed().is_some()
            && self.tilt.fixed().is_some()
            && self.camera.motion_fixed()
            && self.camera.position.fixed().is_some()
            && self.camera.depth.fixed().is_some()
            && self.camera.tilt.fixed().is_some()
            && self.camera.fov.fixed().is_some()
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: fixed_origin(),
            depth: fixed_zero(),
            tilt: fixed_origin(),
            path: None,
            orbit: None,
            focal_mm: None,
            sensor_height_mm: 24.,
            fov: Animated::Fixed(2.0 * 0.5_f64.atan().to_degrees()),
            near: 0.01,
        }
    }
}
