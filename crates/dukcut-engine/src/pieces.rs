//! Splits a render into pieces that can be encoded independently, in
//! parallel, and reused from a cache when nothing in them changed.
//!
//! A piece is a short run of frames during which the same clips are on
//! screen. Its cache key describes what those frames show, not where they
//! sit on the timeline, so pieces after an edit that only shifts things
//! (a ripple trim, a cut) are found in the cache unchanged.

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use dukcut_core::caption::{self, Timing};
use dukcut_core::project::{Align, BlendMode, Entrance, Frames, Phase, Text};
use dukcut_core::{Clip, Font, FrameRate, Playing, Source, Time, Timeline, Track};
use dukcut_media::SoundPackets;
use dukcut_render::flow;

use crate::plan::CopySegment;

/// Bump when encoded pieces from older versions must not be reused.
/// 2: sources are converted from their own colour space (pieces from 1 may
/// show RGB and BT.601 sources with the wrong matrix).
/// 3: pictures blend the pixels they partly cover at their edges (pieces
/// from 2 show them snapped to whole pixels).
/// 4: shapes are drawn at their exact size, and pictures one pixel wide or
/// tall show their chroma (pieces from 3 show shapes rounded up to even
/// sizes and thin ones without their color).
const FORMAT: u32 = 4;
/// Longest piece, in seconds. Shorter pieces mean finer reuse and more
/// parallelism, at the cost of a keyframe at the start of each.
const PIECE_SECONDS: f64 = 2.0;

pub(crate) enum Piece<'a> {
    /// Packets taken from a source file.
    Copy(&'a CopySegment),
    /// Frames to composite and encode, or fetch from the cache.
    Encode { frames: Range<i64>, key: String },
}

/// Divides `frames` into pieces around the stretches in `copies`.
/// `settings` describes everything outside the timeline that shapes the
/// encoded bytes (codec options and the like).
pub(crate) fn split<'a>(
    timeline: &Timeline,
    frames: &Range<i64>,
    copies: &'a [CopySegment],
    settings: &str,
) -> Result<Vec<Piece<'a>>> {
    let length = ((timeline.fps.as_f64() * PIECE_SECONDS).round() as i64).max(1);
    // Wherever a picture or a transition starts or ends, what is on screen
    // changes.
    let mut edges: Vec<i64> = timeline.edges(true);
    edges.extend([0, timeline.frames]);
    edges.sort_unstable();
    edges.dedup();
    // Boundaries are counted from each edge, never from the start of the
    // timeline, so they move along with the clips when an edit shifts them.
    let boundaries: Vec<i64> = edges
        .windows(2)
        .flat_map(|pair| (pair[0]..pair[1]).step_by(length as usize))
        .chain([timeline.frames])
        .collect();

    let common = common(timeline, settings);
    let mut pieces = Vec::new();
    let mut copies = copies.iter().peekable();
    let mut at = frames.start;
    while at < frames.end {
        if let Some(copy) = copies.next_if(|copy| copy.frames.start == at) {
            at = copy.frames.end;
            pieces.push(Piece::Copy(copy));
            continue;
        }
        let next_boundary = boundaries[boundaries.partition_point(|boundary| *boundary <= at)];
        let next_copy = copies.peek().map_or(frames.end, |copy| copy.frames.start);
        let end = next_boundary.min(next_copy).min(frames.end);
        let key = hash(&format!(
            "{common} {} {}{}",
            end - at,
            on_screen(timeline, at, end)?,
            background_runs(timeline, at, end)
        ));
        pieces.push(Piece::Encode {
            frames: at..end,
            key,
        });
        at = end;
    }
    Ok(pieces)
}

/// What every piece of `timeline` shares: its size, rate and background,
/// and the `settings` that shape the bytes.
fn common(timeline: &Timeline, settings: &str) -> String {
    let mut common = format!(
        "{FORMAT} {settings} {}x{} {:?} {:?}",
        timeline.width, timeline.height, timeline.fps, timeline.background
    );
    // Only written when there is one, so older keys stay valid. One that
    // moves is written frame by frame instead (`background_runs`).
    if let Some(gradient) = &timeline.background_gradient
        && gradient.is_fixed()
    {
        common.push_str(&format!(" gradient {gradient:?}"));
    }
    common
}

/// The key of one frame of `timeline` drawn on its own, as the key of a
/// piece describes it: what it shows, not where it is, so the frame keeps
/// its key when an edit moves it and gets another when its picture changes.
/// `settings` tells apart what is made of the picture.
pub(crate) fn frame_key(timeline: &Timeline, frame: i64, settings: &str) -> Result<String> {
    Ok(hash(&format!(
        "{} 1 {}{}",
        common(timeline, settings),
        on_screen(timeline, frame, frame + 1)?,
        background_runs(timeline, frame, frame + 1)
    )))
}

/// What a background gradient that moves shows from `frame` to `end`:
/// each gradient with the number of frames it lasts, so a stretch where
/// it holds still has the same key wherever it falls. Empty for any other
/// background, whose keys stay as they were.
fn background_runs(timeline: &Timeline, frame: i64, end: i64) -> String {
    let Some(gradient) = timeline
        .background_gradient
        .as_ref()
        .filter(|gradient| !gradient.is_fixed())
    else {
        return String::new();
    };
    let mut runs: Vec<(i64, String)> = Vec::new();
    for at in frame..end {
        let seconds = timeline.fps.frame_time(at).as_secs_f64();
        let shown = format!("{:?}", crate::compose::gradient_at(gradient, seconds));
        match runs.last_mut() {
            Some((count, last)) if *last == shown => *count += 1,
            _ => runs.push((1, shown)),
        }
    }
    let runs: Vec<String> = runs
        .iter()
        .map(|(count, shown)| format!("{count}x{shown}"))
        .collect();
    format!(" background shows {}", runs.join(" "))
}

/// The part of [`frame_key`] that `clip`, of `timeline`, adds at frame
/// `frame` of that timeline.
pub(crate) fn clip_key(timeline: &Timeline, clip: &Clip, frame: i64) -> Result<String> {
    Ok(hash(&describe(timeline, clip, frame, frame + 1)?))
}

/// Everything that determines the pictures of a piece from `frame` to
/// `end`, during which the same clips are on screen.
fn on_screen(timeline: &Timeline, frame: i64, end: i64) -> Result<String> {
    let mut out = String::new();
    for (blend, clip) in timeline
        .tracks
        .iter()
        // A matte's track shows only in the clips it is the matte of.
        .filter(|track| !track.matte)
        .flat_map(|track| playing(track, frame))
    {
        // An adjustment clip changes what is beneath it, which is in the
        // key already.
        if !clip.changes_picture() {
            continue;
        }
        out.push_str(&blend);
        out.push_str(&describe(timeline, clip, frame, end)?);
        out.push_str(&heard(timeline, clip)?);
        // Only written for a clip with one, so other keys stay valid.
        if let Some(matte) = &clip.matte {
            write!(
                out,
                " matte {} {} {{",
                matte.from.name(),
                match matte.invert {
                    true => "inverted",
                    false => "as it is",
                }
            )?;
            for (blend, clip) in playing(&timeline.tracks[matte.track], frame) {
                if clip.changes_picture() {
                    out.push_str(&blend);
                    out.push_str(&describe(timeline, clip, frame, end)?);
                    out.push_str(&heard(timeline, clip)?);
                }
            }
            out.push('}');
        }
    }
    Ok(out)
}

/// The sound a visualizer clip of `timeline` shows, as a key that changes
/// whenever that sound does; empty for any other clip.
fn heard(timeline: &Timeline, clip: &Clip) -> Result<String> {
    Ok(match &clip.source {
        Source::Visualizer(visualizer) => format!(
            " hears {}",
            crate::listen::Hearing::of(timeline, visualizer.hears)?.key
        ),
        _ => String::new(),
    })
}

/// What `clip` (of `timeline`) shows from `frame` to `end` of that
/// timeline, apart from how it blends with a clip it moves into.
fn describe(timeline: &Timeline, clip: &Clip, frame: i64, end: i64) -> Result<String> {
    let fps = timeline.fps;
    let what = match &clip.source {
        Source::Media(media) => {
            // Only written when it is not 1, so older keys stay valid.
            let mut speed = match clip.is_sped() {
                true => format!(" speed {:?}", clip.speed),
                false => String::new(),
            };
            if clip.blends_frames() {
                match clip.frames {
                    // With the version of the motion it follows.
                    Frames::Flow => write!(speed, " frames flow {}", flow::VERSION)?,
                    _ => speed.push_str(" frames blend"),
                }
            }
            // Only written for a source turned upright, so the keys of
            // the others stay valid; earlier versions drew it as stored.
            if media.turned != (0, false) {
                write!(speed, " turned {:?}", media.turned)?;
            }
            // Likewise for a source with transparency: earlier versions
            // drew some opaque (VP8 and VP9 alpha) and let the colour of
            // clear pixels into their edges.
            if media.alpha {
                speed.push_str(" alpha");
            }
            // A loop shows frames past the end of its source wrapped
            // back to its start; a sequence's rate says which of its
            // files a source time shows.
            if media.looped {
                speed.push_str(" loop");
            }
            if let Some(rate) = media.rate {
                write!(speed, " rate {rate:?}")?;
            }
            format!(
                "{} {:?} {} {:?}{speed}",
                media_identity(media)?,
                media.picture,
                media.still,
                clip.source_time(frame, fps)
            )
        }
        Source::Text {
            text,
            font,
            word_fonts,
        } => {
            // The file drawn with, not the name that found it, so a font
            // installed or replaced draws the text again.
            let file = |font: &Option<Font>| -> Result<Option<String>> {
                Ok(match font.as_ref().and_then(Font::face) {
                    None => None,
                    Some((path, 0)) => Some(identity(path)?),
                    Some((path, index)) => Some(format!("{} face {index}", identity(path)?)),
                })
            };
            let font = file(font)?;
            // Only written when a word has a font, so other text keeps
            // its keys.
            let font = match word_fonts.is_empty() {
                true => format!("{font:?}"),
                false => format!(
                    "{font:?} word fonts {:?}",
                    word_fonts.iter().map(file).collect::<Result<Vec<_>>>()?
                ),
            };
            // How text is shaped and drawn: its version changes every key.
            let drawn = dukcut_render::text::VERSION;
            let described = match Timing::of(text, fps) {
                // How far its words get on each frame of the piece, not
                // when they are said: a piece after the last word looks
                // the same wherever the words fall.
                Some(timing) => format!(
                    "{:?} {font} words {}{}",
                    text.without_times(),
                    caption::runs(&timing, frame - clip.start_frame, end - clip.start_frame),
                    // Words that grow have been spaced apart since
                    // layout 2; only written for them, so other
                    // captions keep their keys.
                    match text.karaoke.as_ref().is_some_and(|karaoke| {
                        karaoke.active_scale > 1.0 || karaoke.entrance == Entrance::Pop
                    }) {
                        true => " layout 2",
                        false => "",
                    }
                ),
                // Times with no karaoke change nothing.
                None if !text.words.is_empty() && text.number.is_none() => {
                    format!("{:?} {font}", text.without_times())
                }
                // What its number shows on each frame of the piece, not
                // how it gets there: a piece where it holds looks the
                // same wherever it falls. Grown from an edge, it is also
                // placed by the widest it gets.
                None if text.number.is_some() => format!(
                    "{:?} {font} shows {}{}",
                    text.without_number(),
                    shown_runs(fps, clip, text, frame, end),
                    match text.align {
                        Align::Center => String::new(),
                        _ => format!(" widest {:?}", text.widest()),
                    }
                ),
                // Where its units are on each frame of the piece: as the
                // same text without `animate` where they are all in place.
                None => match moving_runs(fps, clip, frame, end) {
                    Some(runs) => format!(
                        "{:?} {font} animate {} {runs}",
                        text.at_rest(),
                        text.animation().map_or(String::new(), |a| a.key())
                    ),
                    None => format!("{:?} {font}", text.at_rest()),
                },
            };
            format!("{described} text {drawn}")
        }
        Source::Scene(scene) => format!("{scene:?}"),
        Source::Shape(shape) => format!("{shape:?}"),
        // The sound it shows is around these frames of the timeline (see
        // `heard`), and a waveform of the whole clip shows how far into
        // it they are.
        Source::Visualizer(visualizer) => format!(
            "visualizer {:?} frames {frame}..{end} of {}..{} {}",
            visualizer.look,
            clip.start_frame,
            clip.end_frame,
            dukcut_render::visualizer::VERSION
        ),
        // What it shows at this frame, wherever the composition is
        // defined and whatever it is called.
        Source::Composition(nested) => {
            let start = nested.frame_at(frame, clip.start_frame);
            let span = end - frame;
            format!(
                "composition{}{}{} {{{}}}",
                // Only written for a variant, so older keys stay valid.
                match nested.fitted {
                    true => format!(
                        " fitted {}x{}",
                        nested.timeline.width, nested.timeline.height
                    ),
                    false => String::new(),
                },
                match nested.looped {
                    true => " loop",
                    false => "",
                },
                "",
                on_screen(&nested.timeline, start, start + span)?
            )
        }
        Source::Adjustment => "adjustment".into(),
    };
    // Only a clip that fades, moves or changes pace looks different
    // depending on how far into it the piece starts.
    let progress = match looks_steady(clip) {
        true => String::new(),
        false => format!(
            "{} of {}",
            frame - clip.start_frame,
            clip.end_frame - clip.start_frame
        ),
    };
    let look = (
        &clip.crop,
        &clip.radius,
        clip.fit,
        &clip.scale,
        &clip.position,
        &clip.opacity,
        &clip.rotation,
        &clip.shadow,
        clip.fade_in,
        clip.fade_out,
    );
    // Only written when they change the picture, so older keys stay valid.
    let mut filters = String::new();
    if let Some(plane) = &clip.plane {
        filters.push_str(&format!(" plane {plane:?}"));
    }
    if clip.anchor != dukcut_core::project::Animated::Fixed([0.0, 0.0]) {
        filters.push_str(&format!(" anchor {:?}", clip.anchor));
    }
    if !clip.grade.is_neutral() {
        filters.push_str(&format!(" {:?}", clip.grade));
        // What the LUT file holds, not only where it is.
        if let Some(cube) = &clip.lut {
            filters.push_str(&format!(" lut {}", cube.digest));
        }
    }
    if !clip.effects.is_neutral() {
        filters.push_str(&format!(" {:?}", clip.effects));
    }
    if let Some(mask) = &clip.mask {
        filters.push_str(&format!(" {mask:?}"));
    }
    if crate::compose::region::blurs_part(clip) {
        filters.push_str(" blurred within its mask");
    }
    if let Some(key) = &clip.chroma_key {
        filters.push_str(&format!(" {key:?}"));
    }
    if let Some(key) = &clip.luma_key {
        filters.push_str(&format!(" {key:?}"));
    }
    // Where in its noise each frame is follows from the shake's phase
    // and how far into the clip the piece starts.
    if let Some(shake) = &clip.shake {
        filters.push_str(&format!(" {shake:?}"));
    }
    // Motion blur only where it can change the picture: what the clip
    // moves, and what moves in its footage, found and smeared by
    // versions of the estimator and the smear.
    if let Some(blur) = &clip.motion_blur
        && (clip.blurs_motion()
            || clip.blurs_footage()
            || (matches!(clip.source, Source::Scene(_)) && blur.footage))
    {
        filters.push_str(&format!(" {blur:?}"));
        if clip.blurs_footage() {
            write!(filters, " smear {} {}", flow::VERSION, flow::SMEAR_VERSION)?;
        }
    }
    // Text, shapes, visualizers and compositions shown past
    // `compose::SHARP` times the size they are drawn at have been drawn for
    // a larger canvas since this was written; only written for the pieces
    // where they are, so others keep their keys.
    let size = (timeline.width, timeline.height);
    if crate::compose::drawn_larger(clip, fps, frame..end, size) {
        filters.push_str(" drawn at its scale");
    }
    // What is beneath a blended clip is in the key before it.
    if clip.blend != BlendMode::Normal {
        filters.push_str(&format!(" blend {}", clip.blend.name()));
    }
    Ok(format!("[{what} {look:?}{filters} {progress}]"))
}

/// The clips a track shows at `frame`, the first of a transition's two
/// with the transition and how far it has gone, which changes every frame.
fn playing(track: &Track, frame: i64) -> Vec<(String, &Clip)> {
    match track.playing(frame) {
        None => Vec::new(),
        Some(Playing::Clip(_, clip)) => vec![(String::new(), clip)],
        Some(Playing::Transition {
            from,
            to,
            entering,
            step,
        }) => vec![
            (
                format!("[{:?} {step} of {}]", entering.style, entering.frames()),
                from.1,
            ),
            (String::new(), to.1),
        ],
    }
}

/// What a text with a number shows from `frame` to `end` of the
/// timeline: each text with the number of frames it lasts, `12x"0 users"`.
fn shown_runs(fps: FrameRate, clip: &Clip, text: &Text, frame: i64, end: i64) -> String {
    let mut runs: Vec<(i64, String)> = Vec::new();
    for at in frame..end {
        let shown = text.shown_at(clip.local_seconds(at, fps));
        match runs.last_mut() {
            Some((count, last)) if *last == shown => *count += 1,
            _ => runs.push((1, shown.into_owned())),
        }
    }
    runs.iter()
        .map(|(count, shown)| format!("{count}x{shown:?}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where the `animate` of a text clip is from `frame` to `end` of the
/// timeline: `in 3` frames into its entrance, `out 2` frames before its
/// last, `9xrest` for frames in place; `None` when every frame is.
fn moving_runs(fps: FrameRate, clip: &Clip, frame: i64, end: i64) -> Option<String> {
    let mut runs: Vec<(i64, String)> = Vec::new();
    let mut moves = false;
    for at in frame..end {
        let phase = match clip.text_phase(at, fps) {
            Phase::Rest => "rest".to_string(),
            Phase::Wave(..) => {
                format!("wave {} {}", at - clip.start_frame, clip.end_frame - 1 - at)
            }
            Phase::In(_) => format!("in {}", at - clip.start_frame),
            Phase::Out(_) => format!("out {}", clip.end_frame - 1 - at),
        };
        moves |= phase != "rest";
        match runs.last_mut() {
            Some((count, last)) if *last == phase => *count += 1,
            _ => runs.push((1, phase)),
        }
    }
    moves.then(|| {
        runs.iter()
            .map(|(count, phase)| format!("{count}x{phase}"))
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn looks_steady(clip: &Clip) -> bool {
    clip.fade_in == 0
        && clip.fade_out == 0
        && clip.scale.fixed().is_some()
        && clip.position.fixed().is_some()
        && clip.anchor.fixed().is_some()
        && clip.opacity.fixed().is_some()
        && clip.plane.as_ref().is_none_or(|p| p.is_fixed())
        && clip.rotation.fixed().is_some()
        && clip.shake.is_none()
        && clip.shutter_is_fixed()
        && clip.speed.fixed().is_some()
        && clip.looks_fixed()
        && clip.grade.is_fixed()
        && clip.effects.is_fixed()
}

/// A file's path, size and modification time: enough to notice it changed.
/// For an image sequence, those of all its files together (see
/// [`dukcut_media::sequence_identity`]).
fn identity(path: &Path) -> Result<String> {
    if let Some(sequence) = dukcut_media::sequence_identity(path) {
        return Ok(sequence);
    }
    let metadata =
        std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    Ok(format!("{} {} {modified}", path.display(), metadata.len()))
}

/// The [`identity`] of a clip's file; for an asset with a `fingerprint`,
/// that fingerprint in place of its path, with its size and modification
/// time as they are now, so that a file moved (which keeps its time) keeps
/// its pieces, and one changed in place does not.
fn media_identity(media: &dukcut_core::Media) -> Result<String> {
    let Some(print) = &media.fingerprint else {
        return identity(&media.path);
    };
    if dukcut_media::sequence_identity(&media.path).is_some() {
        return identity(&media.path);
    }
    let metadata = std::fs::metadata(&media.path)
        .with_context(|| format!("cannot read {}", media.path.display()))?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    Ok(format!("fingerprint {print} {} {modified}", metadata.len()))
}

/// A 128-bit digest as 32 hex digits.
pub(crate) fn hash(text: &str) -> String {
    let digest = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, text).hash(&mut hasher);
        hasher.finish()
    };
    format!("{:016x}{:016x}", digest(0), digest(1))
}

/// Encoded pieces on disk, by key.
pub(crate) struct Cache {
    directory: PathBuf,
    /// Deleted with everything in it once the render is over.
    temporary: bool,
}

impl Cache {
    /// A cache that persists in `directory`.
    pub fn persistent(directory: &Path) -> Result<Self> {
        std::fs::create_dir_all(directory)
            .with_context(|| format!("cannot create {}", directory.display()))?;
        Ok(Cache {
            directory: directory.to_path_buf(),
            temporary: false,
        })
    }

    /// A scratch area next to `output` that lasts for one render.
    pub fn temporary(output: &Path) -> Result<Self> {
        let name = format!(
            ".{}.{}.parts",
            output.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id()
        );
        let directory = output.parent().unwrap_or(Path::new("")).join(name);
        std::fs::create_dir_all(&directory)
            .with_context(|| format!("cannot create {}", directory.display()))?;
        Ok(Cache {
            directory,
            temporary: true,
        })
    }

    pub fn path(&self, key: &str) -> PathBuf {
        self.directory.join(format!("{key}.mp4"))
    }

    /// Where the encoded sound of a render is kept, by its key.
    pub fn sound(&self, key: &str) -> PathBuf {
        self.directory.join(format!("{key}.m4a"))
    }

    /// Where to write the sound before it is complete.
    pub fn sound_draft(&self, key: &str) -> PathBuf {
        self.directory
            .join(format!("{key}.{}.part.m4a", std::process::id()))
    }

    /// Whether the sound of `key` is here and reads as `length` of sound;
    /// one that does not is deleted.
    pub fn has_sound(&self, key: &str, length: Time) -> bool {
        let path = self.sound(key);
        if !path.is_file() {
            return false;
        }
        let whole = SoundPackets::open(&path)
            .ok()
            .and_then(|sound| sound.duration())
            .is_some_and(|found| (found - length).as_secs_f64().abs() < 0.1);
        if !whole {
            let _ = std::fs::remove_file(&path);
        }
        whole
    }

    pub fn publish_sound(&self, key: &str) -> Result<()> {
        std::fs::rename(self.sound_draft(key), self.sound(key))
            .context("cannot store the encoded sound")
    }

    /// Marks the sound of `key` as just used, the last to be pruned.
    pub fn touch_sound(&self, key: &str) {
        if let Ok(file) = std::fs::File::options().write(true).open(self.sound(key)) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.path(key).is_file()
    }

    /// Where to write a piece before it is complete. Only finished pieces
    /// ever carry their final name.
    pub fn draft(&self, key: &str) -> PathBuf {
        self.directory
            .join(format!("{key}.{}.part.mp4", std::process::id()))
    }

    pub fn publish(&self, key: &str) -> Result<()> {
        std::fs::rename(self.draft(key), self.path(key)).context("cannot store an encoded piece")
    }

    /// Marks pieces as just used, then deletes the least recently used ones
    /// until the cache fits in `limit` bytes.
    pub fn prune(&self, used: &[&str], limit: u64) {
        if self.temporary {
            return;
        }
        let now = SystemTime::now();
        for key in used {
            if let Ok(file) = std::fs::File::options().write(true).open(self.path(key)) {
                let _ = file.set_modified(now);
            }
        }
        let Ok(entries) = std::fs::read_dir(&self.directory) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                Some((metadata.modified().ok()?, metadata.len(), entry.path()))
            })
            .collect();
        files.sort();
        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
        for (_, size, path) in files {
            if total <= limit {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        if self.temporary {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_motion_and_morph_progress_change_piece_keys() {
        let plane = keys(r#", "plane":{"tilt":[{"t":0,"v":[0,0]},{"t":4,"v":[5,20]}]}"#);
        assert_ne!(plane, keys(""));
        assert_ne!(plane[0], plane[1]);
        let morph = keys_of(
            r#", "kind":"path","path":"M0 0 L10 0 L10 10 Z","morph_to":"M0 0 L5 0 L10 10 Z","morph":[{"t":0,"v":0},{"t":4,"v":1}]"#,
            "",
        );
        assert_ne!(morph[0], morph[1]);
    }

    /// The cache keys of a 4 s timeline holding one shape clip with `fields`.
    fn keys(fields: &str) -> Vec<String> {
        keys_of("", fields)
    }

    fn keys_of(shape: &str, fields: &str) -> Vec<String> {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [
                    {{"id": "card", "shape": {{"size": [0.5, 0.5]{shape}}}, "start": 0, "duration": 4{fields}}}]}}]}}"#
        );
        let project = dukcut_core::Project::parse(&json).unwrap();
        let timeline =
            dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
        split(&timeline, &(0..timeline.frames), &[], "")
            .unwrap()
            .into_iter()
            .map(|piece| match piece {
                Piece::Encode { key, .. } => key,
                Piece::Copy(_) => unreachable!(),
            })
            .collect()
    }

    /// The cache keys of a 4 s timeline playing 10 s of video with `fields`.
    fn media_keys(fields: &str) -> Vec<String> {
        media_keys_of(r#"{"path": "a.mp4"}"#, fields)
    }

    fn media_keys_of(asset: &str, fields: &str) -> Vec<String> {
        clip_keys(asset, &format!(r#""in": 1, "duration": 4{fields}"#))
    }

    /// The keys of the pieces of one clip at the start of the timeline,
    /// with `fields` besides its id, asset and start.
    fn clip_keys(asset: &str, fields: &str) -> Vec<String> {
        turned_clip_keys(asset, fields, (0, false))
    }

    /// Like [`clip_keys`], for a source whose file asks to be turned
    /// `rotation` degrees clockwise and maybe mirrored.
    fn turned_clip_keys(
        asset: &str,
        fields: &str,
        (rotation, mirrored): (u32, bool),
    ) -> Vec<String> {
        source_clip_keys(asset, fields, (rotation, mirrored), false)
    }

    /// Like [`turned_clip_keys`], for a source with transparency when
    /// `alpha`.
    fn source_clip_keys(
        asset: &str,
        fields: &str,
        (rotation, mirrored): (u32, bool),
        alpha: bool,
    ) -> Vec<String> {
        let dir = std::env::temp_dir().join("dukcut-piece-keys");
        std::fs::create_dir_all(&dir).unwrap();
        // Written once: its modification time is part of every key.
        if !dir.join("a.mp4").exists() {
            std::fs::write(dir.join("a.mp4"), "not decoded").unwrap();
        }
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                "assets": {{"a": {asset}}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [
                    {{"id": "c", "asset": "a", "start": 0, {fields}}}]}}]}}"#
        );
        let project = dukcut_core::Project::parse(&json).unwrap();
        let timeline = dukcut_core::resolve(&project, &dir, &mut |_| {
            Ok(dukcut_core::MediaInfo {
                audio_streams: Vec::new(),
                duration: dukcut_core::Time::from_secs_f64(10.0),
                still: false,
                video: Some(dukcut_core::VideoStreamInfo {
                    codec: "h264".into(),
                    width: 320,
                    height: 180,
                    fps: dukcut_core::FrameRate::new(30, 1),
                    pixel_format: "yuv420p".into(),
                    color: Default::default(),
                    rotation,
                    mirrored,
                    rotation_ignored: false,
                    variable_frame_rate: false,
                    alpha,
                    alpha_undecodable: false,
                }),
                sequence: None,
                audio: None,
            })
        })
        .unwrap();
        split(&timeline, &(0..timeline.frames), &[], "")
            .unwrap()
            .into_iter()
            .map(|piece| match piece {
                Piece::Encode { key, .. } => key,
                Piece::Copy(_) => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn a_source_with_alpha_has_keys_of_its_own() {
        // Earlier versions drew some opaque and let the colour of clear
        // pixels into their edges.
        let asset = r#"{"path": "a.mp4"}"#;
        let fields = r#""in": 1, "duration": 4"#;
        let opaque = source_clip_keys(asset, fields, (0, false), false);
        assert_eq!(opaque, clip_keys(asset, fields));
        let alpha = source_clip_keys(asset, fields, (0, false), true);
        assert!(alpha.iter().all(|key| !opaque.contains(key)));
    }

    #[test]
    fn a_turned_source_has_keys_of_its_own() {
        // Earlier versions drew it as stored, so its pieces from then are
        // wrong; sources that are not turned keep their keys.
        let asset = r#"{"path": "a.mp4"}"#;
        let fields = r#""in": 1, "duration": 4"#;
        let upright = turned_clip_keys(asset, fields, (0, false));
        assert_eq!(upright, clip_keys(asset, fields));
        let others: Vec<_> = [(180, false), (0, true), (180, true)]
            .into_iter()
            .map(|turn| turned_clip_keys(asset, fields, turn))
            .collect();
        for keys in &others {
            assert!(keys.iter().all(|key| !upright.contains(key)));
        }
        assert_ne!(others[0], others[1]);
        assert_ne!(others[1], others[2]);
    }

    #[test]
    fn eased_keyframes_keep_the_keys_they_had() {
        // Recorded before eases other than linear, in, out, in_out and hold
        // existed: pieces rendered then are still found. Recorded again
        // whenever `FORMAT` changes, which changes every key.
        let found = keys(
            r#", "opacity": [{"t": 0, "v": 0, "ease": "in"}, {"t": 1, "v": 1, "ease": "hold"}, {"t": 2, "v": 0.5, "ease": "out"}, {"t": 3, "v": 1}], "position": [{"t": 0, "v": [-1, 0], "ease": "in_out"}, {"t": 4, "v": [0, 0.2]}], "scale": [{"t": 0, "v": 0.5}, {"t": 4, "v": 1, "ease": "linear"}]"#,
        );
        assert_eq!(
            found,
            [
                "34abb85e6e4fe8b73f4ebf1d84726a49",
                "84dc1e21a6d20152610dbdd28d3799aa"
            ]
        );
        // The same move with another ease is another picture.
        let other = keys(
            r#", "opacity": [{"t": 0, "v": 0, "ease": "in"}, {"t": 1, "v": 1, "ease": "hold"}, {"t": 2, "v": 0.5, "ease": "out"}, {"t": 3, "v": 1}], "position": [{"t": 0, "v": [-1, 0], "ease": "in_out_back"}, {"t": 4, "v": [0, 0.2]}], "scale": [{"t": 0, "v": 0.5}, {"t": 4, "v": 1, "ease": "linear"}]"#,
        );
        assert!(other.iter().all(|key| !found.contains(key)));
    }

    #[test]
    fn a_shake_is_part_of_the_key_unless_it_never_moves() {
        let plain = keys("");
        assert_eq!(keys(r#", "shake": {"amount": 0}"#), plain);
        let shaking = keys(r#", "shake": {}"#);
        assert!(shaking.iter().all(|key| !plain.contains(key)));
        // Each piece is at its own place in the noise.
        assert_ne!(shaking[0], shaking[1]);
        assert_eq!(keys(r#", "shake": {}"#), shaking);
        let other = keys(r#", "shake": {"seed": 1}"#);
        assert!(other.iter().all(|key| !shaking.contains(key)));
    }

    #[test]
    fn motion_blur_is_part_of_the_key_where_it_can_change_the_picture() {
        // Nothing moves on a still shape: nothing to blur.
        assert_eq!(keys(r#", "motion_blur": {}"#), keys(""));
        let moving = r#", "position": [{"t": 0, "v": [-1, 0]}, {"t": 4, "v": [1, 0]}]"#;
        let moved = keys(moving);
        let blurred = keys(&format!(r#"{moving}, "motion_blur": {{}}"#));
        assert!(blurred.iter().all(|key| !moved.contains(key)));
        assert!(
            keys(&format!(r#"{moving}, "motion_blur": {{"shutter": 1}}"#))
                .iter()
                .all(|key| !blurred.contains(key))
        );
        assert_eq!(
            keys(&format!(r#"{moving}, "motion_blur": {{"shutter": 0}}"#)),
            moved
        );
        // Footage that moves: its own keys, unless only what the clip
        // moves is blurred, and it does not move.
        let plain = media_keys("");
        let footage = media_keys(r#", "motion_blur": {}"#);
        assert!(footage.iter().all(|key| !plain.contains(key)));
        assert_eq!(media_keys(r#", "motion_blur": {"footage": false}"#), plain);
        // A freeze frame has no motion in its footage.
        assert_eq!(
            media_keys(r#", "speed": 0, "motion_blur": {}"#),
            media_keys(r#", "speed": 0"#)
        );
        // An animated shutter makes each piece its own.
        let animated = keys(&format!(
            r#"{moving}, "motion_blur": {{"shutter": [{{"t": 0, "v": 0.5}}, {{"t": 4, "v": 1}}]}}"#
        ));
        assert_ne!(animated[0], animated[1]);
    }

    #[test]
    fn captions_whose_words_grow_have_new_keys() {
        // Their words have been spaced apart since then: pieces rendered
        // before must not be found. Other captions keep their keys.
        let described = |karaoke: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "c", "start": 0, "duration": 2, "text": {{"words": [
                            {{"text": "a", "start": 0, "end": 1}}, {{"text": "b", "start": 1, "end": 2}}],
                            "karaoke": {karaoke}}}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            on_screen(&timeline, 0, 30).unwrap()
        };
        assert!(described(r#"{"active_scale": 1.1}"#).contains(" layout 2"));
        assert!(described(r#"{"entrance": "pop"}"#).contains(" layout 2"));
        for still in [
            r#"{}"#,
            r#"{"active_scale": 0.9}"#,
            r#"{"entrance": "fade"}"#,
        ] {
            assert!(!described(still).contains("layout"), "{still}");
        }
    }

    #[test]
    fn a_number_keys_frames_by_what_it_shows() {
        // 0 to 10 over the first second at 10 fps, then held to 3 s.
        let timeline = |number: &str, align: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "n", "start": 0, "duration": 3, "text": {{"content": "{{#}} users",
                            "number": {number}{align}}}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap()
        };
        let counting = timeline(r#"{"value": [{"t": 0, "v": 0}, {"t": 1, "v": 10}]}"#, "");
        let key = |timeline: &Timeline, frame: i64| frame_key(timeline, frame, "").unwrap();
        // Each value its own key; a value held, the same key.
        let keys: Vec<String> = (0..30).map(|frame| key(&counting, frame)).collect();
        for frame in 1..=10 {
            assert_ne!(keys[frame - 1], keys[frame], "frame {frame}");
        }
        assert!(keys[10..].iter().all(|k| *k == keys[10]), "held at 10");
        // And the same key as the text written out.
        let fixed = timeline(r#"{"value": 10}"#, "");
        assert_eq!(key(&fixed, 0), keys[10]);
        let pieces = |timeline: &Timeline| -> Vec<String> {
            split(timeline, &(0..timeline.frames), &[], "")
                .unwrap()
                .into_iter()
                .map(|piece| match piece {
                    Piece::Encode { key, .. } => key,
                    Piece::Copy(_) => unreachable!(),
                })
                .collect()
        };
        // The pieces after the count are the same as a held value's.
        let (moving, held) = (pieces(&counting), pieces(&fixed));
        assert_ne!(moving[0], held[0]);
        assert_eq!(moving[1], held[1]);
        // Another way of writing it is another picture.
        let grouped = timeline(r#"{"value": 10, "decimals": 1}"#, "");
        assert_ne!(key(&grouped, 0), keys[10]);
        // Both show 10 at 2 s, the second on its way to 9999. Centered,
        // the same picture; grown from an edge, placed by the widest it gets.
        let later = r#"{"value": [{"t": 0, "v": 0}, {"t": 1, "v": 10}, {"t": 2, "v": 10}, {"t": 2.5, "v": 9999}]}"#;
        let short = r#"{"value": [{"t": 0, "v": 0}, {"t": 1, "v": 10}]}"#;
        assert_eq!(key(&timeline(short, ""), 20), key(&timeline(later, ""), 20));
        let left = |number: &str| key(&timeline(number, r#", "align": "left""#), 20);
        assert_ne!(left(short), left(later));
    }

    #[test]
    fn a_transcript_changes_no_key() {
        let dir = std::env::temp_dir().join("dukcut-piece-keys");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.json"),
            r#"{"version": 1, "segments": [{"start": 1, "end": 2, "text": "Hi", "words": [{"text": "Hi", "start": 1, "end": 2}]}]}"#,
        )
        .unwrap();
        let plain = media_keys("");
        let linked = media_keys_of(r#"{"path": "a.mp4", "transcript": "a.json"}"#, "");
        assert!(!plain.is_empty());
        assert_eq!(plain, linked);
    }

    #[test]
    fn a_fingerprint_keys_a_file_wherever_it_is() {
        let dir = std::env::temp_dir().join("dukcut-piece-keys");
        let plain = media_keys("");
        // Where it came from changes nothing.
        let fetched = r#"{"path": "a.mp4", "url": "https://example.com/a.mp4", "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}"#;
        assert_eq!(media_keys_of(fetched, ""), plain);
        // A fingerprint takes the place of the path: the same file moved,
        // keeping its modification time, keeps its keys.
        let print = r#""fingerprint": {"size": 11, "ends": "ab"}"#;
        let here = media_keys_of(&format!(r#"{{"path": "a.mp4", {print}}}"#), "");
        assert!(here.iter().all(|key| !plain.contains(key)));
        let moved = dir.join("moved.mp4");
        std::fs::copy(dir.join("a.mp4"), &moved).unwrap();
        let time = std::fs::metadata(dir.join("a.mp4"))
            .unwrap()
            .modified()
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&moved)
            .unwrap()
            .set_modified(time)
            .unwrap();
        let there = media_keys_of(&format!(r#"{{"path": "moved.mp4", {print}}}"#), "");
        assert_eq!(here, there);
        // Changed in place, it is another file whatever its fingerprint says.
        std::fs::write(&moved, "not decoded, longer").unwrap();
        let changed = media_keys_of(&format!(r#"{{"path": "moved.mp4", {print}}}"#), "");
        assert_ne!(here, changed);
    }

    #[test]
    fn markers_and_notes_change_no_key() {
        // A clip with markers and a note, on a noted track, in a project
        // with markers (a chapter among them), a note and metadata, playing
        // a composition that has them too.
        let keys_with = |marked: bool| {
            let (project_extra, clip_extra, track_extra, composition_extra) = match marked {
                true => (
                    r#""note": "rough cut", "metadata": {"title": "Cut"}, "markers": [{"id": "hook", "at": 1, "note": "hook ends", "chapter": "Hook"}, {"id": "span", "at": 2, "duration": 1}],"#,
                    r#", "note": "shorter?", "markers": [{"id": "laugh", "at": 2.5}]"#,
                    r#""note": "main","#,
                    r#""note": "lower third", "markers": [{"id": "pop", "at": 0.5}],"#,
                ),
                false => ("", "", "", ""),
            };
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}}, {project_extra}
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "compositions": {{"title": {{{composition_extra} "tracks": [{{"id": "t", "kind": "video", "clips": [
                        {{"id": "band", "shape": {{"size": [1, 0.2]}}, "start": 0, "duration": 2{clip_extra}}}]}}]}}}},
                    "tracks": [{{"id": "v", {track_extra} "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "in": 1, "duration": 4{}}}]}},
                      {{"id": "top", "kind": "video", "clips": [{{"id": "t1", "composition": "title", "start": 1, "duration": 2}}]}}]}}"#,
                clip_extra.replace("laugh", "laugh2")
            );
            let dir = std::env::temp_dir().join("dukcut-piece-keys");
            std::fs::create_dir_all(&dir).unwrap();
            if !dir.join("a.mp4").exists() {
                std::fs::write(dir.join("a.mp4"), "not decoded").unwrap();
            }
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline = dukcut_core::resolve(&project, &dir, &mut |_| {
                Ok(dukcut_core::MediaInfo {
                    audio_streams: Vec::new(),
                    duration: dukcut_core::Time::from_secs_f64(10.0),
                    still: false,
                    video: Some(dukcut_core::VideoStreamInfo {
                        codec: "h264".into(),
                        width: 320,
                        height: 180,
                        fps: dukcut_core::FrameRate::new(30, 1),
                        pixel_format: "yuv420p".into(),
                        color: Default::default(),
                        rotation: 0,
                        mirrored: false,
                        rotation_ignored: false,
                        variable_frame_rate: false,
                        alpha: false,
                        alpha_undecodable: false,
                    }),
                    sequence: None,
                    audio: None,
                })
            })
            .unwrap();
            assert_eq!(timeline.markers.is_empty(), !marked);
            let pieces: Vec<(Range<i64>, String)> =
                split(&timeline, &(0..timeline.frames), &[], "")
                    .unwrap()
                    .into_iter()
                    .map(|piece| match piece {
                        Piece::Encode { frames, key } => (frames, key),
                        Piece::Copy(_) => unreachable!(),
                    })
                    .collect();
            // What stream copy and the frames an edit changes would see too.
            let plan = crate::plan::plan(&timeline, &(0..timeline.frames));
            (pieces, format!("{:?}", plan), timeline)
        };
        let (plain, plain_plan, plain_timeline) = keys_with(false);
        let (marked, marked_plan, marked_timeline) = keys_with(true);
        assert!(plain.len() > 1);
        assert_eq!(plain, marked);
        assert_eq!(plain_plan, marked_plan);
        assert!(dukcut_core::diff::changed_frames(&plain_timeline, &marked_timeline).is_empty());
    }

    #[test]
    fn keys_and_adjustments_are_part_of_the_key() {
        let plain = media_keys("");
        let keyed = media_keys(r#", "chroma_key": {}"#);
        assert!(keyed.iter().all(|key| !plain.contains(key)));
        for other in [
            r#", "chroma_key": {"tolerance": 0.2}"#,
            r##", "chroma_key": {"color": "#0047bb"}"##,
            r#", "chroma_key": {"spill": 0}"#,
        ] {
            assert_ne!(media_keys(other)[0], keyed[0], "{other}");
        }
        let animated =
            media_keys(r#", "chroma_key": {"softness": [{"t": 0, "v": 0}, {"t": 4, "v": 0.5}]}"#);
        assert_ne!(animated[0], animated[1]);

        // An adjustment over a shape: what it does and what is beneath it.
        let adjusted = |grade: &str, color: &str| {
            let json = format!(
                r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "card", "shape": {{"size": [1, 1], "color": "{color}"}}, "start": 0, "duration": 2}}]}},
                      {{"id": "look", "kind": "video", "clips": [
                        {{"id": "grade", "adjustment": {{}}, "start": 0, "duration": 2, "grade": {grade}}}]}}]}}"##
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            match &split(&timeline, &(0..timeline.frames), &[], "").unwrap()[0] {
                Piece::Encode { key, .. } => key.clone(),
                Piece::Copy(_) => unreachable!(),
            }
        };
        let base = adjusted(r#"{"saturation": 0}"#, "#ff0000");
        assert_ne!(base, adjusted(r#"{"saturation": 0.5}"#, "#ff0000"));
        assert_ne!(base, adjusted(r#"{"saturation": 0}"#, "#00ff00"));
    }

    #[test]
    fn text_and_shapes_shown_larger_are_keyed_where_they_are() {
        let key = |clip: &str, frame: i64, end: i64| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "a", "start": 0, "duration": 4, {clip}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            describe(&timeline, &timeline.tracks[0].clips[0], frame, end).unwrap()
        };
        let larger = " drawn at its scale";
        let shape = r#""shape": {"size": [0.1, 0.1]}"#;
        // Up to a tenth past its size: drawn, and keyed, as before.
        assert!(!key(shape, 0, 60).contains(larger));
        assert!(!key(&format!(r#"{shape}, "scale": 1.1"#), 0, 60).contains(larger));
        assert!(key(&format!(r#"{shape}, "scale": 2"#), 0, 60).contains(larger));
        assert!(key(r#""text": {"content": "Hi"}, "scale": 2"#, 0, 60).contains(larger));
        // Growing past it in the second piece only.
        let growing = format!(r#"{shape}, "scale": [{{"t": 2, "v": 1}}, {{"t": 4, "v": 3}}]"#);
        assert!(!key(&growing, 0, 60).contains(larger));
        assert!(key(&growing, 60, 120).contains(larger));
        // At 1 on the piece's last frame, but larger while its shutter is
        // open.
        let jump = format!(r#"{shape}, "scale": [{{"t": 1, "v": 1}}, {{"t": 1.04, "v": 3}}]"#);
        assert!(!key(&jump, 0, 31).contains(larger));
        let blurred = format!(r#"{jump}, "motion_blur": {{}}"#);
        assert!(key(&blurred, 0, 31).contains(larger));
    }

    #[test]
    fn compositions_shown_larger_are_keyed_where_they_are() {
        let key = |fields: &str, frame: i64, end: i64| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "compositions": {{"card": {{"tracks": [{{"id": "c", "kind": "video", "clips": [
                        {{"id": "s", "shape": {{"size": [0.1, 0.1]}}, "start": 0, "duration": 4}}]}}]}}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "a", "composition": "card", "start": 0, "duration": 4{fields}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            describe(&timeline, &timeline.tracks[0].clips[0], frame, end).unwrap()
        };
        let larger = " drawn at its scale";
        // Up to a tenth past its size: drawn, and keyed, as before.
        assert!(!key("", 0, 60).contains(larger));
        assert!(!key(r#", "scale": 1.1, "rotation": 30"#, 0, 60).contains(larger));
        // Half of it enlarged twice is shown at its size.
        let half = r#", "crop": [0.25, 0.25, 0.5, 0.5]"#;
        assert!(!key(&format!(r#"{half}, "scale": 0.5"#), 0, 60).contains(larger));
        assert!(key(half, 0, 60).contains(larger));
        assert!(key(r#", "scale": 2"#, 0, 60).contains(larger));
        // Growing past it in the second piece only.
        let growing = r#", "scale": [{"t": 2, "v": 1}, {"t": 4, "v": 3}]"#;
        assert!(!key(growing, 0, 60).contains(larger));
        assert!(key(growing, 60, 120).contains(larger));
        // A fitted variant is keyed larger only when asked to be sharp.
        let project = dukcut_core::Project::parse(
            r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
                "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "s", "shape": {"size": [0.1, 0.1]}, "start": 0, "duration": 2}]}],
                "variants": {"tall": {"width": 180, "height": 320}}}"#,
        )
        .unwrap();
        let timeline =
            dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
        let variant = &project.variants["tall"];
        let soft = dukcut_core::timeline::variant::fit(timeline.clone(), variant, false);
        let sharp = dukcut_core::timeline::variant::fit(timeline, variant, true);
        assert!(
            !describe(&soft, &soft.tracks[0].clips[0], 0, 60)
                .unwrap()
                .contains(larger)
        );
        assert!(
            describe(&sharp, &sharp.tracks[0].clips[0], 0, 60)
                .unwrap()
                .contains(larger)
        );
    }

    #[test]
    fn a_mosaic_and_a_blur_worked_out_on_a_region_are_keyed() {
        let key = |fields: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "a", "adjustment": {{}}, "start": 0, "duration": 2{fields}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            describe(&timeline, &timeline.tracks[0].clips[0], 0, 1).unwrap()
        };
        let mask = r#", "mask": {"size": [0.3, 0.3]}"#;
        let region = " blurred within its mask";
        // Made before the mosaic and the region: unchanged.
        let graded = key(&format!(r#"{mask}, "grade": {{"saturation": 0}}"#));
        assert!(!graded.contains(region) && !graded.contains("pixelate"));
        assert!(!key(r#", "effects": {"blur": 0.05}"#).contains(region));
        assert!(key(&format!(r#"{mask}, "effects": {{"blur": 0.05}}"#)).contains(region));
        let mosaic = key(&format!(r#"{mask}, "effects": {{"pixelate": 0.05}}"#));
        assert!(mosaic.contains("pixelate") && !mosaic.contains(region));
    }

    #[test]
    fn grain_and_glitch_key_each_frame_and_their_seed_and_leave_other_keys_alone() {
        let key = |effects: &str, frame: i64| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "a", "adjustment": {{}}, "start": 0, "duration": 2, "effects": {effects}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            describe(&timeline, &timeline.tracks[0].clips[0], frame, frame + 1).unwrap()
        };
        // Made before grain and glitch, and with them off: unchanged.
        let blurred = key(r#"{"blur": 0.01}"#, 0);
        assert_eq!(blurred, key(r#"{"blur": 0.01, "grain": {"amount": 0}}"#, 0));
        assert!(!blurred.contains("grain") && !blurred.contains(" of "));
        for noisy in [
            r#"{"grain": {}}"#,
            r#"{"glitch": {}}"#,
            r#"{"scan_lines": 0.1, "grain": {}}"#,
        ] {
            assert_ne!(key(noisy, 0), key(noisy, 1), "{noisy}: every frame its own");
        }
        assert_eq!(
            key(r#"{"scan_lines": 0.5}"#, 0),
            key(r#"{"scan_lines": 0.5}"#, 1)
        );
        assert_ne!(
            key(r#"{"grain": {}}"#, 0),
            key(r#"{"grain": {"seed": 1}}"#, 0)
        );
    }

    #[test]
    fn speed_is_part_of_the_key_and_a_freeze_frame_is_steady() {
        let plain = media_keys("");
        assert_eq!(media_keys(r#", "speed": 1"#), plain);
        assert_ne!(plain[0], plain[1], "the source moves on");
        let fast = media_keys(r#", "speed": 2"#);
        assert!(fast.iter().all(|key| !plain.contains(key)));
        assert_ne!(fast, media_keys(r#", "speed": 2.25"#));
        // Two seconds at speed 0.5 show the first second of plain's source:
        // same source time at the start, but not the same pictures.
        assert_ne!(media_keys(r#", "speed": 0.5"#)[0], plain[0]);
        // A ramp that starts at 2× is not a clip at 2×, and a later ramp
        // is another one even where both pieces start on the same picture.
        let ramp = media_keys(r#", "speed": [{"t": 0, "v": 2}, {"t": 1, "v": 1}]"#);
        assert_ne!(ramp[0], fast[0]);
        assert_ne!(
            ramp[0],
            media_keys(r#", "speed": [{"t": 0.5, "v": 2}, {"t": 1, "v": 1}]"#)[0]
        );
        let frozen = media_keys(r#", "speed": 0"#);
        assert_eq!(
            frozen[0], frozen[1],
            "a freeze frame looks the same throughout"
        );
        assert_ne!(frozen[0], plain[0]);
    }

    #[test]
    fn blending_frames_is_part_of_the_key_where_it_can_change_the_picture() {
        let plain = media_keys("");
        assert_eq!(media_keys(r#", "frames": "nearest""#), plain);
        let blended = media_keys(r#", "frames": "blend""#);
        assert!(blended.iter().all(|key| !plain.contains(key)));
        let slow = media_keys(r#", "speed": 0.5"#);
        let slow_blended = media_keys(r#", "speed": 0.5, "frames": "blend""#);
        assert!(slow_blended.iter().all(|key| !slow.contains(key)));
        // A freeze frame has nothing to blend.
        assert_eq!(
            media_keys(r#", "speed": 0, "frames": "blend""#),
            media_keys(r#", "speed": 0"#)
        );
        // Following the motion is another picture again, made by a
        // version of the estimator.
        let slow_flow = media_keys(r#", "speed": 0.5, "frames": "flow""#);
        assert!(
            slow_flow
                .iter()
                .all(|key| !slow.contains(key) && !slow_blended.contains(key))
        );
        assert_eq!(
            media_keys(r#", "speed": 0, "frames": "flow""#),
            media_keys(r#", "speed": 0"#)
        );
    }

    #[test]
    fn a_reversed_clip_has_keys_of_its_own_that_follow_what_it_shows() {
        let plain = media_keys("");
        let back = media_keys(r#", "speed": -1"#);
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|key| !plain.contains(key)));
        assert_ne!(back[0], back[1], "the source moves on");
        assert_ne!(back, media_keys(r#", "speed": -2"#));
        // 1 to 5 s backwards starts with the 2 s from 5 s down to 3 s, as
        // the clip that plays only 3 to 5 s backwards does.
        let shorter = clip_keys(
            r#"{"path": "a.mp4"}"#,
            r#""in": 3, "duration": 2, "speed": -1"#,
        );
        assert_eq!(shorter, back[..1]);
    }

    /// Pieces of two 3 s shape clips that meet at 3 s, the second coming in
    /// with `transition`, as `(frames, key)`.
    fn transition_pieces(transition: &str) -> Vec<(Range<i64>, String)> {
        let json = format!(
            r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [
                    {{"id": "a", "shape": {{"size": [1, 1], "color": "#ff0000"}}, "start": 0, "duration": 3}},
                    {{"id": "b", "shape": {{"size": [1, 1], "color": "#0000ff"}}, "start": 3, "duration": 3{transition}}}]}}]}}"##
        );
        let project = dukcut_core::Project::parse(&json).unwrap();
        let timeline =
            dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
        split(&timeline, &(0..timeline.frames), &[], "")
            .unwrap()
            .into_iter()
            .map(|piece| match piece {
                Piece::Encode { frames, key } => (frames, key),
                Piece::Copy(_) => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn a_transition_has_pieces_of_its_own_whose_keys_say_what_it_is() {
        let plain = transition_pieces("");
        let dissolve = transition_pieces(r#", "transition": {"kind": "dissolve", "duration": 1}"#);
        let frames: Vec<Range<i64>> = dissolve.iter().map(|(frames, _)| frames.clone()).collect();
        // Pieces break where the transition begins and ends, and at the cut.
        assert_eq!(frames, [0..60, 60..75, 75..90, 90..105, 105..165, 165..180]);
        // Whole pieces outside it are ones the plain cut already had;
        // those inside are new.
        let keys = |pieces: &[(Range<i64>, String)]| -> Vec<String> {
            pieces.iter().map(|(_, key)| key.clone()).collect()
        };
        let known = keys(&plain);
        let found: Vec<bool> = keys(&dissolve)
            .iter()
            .map(|key| known.contains(key))
            .collect();
        assert_eq!(found, [true, false, false, false, true, false]);
        for other in [
            r#", "transition": {"kind": "dissolve", "duration": 0.9}"#,
            r#", "transition": {"kind": "wipe", "duration": 1}"#,
            r#", "transition": {"kind": "wipe", "duration": 1, "direction": "up"}"#,
            r##", "transition": {"kind": "dip", "duration": 1, "color": "#ffffff"}"##,
        ] {
            let changed = keys(&transition_pieces(other));
            assert!(
                keys(&dissolve)[2..4]
                    .iter()
                    .all(|key| !changed.contains(key)),
                "{other} changes the keys inside the transition"
            );
        }
        // Every field of the montage kinds, their shutter included.
        let montages: Vec<Vec<String>> = [
            r#", "transition": {"kind": "whip", "duration": 1}"#,
            r#", "transition": {"kind": "whip", "duration": 1, "shutter": 1}"#,
            r#", "transition": {"kind": "whip", "duration": 1, "direction": "up"}"#,
            r#", "transition": {"kind": "zoom", "duration": 1}"#,
            r#", "transition": {"kind": "zoom", "duration": 1, "zoom": "out"}"#,
            r#", "transition": {"kind": "spin", "duration": 1}"#,
            r#", "transition": {"kind": "spin", "duration": 1, "angle": -360}"#,
        ]
        .iter()
        .map(|transition| keys(&transition_pieces(transition))[2..4].to_vec())
        .collect();
        for (n, one) in montages.iter().enumerate() {
            for other in &montages[n + 1..] {
                assert!(one.iter().all(|key| !other.contains(key)), "{n}");
            }
        }
    }

    #[test]
    fn every_look_of_a_clip_is_part_of_its_key() {
        let plain = keys("");
        assert_eq!(plain.len(), 2);
        assert_eq!(plain[0], plain[1], "two identical pieces share a key");
        let variants = [
            r#", "rotation": 10"#,
            r#", "rotation": 20"#,
            r#", "shadow": {}"#,
            r#", "shadow": {"blur": 0.02}"#,
            r##", "shadow": {"color": "#ff0000"}"##,
            r#", "mask": {"kind": "ellipse"}"#,
            r#", "mask": {"kind": "ellipse", "invert": true}"#,
            r#", "mask": {"kind": "path", "path": "M0 0H9V9z"}"#,
        ];
        let mut seen = vec![plain[0].clone()];
        for fields in variants {
            let key = keys(fields)[0].clone();
            assert!(!seen.contains(&key), "{fields} changes the key");
            seen.push(key);
        }
        for shape in [
            r#", "outline": 0.01"#,
            r##", "outline": 0.01, "outline_color": "#ffffff""##,
            r#", "kind": "path", "path": "M0 0H9V9z""#,
            r#", "kind": "path", "path": "M0 0H9V9z", "view": [0, 0, 18, 18]"#,
        ] {
            let key = keys_of(shape, "")[0].clone();
            assert!(!seen.contains(&key), "{shape} changes the key");
            seen.push(key);
        }
        for fields in [
            r#", "blend": "multiply""#,
            r#", "blend": "screen""#,
            r#", "blend": "screen", "opacity": 0.5"#,
        ] {
            let key = keys(fields)[0].clone();
            assert!(!seen.contains(&key), "{fields} changes the key");
            seen.push(key);
        }
        assert_eq!(
            keys(r#", "blend": "normal""#),
            plain,
            "normal is the default"
        );
        let steady = keys(r#", "rotation": 10"#);
        assert_eq!(steady[0], steady[1], "a fixed turn is steady");
        let turning = keys(r#", "rotation": [{"t": 0, "v": 0}, {"t": 4, "v": 90}]"#);
        assert_ne!(
            turning[0], turning[1],
            "a turning clip differs from piece to piece"
        );
    }

    #[test]
    fn a_matte_is_part_of_the_key_of_what_it_mattes() {
        let keys = |matte: &str, window: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "card", "shape": {{"size": [1, 1]}}, "start": 0, "duration": 2{matte}}}]}},
                        {{"id": "w", "kind": "video", "clips": [
                        {{"id": "window", "shape": {{"size": [{window}, 1]}}, "start": 0, "duration": 1}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            split(&timeline, &(0..timeline.frames), &[], "")
                .unwrap()
                .into_iter()
                .map(|piece| match piece {
                    Piece::Encode { key, .. } => key,
                    Piece::Copy(_) => unreachable!(),
                })
                .collect::<Vec<_>>()
        };
        let matte = r#", "matte": {"track": "w"}"#;
        let (plain, matted) = (keys("", "0.5"), keys(matte, "0.5"));
        assert_ne!(plain[0], matted[0]);
        assert_ne!(matted[0], keys(matte, "0.6")[0], "the matte's own picture");
        // Where the matte draws nothing, neither its track nor what it
        // mattes shows, whatever the matte would be.
        assert_eq!(matted[1], keys(matte, "0.6")[1]);
        let inverted = keys(r#", "matte": {"track": "w", "invert": true}"#, "0.5");
        let luma = keys(r#", "matte": {"track": "w", "from": "luma"}"#, "0.5");
        assert!(inverted[0] != matted[0] && luma[0] != matted[0] && luma[0] != inverted[0]);
        let keyed = |key: &str| media_keys(&format!(r#", "luma_key": {key}"#))[0].clone();
        let plain = media_keys("")[0].clone();
        assert!(keyed("{}") != plain && keyed("{}") != keyed(r#"{"keep": "dark"}"#));
        assert_ne!(keyed("{}"), keyed(r#"{"unmultiply": false}"#));
    }

    #[test]
    fn shapes_and_backgrounds_without_gradients_keep_their_keys() {
        // The key as it was made before gradients, polygons and stars:
        // what the shape and the background write must not change.
        let shape = "Shape { kind: Rect, size: [0.5, 0.5], color: Fixed(Color([255, 255, 255])), \
            radius: 0.0, outline: 0.0, outline_color: Color([0, 0, 0]), points: [], width: 0.01, \
            path: None, view: None, fill_rule: Nonzero }";
        let look = "(None, Fixed(0.0), Contain, Fixed(1.0), Fixed([0.0, 0.0]), Fixed(1.0), \
            Fixed(0.0), None, 0, 0)";
        let fps = dukcut_core::FrameRate::new(30, 1);
        let expected = hash(&format!(
            "{FORMAT}  320x180 {fps:?} [0, 0, 0] 60 [{shape} {look} ]"
        ));
        assert_eq!(keys(""), [expected.clone(), expected]);
    }

    #[test]
    fn gradients_polygons_and_stars_are_part_of_the_key() {
        let plain = keys("");
        let mut seen = vec![plain[0].clone()];
        for shape in [
            r##", "gradient": {"stops": ["#ff0000", "#0000ff"]}"##,
            r##", "gradient": {"stops": ["#ff0000", "#00ff00"]}"##,
            r##", "gradient": {"angle": 90, "stops": ["#ff0000", "#0000ff"]}"##,
            r##", "gradient": {"stops": ["#ff0000", {"at": 0.8, "color": "#0000ff"}]}"##,
            r##", "gradient": {"stops": ["#ff0000", {"color": "#0000ff", "opacity": 0.5}]}"##,
            r##", "gradient": {"kind": "radial", "stops": ["#ff0000", "#0000ff"]}"##,
            r##", "gradient": {"kind": "radial", "radius": 0.5, "stops": ["#ff0000", "#0000ff"]}"##,
            r##", "gradient": {"kind": "radial", "center": [0, 0], "stops": ["#ff0000", "#0000ff"]}"##,
            r#", "kind": "polygon""#,
            r#", "kind": "polygon", "sides": 5"#,
            r#", "kind": "star""#,
            r#", "kind": "star", "inner": 0.5"#,
            r#", "kind": "star", "radius": 0.01"#,
        ] {
            let keys = keys_of(shape, "");
            assert!(!seen.contains(&keys[0]), "{shape} changes the key");
            assert_eq!(keys[0], keys[1], "{shape} is steady");
            seen.push(keys[0].clone());
        }
        // A gradient that moves differs from piece to piece.
        for moving in [
            r##", "gradient": {"angle": [{"t": 0, "v": 0}, {"t": 4, "v": 90}], "stops": ["#ff0000", "#0000ff"]}"##,
            r##", "gradient": {"stops": [{"color": [{"t": 0, "v": "#000000"}, {"t": 4, "v": "#ffffff"}]}, "#0000ff"]}"##,
            r##", "gradient": {"stops": ["#ff0000", {"color": "#0000ff", "opacity": [{"t": 0, "v": 0}, {"t": 4, "v": 1}]}]}"##,
            r##", "gradient": {"stops": ["#ff0000", {"at": [{"t": 0, "v": 0}, {"t": 4, "v": 1}], "color": "#0000ff"}, "#00ff00"]}"##,
            r##", "gradient": {"kind": "radial", "center": [{"t": 0, "v": [0, 0]}, {"t": 4, "v": [1, 1]}], "stops": ["#ff0000", "#0000ff"]}"##,
            r##", "gradient": {"kind": "radial", "radius": [{"t": 0, "v": 0.2}, {"t": 4, "v": 1}], "stops": ["#ff0000", "#0000ff"]}"##,
        ] {
            let keys = keys_of(moving, "");
            assert_ne!(keys[0], keys[1], "{moving} moves");
        }
    }

    #[test]
    fn fixed_gradients_and_curves_keep_their_keys() {
        // Keys made before gradients and curves could be animated: a fixed
        // one, written the long way, must keep them. Recorded again
        // whenever `FORMAT` changes, which changes every key.
        let background = |background: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": {background}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "card", "shape": {{"size": [0.5, 0.5]}}, "start": 0, "duration": 4}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            frame_key(&timeline, 0, "").unwrap()
        };
        let found = [
            keys_of(
                r##", "gradient": {"angle": 90, "stops": ["#ff0000", {"at": 0.3, "color": "#00ff00", "opacity": 0.5}, "#0000ff"]}"##,
                "",
            )[0]
            .clone(),
            keys_of(
                r##", "gradient": {"kind": "radial", "center": [0.2, 0.3], "radius": 0.7, "stops": ["#ff0000", {"at": 1, "color": "#0000ff"}]}"##,
                "",
            )[0]
            .clone(),
            keys(r#", "grade": {"contrast": 1.1, "curves": {"master": [[0, 0], [0.5, 0.6], [1, 1]], "b": [[0, 0.1], [1, 0.9]]}}"#)[0].clone(),
            background(r##"{"kind": "radial", "center": [0.4, 0.5], "radius": 0.9, "stops": ["#102030", {"at": 0.6, "color": "#405060"}]}"##),
        ];
        assert_eq!(
            found,
            [
                "f2d8953a240d6e7354da00656f192c23",
                "3a649d2b9667dfe0c0abd408f1219989",
                "00123809a646651ce2601a9f8e546ad6",
                "fbc3d50586ab46f8946c4fe09d776484",
            ]
        );
    }

    #[test]
    fn a_gradient_background_is_part_of_every_key() {
        let shape = r#"{"id": "card", "shape": {"size": [0.5, 0.5]}, "start": 0, "duration": 4}"#;
        let key = |background: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{background}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [{shape}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            match &split(&timeline, &(0..timeline.frames), &[], "").unwrap()[0] {
                Piece::Encode { key, .. } => key.clone(),
                Piece::Copy(_) => unreachable!(),
            }
        };
        let plain = key("");
        assert_eq!(key(r##", "background": "#000000""##), plain);
        let gradient = key(r##", "background": {"stops": ["#000000", "#ffffff"]}"##);
        assert_ne!(gradient, plain);
        assert_ne!(
            key(r##", "background": {"stops": ["#000000", "#fffffe"]}"##),
            gradient
        );
    }

    #[test]
    fn a_moving_background_is_keyed_by_what_it_shows() {
        let keys = |angle: &str| {
            let json = format!(
                r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30,
                       "background": {{"angle": {angle}, "stops": ["#000000", "#ffffff"]}}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "card", "shape": {{"size": [0.5, 0.5]}}, "start": 0, "duration": 6}}]}}]}}"##
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            let pieces: Vec<String> = split(&timeline, &(0..timeline.frames), &[], "")
                .unwrap()
                .into_iter()
                .map(|piece| match piece {
                    Piece::Encode { key, .. } => key,
                    Piece::Copy(_) => unreachable!(),
                })
                .collect();
            (pieces, frame_key(&timeline, 150, "").unwrap())
        };
        let (turning, last) = keys(r#"[{"t": 0, "v": 0}, {"t": 2, "v": 90}]"#);
        assert_ne!(turning[0], turning[1], "it turns, then holds");
        assert_eq!(turning[1], turning[2], "held, wherever it falls");
        // Held at 90 degrees it shows what a fixed one would, the key
        // made frame by frame; another way of getting there shares it.
        let (eased, eased_last) =
            keys(r#"[{"t": 0, "v": 45}, {"t": 1.5, "v": 90, "ease": "out"}]"#);
        assert_ne!(eased[0], turning[0]);
        assert_eq!(eased[1..], turning[1..]);
        assert_eq!(eased_last, last);
        let (fixed, _) = keys("90");
        assert!(
            !fixed.contains(&turning[1]),
            "a fixed one keeps its own key"
        );
    }

    #[test]
    fn moving_curves_are_part_of_the_key() {
        let fixed = keys(r#", "grade": {"curves": {"master": [[0, 0], [0.5, 0.6], [1, 1]]}}"#);
        assert_eq!(fixed[0], fixed[1]);
        let moving = keys(
            r#", "grade": {"curves": {"master": [{"t": 0, "v": [[0, 0], [0.5, 0.5], [1, 1]]}, {"t": 4, "v": [[0, 0], [0.5, 0.6], [1, 1]]}]}}"#,
        );
        assert_ne!(moving[0], moving[1], "it moves from piece to piece");
        assert!(!moving.contains(&fixed[0]));
    }

    #[test]
    fn text_keeps_its_key_unless_spaced_shadowed_or_tabular() {
        let key = |text: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "t", "start": 0, "duration": 1, "text": {{"content": "12"{text}}}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            frame_key(&timeline, 0, "").unwrap()
        };
        let plain = key("");
        assert!(!plain.contains("letter_spacing") && !plain.contains("digits"));
        assert_eq!(
            key(r#", "letter_spacing": 0, "shadow": false, "digits": "proportional""#),
            plain
        );
        for changed in [
            r#", "letter_spacing": 0.05"#,
            r#", "shadow": true"#,
            r#", "digits": "tabular""#,
        ] {
            assert_ne!(key(changed), plain, "{changed}");
        }
    }

    #[test]
    fn a_words_font_and_a_number_in_a_word_are_part_of_the_key() {
        let key = |text: &str, frame: i64| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "t", "start": 0, "duration": 1, "text": {text}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            frame_key(&timeline, frame, "").unwrap()
        };
        let styled = |word: &str| key(&format!(r#"{{"content": "a 12", "words": [{word}]}}"#), 0);
        let plain = styled(r#"{"text": "12"}"#);
        let mut seen = vec![plain.clone()];
        // A file is keyed by what it is, so only one that is there.
        let file = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf";
        let words = [
            r#"{"text": "12", "font": "DejaVu Sans Bold"}"#.to_string(),
            r#"{"text": "12", "font": "DejaVu Serif"}"#.to_string(),
            format!(r#"{{"text": "12", "font": "{file}"}}"#),
        ];
        let there = usize::from(Path::new(file).is_file());
        for word in &words[..2 + there] {
            let found = styled(word);
            assert!(!seen.contains(&found), "{word}");
            seen.push(found);
        }
        // A number inside a word: keyed by what it shows on each frame.
        let counter = r#"{"content": "{#} km", "words": [{"text": "{#}", "font": "DejaVu Sans Bold"}],
            "number": {"value": [{"t": 0, "v": 0}, {"t": 0.5, "v": 50}]}}"#;
        assert_ne!(key(counter, 0), key(counter, 2));
        assert_eq!(key(counter, 6), key(counter, 8));
    }

    #[test]
    fn animated_text_keys_frames_in_place_as_the_same_text_without_it() {
        // 3 s at 10 fps: in over the first second, out over the last.
        let timeline = |animate: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "t", "start": 0, "duration": 3, "text": {{"content": "Hi there"{animate}}}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap()
        };
        let keys = |timeline: &Timeline| -> Vec<String> {
            (0..30)
                .map(|frame| frame_key(timeline, frame, "").unwrap())
                .collect()
        };
        let plain = keys(&timeline(""));
        let rise = keys(&timeline(r#", "animate": {"in": "rise", "out": "rise"}"#));
        // In place from 0.8 s (the preset's duration) to the exit.
        assert_eq!(rise[8..22], plain[8..22]);
        for frame in (0..8).chain(22..30) {
            assert_ne!(rise[frame], plain[frame], "frame {frame}");
        }
        // Each moving frame its own key; a preset and its fields written
        // out share theirs; another setting does not.
        assert!((1..8).all(|frame| rise[frame] != rise[frame - 1]));
        let written = keys(&timeline(
            r#", "animate": {"in": {"by": "word", "duration": 0.8, "stagger": 0.5, "ease": "out_cubic", "opacity": 0, "offset": [0, 0.5]}, "out": "rise"}"#,
        ));
        assert_eq!(written, rise);
        let other = keys(&timeline(
            r#", "animate": {"in": {"preset": "rise", "by": "letter"}}"#,
        ));
        assert_ne!(other[0], rise[0]);
        assert_eq!(other[8..], plain[8..]);
        // `{}` (turning a style's off) is the text without animation.
        assert_eq!(keys(&timeline(r#", "animate": {}"#)), plain);
    }

    #[test]
    fn text_animate_and_karaoke_scale_mark_drawn_larger_only_above_sharp() {
        let described = |text: &str, range: std::ops::Range<i64>| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "t", "start": 0, "duration": 2, "text": {{{text}}}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            on_screen(&timeline, range.start, range.end).unwrap()
        };
        // text.animate zooming down from scale 2.5 marks entrance frames only.
        let zoom_in = r#""content": "Hi", "animate": {"in": {"by": "word", "duration": 0.5, "scale": 2.5, "ease": "linear"}}"#;
        assert!(described(zoom_in, 0..5).contains(" drawn at its scale"));
        assert!(!described(zoom_in, 6..15).contains(" drawn at its scale"));
        // text.animate below SHARP stays unchanged.
        let small = r#""content": "Hi", "animate": {"in": {"by": "word", "duration": 0.5, "scale": 0.5, "ease": "linear"}}"#;
        assert!(!described(small, 0..5).contains(" drawn at its scale"));
        // karaoke.active_scale marks above 1.1 and leaves <= 1.1 unchanged.
        let big_k =
            r#""words": [{"text": "Hi", "start": 0, "end": 1}], "karaoke": {"active_scale": 1.6}"#;
        let mild_k =
            r#""words": [{"text": "Hi", "start": 0, "end": 1}], "karaoke": {"active_scale": 1.1}"#;
        assert!(described(big_k, 0..10).contains(" drawn at its scale"));
        assert!(!described(mild_k, 0..10).contains(" drawn at its scale"));
    }

    #[test]
    fn anchor_and_non_uniform_scale_change_piece_keys_without_disturbing_defaults() {
        let described = |extra: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "s", "start": 0, "duration": 1, "shape": {{"size": [0.5, 0.5]}}{extra}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            on_screen(&timeline, 0, 10).unwrap()
        };
        let plain = described("");
        assert_eq!(described(r#", "anchor": [0, 0]"#), plain);
        assert_eq!(described(r#", "scale": 1"#), plain);
        assert!(!plain.contains(" anchor "));
        assert_ne!(described(r#", "anchor": [0, 1]"#), plain);
        assert_ne!(described(r#", "scale": [2, 0.5]"#), plain);
        assert_ne!(described(r#", "scale": [-1, 1]"#), plain);
    }

    #[test]
    fn animated_shape_geometry_and_trim_change_piece_keys() {
        let described = |shape: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "s", "start": 0, "duration": 1, "shape": {{{shape}}}}}]}}]}}"#
            );
            let project = dukcut_core::Project::parse(&json).unwrap();
            let timeline =
                dukcut_core::resolve(&project, Path::new("."), &mut |_| unreachable!()).unwrap();
            on_screen(&timeline, 0, 10).unwrap()
        };
        let plain = described(r#""size": [0.5, 0.5], "outline": 0.02"#);
        assert_eq!(
            described(
                r#""size": [0.5, 0.5], "outline": 0.02, "fill_opacity": 1, "trim_start": 0, "trim_end": 1, "trim_offset": 0"#
            ),
            plain
        );
        for variant in [
            r#""size": [{"t": 0, "v": [0.2, 0.5]}, {"t": 1, "v": [0.5, 0.5]}], "outline": 0.02"#,
            r#""size": [0.5, 0.5], "outline": 0.02, "fill_opacity": 0"#,
            r#""size": [0.5, 0.5], "outline": 0.02, "trim_end": 0.5"#,
            r#""size": [0.5, 0.5], "outline": 0.02, "trim_start": 0.2"#,
            r#""size": [0.5, 0.5], "outline": 0.02, "trim_offset": 0.25"#,
        ] {
            assert_ne!(described(variant), plain, "{variant}");
        }
    }
}
