//! A linter for timelines: problems an agent would otherwise have to watch
//! the video or listen to it to notice.
//!
//! Most rules read the timeline alone. `black` and `low_contrast_text` look
//! at small pictures of sampled frames, drawn in one pass in time order;
//! the sound rules measure the mix a render makes, mixed once from start to
//! end, with each track's level kept on the way.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use anyhow::Result;
use dukcut_core::describe::gaps;
use dukcut_core::project::{Animated, Channels, Pitch, Transition};
use dukcut_core::words::spoken;
use dukcut_core::{Clip, Source, Timeline, TrackKind};
use schemars::JsonSchema;
use serde::Serialize;

use crate::compose::{Compositor, Mixer, placement, sprite_rect, text_picture};
use crate::dynamics::LoudnessMeter;
use crate::mix::{Master, TrackEnergy};
use crate::stills::Canvas;

/// How much a finding matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Probably a mistake: look at it.
    Warning,
    /// Often intended: worth knowing, nothing to fix unless it was not.
    Info,
}

/// Something in the rendered result that is probably not intended.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Finding {
    /// Stable machine-readable identifier.
    pub code: &'static str,
    /// Timeline seconds.
    pub start: f64,
    pub end: f64,
    pub message: String,
    pub hint: String,
    pub level: Level,
    /// The clip it is about: its id, or `outer/inner` inside a composition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// The track of that clip, or the track it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
}

impl Finding {
    fn new(
        code: &'static str,
        start: f64,
        end: f64,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        debug_assert!(
            dukcut_core::project::CHECK_CODES.contains(&code),
            "{code} is not listed in CHECK_CODES"
        );
        Finding {
            code,
            start,
            end,
            message: message.into(),
            hint: hint.into(),
            level: Level::Warning,
            clip: None,
            track: None,
        }
    }

    fn about(mut self, clip: impl Into<String>, track: &str) -> Self {
        self.clip = Some(clip.into());
        self.track = Some(track.to_string());
        self
    }

    fn on_track(mut self, track: &str) -> Self {
        self.track = Some(track.to_string());
        self
    }

    fn info(mut self) -> Self {
        self.level = Level::Info;
        self
    }

    /// Whether the `check.ignore` entry `entry` silences it.
    fn ignored_by(&self, entry: &str) -> bool {
        let Ok((code, id)) = dukcut_core::project::check_ignore_entry(entry) else {
            return false;
        };
        code == self.code
            && id.is_none_or(|id| {
                self.track.as_deref() == Some(id)
                    || self
                        .clip
                        .as_deref()
                        .is_some_and(|path| path.split('/').any(|part| part == id))
            })
    }
}

#[derive(Clone, Debug)]
pub struct CheckOptions {
    /// Output frames to inspect; the whole timeline when `None`.
    pub frames: Option<Range<i64>>,
    /// Decode pictures to look for black stretches and text that is hard
    /// to read. The slowest check.
    pub pictures: bool,
    /// Decode and mix audio to look for clipping, silence and the other
    /// sound rules.
    pub audio: bool,
    /// Only these codes, when given.
    pub only: Option<Vec<String>>,
    /// Not these codes.
    pub skip: Vec<String>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions {
            frames: None,
            pictures: true,
            audio: true,
            only: None,
            skip: Vec::new(),
        }
    }
}

impl CheckOptions {
    fn wants(&self, code: &str) -> bool {
        self.only
            .as_ref()
            .is_none_or(|only| only.iter().any(|wanted| wanted == code))
            && !self.skip.iter().any(|skipped| skipped == code)
    }

    fn wants_any(&self, codes: &[&str]) -> bool {
        codes.iter().any(|code| self.wants(code))
    }
}

/// Text closer to an edge than this fraction of the picture may be cut off by a screen.
const SAFE_MARGIN: f32 = 0.025;
/// Title safe: text inside this margin of an edge is crowded or covered by
/// a player's controls (SMPTE ST 2046-1 title safe area, 90%).
const TITLE_SAFE: f32 = 0.05;
/// On a vertical video, the share of the height at the top and at the
/// bottom that short-video apps (TikTok, Reels, Shorts) cover with their
/// own controls and captions. Their overlays are larger than this; these
/// are the parts all of them cover.
const VERTICAL_TOP: f32 = 0.07;
const VERTICAL_BOTTOM: f32 = 0.15;
/// Luma at or below this average counts as a black picture (16 is video black).
const BLACK_LUMA: u64 = 22;
/// Mixed audio quieter than this RMS (−60 dB) counts as silence.
const SILENCE_RMS: f32 = 0.001;
/// Silences shorter than this are normal pauses.
const MIN_SILENCE_SECONDS: f64 = 1.0;
/// Fewer source pixels per output pixel than this is a visible enlargement
/// (720p on a 1080p canvas is 0.667 and passes).
const UPSCALED: f64 = 0.66;
/// A clip seen for fewer frames than this is a flash.
const SHORT_FRAMES: i64 = 5;
/// Letters smaller than this fraction of the picture's height (24 px at
/// 1080p) are hard to read on a phone.
const SMALL_TEXT: f64 = 0.022;
/// Reading time: this many seconds, plus one per this many characters.
const READ_BASE: f64 = 0.3;
const READ_CHARS_PER_SECOND: f64 = 25.0;
/// WCAG 2 minimum contrast for large text.
const MIN_CONTRAST: f64 = 3.0;
/// A jump in the source smaller than this between two clips of one
/// recording looks like a stutter rather than a cut.
const JUMP_CUT_SECONDS: f64 = 0.3;
/// Two clips of one recording replaying up to this much of it again (and
/// less than half of the second clip: more is a replay on purpose).
const REPEAT_SECONDS: f64 = 0.5;
/// How far inside a word a cut may fall before it is heard as chopped:
/// transcripts' word edges are good to a few hundredths of a second.
const WORD_TOLERANCE: f64 = 0.03;
/// Loudness outside this range without `output.loudness` is too quiet or
/// too loud for where videos are played.
const QUIET_LUFS: f64 = -24.0;
const LOUD_LUFS: f64 = -10.0;
/// A sound edge louder than this (−30 dBFS RMS over 10 ms) is heard.
const EDGE_RMS: f64 = 0.0316;
/// Speech should be this many dB above any other track.
const VOICE_OVER_DB: f64 = 10.0;
/// A channel this many dB under the other is as good as silent.
const MONO_SIDE_DB: f64 = 40.0;

/// What `check` finds, and how loud the result is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// The rendered sound, when the audio was checked and there is any.
    pub audio: Option<Loudness>,
    /// Findings left out because the project's `check.ignore` names them.
    pub ignored: usize,
}

/// Levels of the sound a render produces, ducking, normalization and
/// limiter included.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Loudness {
    /// Integrated loudness in LUFS (ITU-R BS.1770), or `None` when the
    /// sound is too short or too quiet to measure.
    pub integrated: Option<f64>,
    /// Loudest sample, in dB relative to full scale; at least -120.
    pub peak_db: f64,
    /// Integrated loudness before normalization, when there is a target.
    pub before_normalization: Option<f64>,
}

/// Inspects `timeline` and returns what it finds, earliest first.
pub fn check(timeline: &Timeline, options: &CheckOptions) -> Result<Vec<Finding>> {
    Ok(inspect(timeline, options)?.findings)
}

/// Like [`check`], and also measures the loudness of the sound.
pub fn inspect(timeline: &Timeline, options: &CheckOptions) -> Result<Report> {
    let frames = options.frames.clone().unwrap_or(0..timeline.frames);
    let whole = frames == (0..timeline.frames);
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let mut findings = Vec::new();

    let no_picture = match timeline
        .tracks
        .iter()
        .any(|track| track.kind == TrackKind::Video)
    {
        true => gaps(timeline, frames.clone()),
        false => Vec::new(),
    };
    for gap in &no_picture {
        findings.push(Finding::new(
            "gap",
            seconds(gap.start),
            seconds(gap.end),
            "no clip shows a picture; only the background is visible",
            format!(
                "extend a neighbouring clip, or close it with a cut op from {:.3} to {:.3}",
                seconds(gap.start),
                seconds(gap.end)
            ),
        ));
    }

    // A blend mode or an adjustment clip works on what is beneath it; over
    // nothing but the background it is probably on the wrong track.
    for (t, track) in timeline.tracks.iter().enumerate() {
        for clip in track.clips.iter().filter(|clip| clip.uses_backdrop()) {
            let mut bare = vec![clip.start_frame.max(frames.start)..clip.end_frame.min(frames.end)];
            for below in timeline.tracks[..t]
                .iter()
                .flat_map(|track| &track.clips)
                .filter(|below| below.shows_picture())
            {
                bare = bare
                    .into_iter()
                    .flat_map(|range| {
                        [
                            range.start..range.end.min(below.start_frame),
                            range.start.max(below.end_frame)..range.end,
                        ]
                    })
                    .filter(|range| range.start < range.end)
                    .collect();
            }
            bare.retain(|range| range.start < range.end);
            let (what, hint) = match clip.is_adjustment() {
                true => (
                    format!(
                        "adjustment clip {} has nothing beneath it to change",
                        clip.id
                    ),
                    "move it to a track above the clips it should change, or trim it to them",
                ),
                false => (
                    format!(
                        "clip {} blends ({}) with nothing but the background",
                        clip.id,
                        clip.blend.name()
                    ),
                    "move it to a track above the clips it should blend with, or set blend to normal",
                ),
            };
            for range in bare {
                findings.push(
                    Finding::new(
                        "nothing_beneath",
                        seconds(range.start),
                        seconds(range.end),
                        what.clone(),
                        hint,
                    )
                    .about(&clip.id, &track.id),
                );
            }
        }
    }

    // Keeping the pitch far from the source's own pace cuts the sound into
    // audibly repeated or skipped pieces.
    for track in &timeline.tracks {
        for clip in track
            .clips
            .iter()
            .filter(|clip| frames.start < clip.end_frame && clip.start_frame < frames.end)
            .filter(|clip| clip.plays_audio() && clip.pitch == Pitch::Keep)
            // Backwards or forwards, what matters is how fast.
            .filter(|clip| {
                let speeds = clip.speed.values();
                speeds
                    .iter()
                    .any(|speed| !(0.5..=2.0).contains(&speed.abs()))
            })
        {
            findings.push(Finding::new(
            "stretched_audio",
            seconds(clip.start_frame),
            seconds(clip.end_frame),
            format!(
                "clip {} plays its sound at speed {} with its pitch kept, which can sound choppy or echoing",
                clip.id,
                match clip.speed.fixed() {
                    Some(speed) => speed.to_string(),
                    None => {
                        let speeds = clip.speed.values();
                        format!(
                            "{} to {}",
                            speeds.iter().copied().fold(f64::INFINITY, f64::min),
                            speeds.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        )
                    }
                }
            ),
            "keep the speed between 0.5 and 2 (-0.5 and -2 backwards), set pitch to shift, or mute the clip",
        ).about(&clip.id, &track.id));
        }
    }

    let scopes = scopes(timeline, frames.clone());
    let canvas = (timeline.width, timeline.height);

    // Text is laid out for the real canvas to see where its edges fall.
    let mut texts = Vec::new();
    placed(timeline, 0, frames.clone(), "", &mut texts);
    let mut readable = Vec::new();
    for shown in &texts {
        let (clip, track) = (shown.clip, shown.track);
        let Source::Text { text, font } = &clip.source else {
            continue;
        };
        let path = shown.path();
        let (from, to) = (seconds(shown.frames.start), seconds(shown.frames.end));
        let text_rules = [
            "text_clipped",
            "text_near_edge",
            "unsafe_area",
            "low_contrast_text",
        ];
        if !options.wants_any(&text_rules) {
            continue;
        }
        // The color does not change where the letters fall, and a caption
        // leaves room for its words as large as they get.
        let sprite = text_picture(text, [255; 3], font.as_deref(), canvas, timeline.fps)?;
        let largest = clip.scale.swept().into_iter().fold(0.0, f64::max) as f32;
        let angles = turns(&clip.rotation);
        // How far inside the canvas each edge of the text stays, at its
        // worst moment: left, right, top, bottom.
        let mut insets = [f32::INFINITY; 4];
        for position in clip.position.swept() {
            for angle in &angles {
                let rect = sprite_rect(&sprite, largest, position.map(|v| v as f32), canvas);
                // A turned box is judged by the upright box around it.
                let (cos, sin) = (angle.cos().abs(), angle.sin().abs());
                let (width, height) = (
                    rect.width * cos + rect.height * sin,
                    rect.width * sin + rect.height * cos,
                );
                let x = rect.x + (rect.width - width) / 2.0;
                let y = rect.y + (rect.height - height) / 2.0;
                let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
                for (inset, value) in insets.iter_mut().zip([
                    x / cw,
                    (cw - x - width) / cw,
                    y / ch,
                    (ch - y - height) / ch,
                ]) {
                    *inset = inset.min(value);
                }
            }
        }
        let inset = insets.iter().copied().fold(f32::INFINITY, f32::min);
        let edge = if inset < 0.0 {
            Some((
                "text_clipped",
                "extends past the edge of the picture",
                "move its position toward the center, or lower its size or max_width",
            ))
        } else if inset < SAFE_MARGIN {
            Some((
                "text_near_edge",
                "sits closer to the edge than screens reliably show",
                "keep text at least 2.5% of the picture away from every edge",
            ))
        } else {
            None
        };
        if let Some((code, message, hint)) = edge {
            findings.push(
                Finding::new(code, from, to, format!("text {} {message}", clip.id), hint)
                    .about(&path, &track.id),
            );
        } else if let Some(finding) = unsafe_area(timeline, clip, insets) {
            findings.push(Finding {
                start: from,
                end: to,
                ..finding.about(&path, &track.id)
            });
        }
        readable.push((shown, sprite));
    }

    for shown in &texts {
        let (clip, track) = (shown.clip, shown.track);
        let Source::Text { text, .. } = &clip.source else {
            continue;
        };
        let path = shown.path();
        let (from, to) = (seconds(shown.frames.start), seconds(shown.frames.end));
        // The size it has for most of the time it is seen: a pop-in from
        // nothing is not small text.
        let scale = typical(&clip.scale, clip.local_seconds(clip.end_frame, fps));
        let height = text.size * scale;
        if options.wants("text_too_small") && height < SMALL_TEXT {
            findings.push(
                Finding::new(
                    "text_too_small",
                    from,
                    to,
                    format!(
                        "text {} is {:.1}% of the picture's height ({:.0} px here), under {:.1}% ({:.0} px), hard to read on a phone",
                        clip.id,
                        height * 100.0,
                        height * timeline.height as f64,
                        SMALL_TEXT * 100.0,
                        SMALL_TEXT * timeline.height as f64
                    ),
                    format!(
                        "raise text.size to at least {:.3}{}",
                        SMALL_TEXT / scale.max(1e-6),
                        match scale == 1.0 {
                            true => String::new(),
                            false => format!(" (it is drawn at scale {scale:.2})"),
                        }
                    ),
                )
                .about(&path, &track.id),
            );
        }
        // Captions whose words carry times follow the voice, which sets
        // their pace.
        if options.wants("text_too_brief") && !text.is_timed() {
            let characters = text.shown().chars().filter(|c| !c.is_whitespace()).count();
            let needed = READ_BASE + characters as f64 / READ_CHARS_PER_SECOND;
            let lasts = seconds(clip.end_frame) - seconds(clip.start_frame);
            if characters > 0 && lasts + 1e-6 < needed {
                findings.push(
                    Finding::new(
                        "text_too_brief",
                        from,
                        to,
                        format!(
                            "text {} shows {characters} characters for {lasts:.2}s; reading them takes about {needed:.2}s",
                            clip.id
                        ),
                        format!(
                            "lengthen it: {{\"op\":\"trim\",\"clip\":\"{}\",\"tail\":{}}} (if nothing follows it on its track), or shorten the text",
                            clip.id,
                            number(-(needed - lasts))
                        ),
                    )
                    .about(&path, &track.id),
                );
            }
        }
    }

    if options.wants("upscaled") {
        enlarged(timeline, 0, frames.clone(), "", 1.0, &mut findings);
    }

    for scope in &scopes {
        structure(timeline, scope, options, &no_picture, &mut findings);
        if options.wants("audio_cut_mid_word") {
            mid_word(timeline, scope, &mut findings);
        }
    }

    if whole {
        hygiene(timeline, options, &mut findings);
    }
    if options.wants("offbeat_cut") {
        offbeat(timeline, &frames, &mut findings);
    }

    if options.pictures && options.wants_any(&["black", "low_contrast_text"]) {
        look(
            timeline,
            options,
            &frames,
            &no_picture,
            &readable,
            &mut findings,
        )?;
    }

    let mut audio = None;
    if options.audio && Mixer::has_audio(timeline) {
        audio = Some(listen(timeline, options, &frames, whole, &mut findings)?);
    }

    findings.retain(|finding| options.wants(finding.code));
    let before = findings.len();
    findings.retain(|finding| {
        !timeline
            .check_ignore
            .iter()
            .any(|entry| finding.ignored_by(entry))
    });
    let ignored = before - findings.len();
    findings.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(Report {
        findings,
        audio,
        ignored,
    })
}

/// A number as JSON writes it, to the millisecond.
fn number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    match rounded == 0.0 {
        true => "0".into(),
        false => format!("{rounded}"),
    }
}

/// A clip seen on the timeline.
struct Shown<'t> {
    clip: &'t Clip,
    track: &'t dukcut_core::Track,
    /// Output frames it covers within those checked.
    frames: Range<i64>,
    /// Add to the clip's own frames for output frames.
    offset: i64,
    /// `outer/` for each composition it is inside.
    prefix: String,
}

impl Shown<'_> {
    fn path(&self) -> String {
        format!("{}{}", self.prefix, self.clip.id)
    }
}

/// The clips that touch `within`, each with the output frames it covers
/// there: the timeline's own, `offset` frames from its start, and those of
/// the compositions that clips show where and as they are. A composition
/// that is moved, scaled, turned or cropped puts its clips somewhere only
/// a look at the picture can tell.
fn placed<'t>(
    timeline: &'t Timeline,
    offset: i64,
    within: Range<i64>,
    prefix: &str,
    found: &mut Vec<Shown<'t>>,
) {
    for track in &timeline.tracks {
        for clip in &track.clips {
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if shown.start >= shown.end {
                continue;
            }
            found.push(Shown {
                clip,
                track,
                frames: shown.clone(),
                offset,
                prefix: prefix.to_string(),
            });
            if let Source::Composition(nested) = &clip.source {
                let as_it_is = clip.scale == Animated::Fixed(1.0)
                    && clip.position == Animated::Fixed([0.0, 0.0])
                    && clip.rotation == Animated::Fixed(0.0)
                    && clip.crop.is_none();
                if as_it_is {
                    let start = offset + clip.start_frame - nested.first;
                    placed(
                        &nested.timeline,
                        start,
                        shown,
                        &format!("{prefix}{}/", clip.id),
                        found,
                    );
                }
            }
        }
    }
}

/// A timeline the project plays: its own, or a composition where a clip
/// plays it.
struct Scope<'t> {
    timeline: &'t Timeline,
    /// Add to its frames for output frames.
    offset: i64,
    /// Output frames where it plays, within those checked.
    within: Range<i64>,
    /// `outer/` for each clip playing it.
    prefix: String,
    /// Whether it is the project's own timeline.
    top: bool,
}

/// The project's timeline and every composition it plays, however a clip
/// shows it.
fn scopes(timeline: &Timeline, frames: Range<i64>) -> Vec<Scope<'_>> {
    let mut out = vec![Scope {
        timeline,
        offset: 0,
        within: frames,
        prefix: String::new(),
        top: true,
    }];
    let mut next = 0;
    while next < out.len() {
        let (timeline, offset, within, prefix) = (
            out[next].timeline,
            out[next].offset,
            out[next].within.clone(),
            out[next].prefix.clone(),
        );
        for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
            let Source::Composition(nested) = &clip.source else {
                continue;
            };
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if shown.start < shown.end {
                out.push(Scope {
                    timeline: &nested.timeline,
                    offset: offset + clip.start_frame - nested.first,
                    within: shown,
                    prefix: format!("{prefix}{}/", clip.id),
                    top: false,
                });
            }
        }
        next += 1;
    }
    out
}

/// The value an animation holds for most of `length` seconds: its median
/// over the clip.
fn typical(value: &Animated<f64>, length: f64) -> f64 {
    if let Some(fixed) = value.fixed() {
        return fixed;
    }
    let mut samples: Vec<f64> = (0..64)
        .filter_map(|n| value.at(length * (n as f64 + 0.5) / 64.0))
        .collect();
    samples.sort_by(f64::total_cmp);
    samples.get(samples.len() / 2).copied().unwrap_or(1.0)
}

/// Text within the title-safe margin, or, on a vertical video, under the
/// controls short-video apps draw over the top and bottom.
fn unsafe_area(timeline: &Timeline, clip: &Clip, insets: [f32; 4]) -> Option<Finding> {
    let vertical = timeline.height as f32 / timeline.width as f32 >= 1.7;
    let margins = match vertical {
        true => [TITLE_SAFE, TITLE_SAFE, VERTICAL_TOP, VERTICAL_BOTTOM],
        false => [TITLE_SAFE; 4],
    };
    let names = ["left", "right", "top", "bottom"];
    let over: Vec<usize> = (0..4).filter(|&e| insets[e] < margins[e] - 1e-4).collect();
    if over.is_empty() {
        return None;
    }
    let what: Vec<String> = over
        .iter()
        .map(|&e| {
            format!(
                "{:.1}% from the {} edge (keep {:.0}%{})",
                insets[e] * 100.0,
                names[e],
                margins[e] * 100.0,
                match (vertical, e) {
                    (true, 2 | 3) => ": app controls cover it on TikTok, Reels and Shorts",
                    _ => "",
                }
            )
        })
        .collect();
    // Position units are half the canvas: moving by d shifts by d/2 of it.
    let mut shift = [0f64; 2];
    let mut squeezed = false;
    for &e in &over {
        // A little more, so the rounded position is inside.
        let needed = 2.0 * (margins[e] - insets[e]) as f64 + 0.002;
        let (axis, sign) = match e {
            0 => (0, 1.0),
            1 => (0, -1.0),
            2 => (1, 1.0),
            _ => (1, -1.0),
        };
        if shift[axis] != 0.0 && shift[axis].signum() != sign {
            squeezed = true;
        }
        shift[axis] += sign * needed;
    }
    let hint = match (squeezed, clip.position.fixed()) {
        (true, _) => {
            "it is too large to fit inside the margins: lower its size or max_width".into()
        }
        (false, Some([x, y])) => {
            let (x, y) = (x + shift[0], y + shift[1]);
            // Moving away from one edge must not push it into the other.
            let fits = over.len() == 1
                || over.iter().all(|&e| match e {
                    0 | 1 => insets[1 - e] as f64 - shift[0].abs() / 2.0 >= margins[1 - e] as f64,
                    _ => insets[5 - e] as f64 - shift[1].abs() / 2.0 >= margins[5 - e] as f64,
                });
            match fits {
                true => format!(
                    "move it inside: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"position\":[{}, {}]}}}}",
                    clip.id,
                    number(x),
                    number(y)
                ),
                false => "lower its size or max_width so it fits inside the margins".into(),
            }
        }
        (false, None) => format!(
            "move its position keys by [{}, {}], or lower its size",
            number(shift[0]),
            number(shift[1])
        ),
    };
    Some(Finding::new(
        "unsafe_area",
        0.0,
        0.0,
        format!("text {} comes within {}", clip.id, what.join(", ")),
        hint,
    ))
}

/// Media drawn much larger than its source: `grown` is how much the
/// compositions around it enlarge it.
fn enlarged(
    timeline: &Timeline,
    offset: i64,
    within: Range<i64>,
    prefix: &str,
    grown: f64,
    findings: &mut Vec<Finding>,
) {
    let canvas = (timeline.width, timeline.height);
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in &track.clips {
            let shown = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if shown.start >= shown.end || !clip.shows_picture() {
                continue;
            }
            // A blurred picture hides its own softness.
            if clip.effects.blur.values().iter().any(|&blur| blur > 0.0) {
                continue;
            }
            let source = match &clip.source {
                Source::Media(media) => match media.picture {
                    // SVG files are drawn for the canvas, under .dukcut/svg.
                    Some(_)
                        if media
                            .path
                            .parent()
                            .is_some_and(|dir| dir.ends_with(".dukcut/svg")) =>
                    {
                        continue;
                    }
                    Some(size) => size,
                    None => continue,
                },
                Source::Composition(_) => canvas,
                _ => continue,
            };
            let largest = clip.scale.swept().into_iter().fold(0.0, f64::max);
            let crops = match &clip.crop {
                Some(crop) => crop.swept(),
                None => vec![[0.0, 0.0, 1.0, 1.0]],
            };
            // Source pixels per output pixel, at the worst moment.
            let density = crops
                .iter()
                .map(|crop| {
                    let (_, _, w, h) = crate::compose::crop_rect(Some(*crop), source.0, source.1);
                    let rect = placement(clip.fit, largest as f32, [0.0, 0.0], (w, h), canvas);
                    (w as f64 / rect.width as f64).min(h as f64 / rect.height as f64)
                })
                .fold(f64::INFINITY, f64::min)
                / grown;
            match &clip.source {
                Source::Composition(nested) => {
                    let start = offset + clip.start_frame - nested.first;
                    enlarged(
                        &nested.timeline,
                        start,
                        shown,
                        &format!("{prefix}{}/", clip.id),
                        1.0 / density.max(1e-9),
                        findings,
                    );
                }
                _ if density < UPSCALED => {
                    let fixed = clip.crop.is_none() && grown == 1.0;
                    findings.push(
                        Finding::new(
                            "upscaled",
                            seconds(shown.start),
                            seconds(shown.end),
                            format!(
                                "clip {} is drawn {:.2}× larger than its source ({}x{}), so it looks soft",
                                clip.id,
                                1.0 / density,
                                source.0,
                                source.1
                            ),
                            match fixed {
                                true => format!(
                                    "use a source of at least {}x{} pixels, or lower scale to {:.2} or less",
                                    (source.0 as f64 / density * UPSCALED).ceil(),
                                    (source.1 as f64 / density * UPSCALED).ceil(),
                                    (largest * density / UPSCALED * 100.0).floor() / 100.0
                                ),
                                false => "use a larger source, or crop and scale it less".into(),
                            },
                        )
                        .about(format!("{prefix}{}", clip.id), &track.id),
                    );
                }
                _ => {}
            }
        }
    }
}

/// Where a clip's sound begins and ends in its source, at a fixed forward
/// speed: `None` for anything else.
fn source_span(clip: &Clip, fps: dukcut_core::FrameRate) -> Option<(String, f64, f64, f64)> {
    let media = clip.media()?;
    let speed = clip.speed.fixed().filter(|&speed| speed > 0.0)?;
    if media.still {
        return None;
    }
    let from = media.source_in.as_secs_f64();
    let length = (fps.frame_time(clip.end_frame) - fps.frame_time(clip.start_frame)).as_secs_f64();
    Some((media.asset.clone(), from, from + length * speed, speed))
}

/// Short clips and slivers, jump cuts and replays in one scope.
fn structure(
    timeline: &Timeline,
    scope: &Scope,
    options: &CheckOptions,
    no_picture: &[Range<i64>],
    findings: &mut Vec<Finding>,
) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let frame_seconds = 1.0 / fps.as_f64();
    let inside = |range: &Range<i64>| {
        range.start + scope.offset < scope.within.end
            && range.end + scope.offset > scope.within.start
    };
    for (t, track) in scope.timeline.tracks.iter().enumerate() {
        let footage = |clip: &Clip| {
            clip.shows_picture() && matches!(clip.source, Source::Media(_) | Source::Composition(_))
        };
        if options.wants("short_clip") {
            for clip in track.clips.iter().filter(|clip| footage(clip)) {
                let seen = clip.shown();
                let length = seen.end - seen.start;
                if length < SHORT_FRAMES && inside(&seen) {
                    findings.push(
                        Finding::new(
                            "short_clip",
                            seconds(seen.start + scope.offset),
                            seconds(seen.end + scope.offset),
                            format!(
                                "clip {} is seen for {length} frame{} ({:.3}s): it flashes by like a glitch",
                                clip.id,
                                if length == 1 { "" } else { "s" },
                                length as f64 * frame_seconds
                            ),
                            format!(
                                "remove it ({{\"op\":\"remove_clip\",\"clip\":\"{}\",\"ripple\":true}}) or lengthen it to at least {SHORT_FRAMES} frames",
                                clip.id
                            ),
                        )
                        .about(format!("{}{}", scope.prefix, clip.id), &track.id),
                    );
                }
            }
            // A sliver between two pieces of footage shows what is beneath
            // for a moment; over nothing at all, `gap` says so.
            for pair in track.clips.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                let sliver = a.end_frame..b.start_frame;
                let length = sliver.end - sliver.start;
                let outer = sliver.start + scope.offset..sliver.end + scope.offset;
                let reported = scope.top
                    && no_picture
                        .iter()
                        .any(|gap| gap.start <= outer.start && outer.end <= gap.end);
                if length > 0
                    && length < SHORT_FRAMES
                    && footage(a)
                    && footage(b)
                    && inside(&sliver)
                    && !reported
                    && (t > 0 || !scope.top)
                {
                    findings.push(
                        Finding::new(
                            "short_clip",
                            seconds(outer.start),
                            seconds(outer.end),
                            format!(
                                "a {length}-frame gap between clips {} and {} on track {} flashes what is beneath",
                                a.id, b.id, track.id
                            ),
                            format!(
                                "close it: {{\"op\":\"trim\",\"clip\":\"{}\",\"tail\":{}}}",
                                a.id,
                                number(-(length as f64 * frame_seconds))
                            ),
                        )
                        .about(format!("{}{}", scope.prefix, b.id), &track.id),
                    );
                }
            }
        }
        if !options.wants_any(&["jump_cut", "repeated_frames"]) {
            continue;
        }
        for pair in track.clips.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if a.end_frame != b.start_frame || !inside(&(a.end_frame - 1..b.start_frame + 1)) {
                continue;
            }
            let (Some((asset_a, _, out, speed_a)), Some((asset_b, from, until, speed_b))) =
                (source_span(a, fps), source_span(b, fps))
            else {
                continue;
            };
            if asset_a != asset_b || (speed_a - speed_b).abs() > 1e-9 {
                continue;
            }
            let jump = from - out;
            let tolerance = 1.5 * frame_seconds * speed_a;
            let at = seconds(b.start_frame + scope.offset);
            let path = format!("{}{}", scope.prefix, b.id);
            let same_place = a.scale == b.scale
                && a.position == b.position
                && a.crop == b.crop
                && a.rotation == b.rotation
                && a.fit == b.fit;
            if jump > tolerance
                && jump <= JUMP_CUT_SECONDS
                && a.shows_picture()
                && b.shows_picture()
                && same_place
                && b.transition.is_none()
                && a.fade_out == 0
                && b.fade_in == 0
            {
                findings.push(
                    Finding::new(
                        "jump_cut",
                        at,
                        at,
                        format!(
                            "clips {} and {} show one recording with {:.3}s of it left out: the picture jumps",
                            a.id, b.id, jump
                        ),
                        format!(
                            "fine if intended (a removed word); to smooth it, a short dissolve ({{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"transition\":{{\"kind\":\"dissolve\",\"duration\":0.1}}}}}}) or a punch-in (scale 1.1 on {})",
                            b.id, b.id
                        ),
                    )
                    .about(path, &track.id)
                    .info(),
                );
            } else if jump < -tolerance
                && jump >= -REPEAT_SECONDS
                && -jump < (until - from) / 2.0
                && b.transition.is_none()
            {
                findings.push(
                    Finding::new(
                        "repeated_frames",
                        at,
                        at + -jump / speed_b,
                        format!(
                            "clip {} plays again {:.3}s of {} that clip {} has just played",
                            b.id, -jump, asset_b, a.id
                        ),
                        format!(
                            "{{\"op\":\"trim\",\"clip\":\"{}\",\"head\":{},\"ripple\":true}} starts it where {} ends",
                            b.id,
                            number(-jump / speed_b),
                            a.id
                        ),
                    )
                    .about(path, &track.id),
                );
            }
        }
    }
}

/// Cuts that fall inside a word of a transcript.
fn mid_word(timeline: &Timeline, scope: &Scope, findings: &mut Vec<Finding>) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let tolerance = 1.5 / fps.as_f64();
    for track in &scope.timeline.tracks {
        for (index, clip) in track.clips.iter().enumerate() {
            let Some(media) = clip.media() else {
                continue;
            };
            let Some(transcript) = &media.transcript else {
                continue;
            };
            if !media.audio || clip.is_frozen() {
                continue;
            }
            let Some((asset, from, to, speed)) = source_span(clip, fps) else {
                continue;
            };
            // One recording carried on across the edge is no cut.
            let continues = |other: Option<&Clip>, edge: f64, before: bool| {
                other.is_some_and(|other| {
                    let touching = match before {
                        true => other.end_frame == clip.start_frame,
                        false => other.start_frame == clip.end_frame,
                    };
                    touching
                        && source_span(other, fps).is_some_and(|(other_asset, a, b, _)| {
                            other_asset == asset
                                && (match before {
                                    true => b,
                                    false => a,
                                } - edge)
                                    .abs()
                                    <= tolerance
                        })
                })
            };
            let previous = index.checked_sub(1).map(|i| &track.clips[i]);
            let next = track.clips.get(index + 1);
            let soft_head = clip.fade_in > 0 || clip.transition.is_some();
            let soft_tail = clip.fade_out > 0
                || next.is_some_and(|next| {
                    next.transition.is_some() && next.start_frame == clip.end_frame
                });
            let head = !soft_head && !continues(previous, from, true);
            let tail = !soft_tail && !continues(next, to, false);
            let path = format!("{}{}", scope.prefix, clip.id);
            let start = clip.start_frame + scope.offset;
            let end = clip.end_frame + scope.offset;
            for word in transcript.words().filter(|word| !word.estimated) {
                for (at_head, cut, edge) in [(true, from, start), (false, to, end)] {
                    let hard = match at_head {
                        true => head,
                        false => tail,
                    };
                    if !hard
                        || !(word.start + WORD_TOLERANCE < cut && cut < word.end - WORD_TOLERANCE)
                        || !(scope.within.start <= edge && edge <= scope.within.end)
                    {
                        continue;
                    }
                    let (into, left) = (cut - word.start, word.end - cut);
                    let (side, field, value, heard) = match at_head {
                        // Take the whole word in, or leave all of it out.
                        true if into <= left => ("head", "starts", -into / speed, left),
                        true => ("head", "starts", left / speed, left),
                        false if left <= into => ("tail", "ends", -left / speed, into),
                        false => ("tail", "ends", into / speed, into),
                    };
                    let edge_seconds = seconds(edge);
                    let (a, b) = match at_head {
                        true => (edge_seconds, edge_seconds + heard / speed),
                        false => (edge_seconds - heard / speed, edge_seconds),
                    };
                    findings.push(
                        Finding::new(
                            "audio_cut_mid_word",
                            a,
                            b,
                            format!(
                                "clip {} {field} in the middle of the word {:?} ({:.3}-{:.3} in {}, cut at {:.3}): it sounds chopped",
                                clip.id, word.text, word.start, word.end, asset, cut
                            ),
                            format!(
                                "move the cut to the word's edge: {{\"op\":\"trim\",\"clip\":\"{}\",\"{side}\":{},\"ripple\":true}}",
                                clip.id,
                                number(value)
                            ),
                        )
                        .about(path.clone(), &track.id),
                    );
                }
            }
        }
    }
}

/// Assets and compositions nothing plays, markers that point nowhere.
fn hygiene(timeline: &Timeline, options: &CheckOptions, findings: &mut Vec<Finding>) {
    let end = timeline.duration().as_secs_f64();
    if options.wants("unused_asset") {
        for id in &timeline.unused_assets {
            findings.push(
                Finding::new(
                    "unused_asset",
                    0.0,
                    0.0,
                    format!("asset {id} is not played by any clip"),
                    format!(
                        "remove it if it is not needed: {{\"op\":\"remove_asset\",\"id\":\"{id}\"}}"
                    ),
                )
                .info(),
            );
        }
    }
    let played: BTreeSet<&str> = timeline
        .all_clips()
        .into_iter()
        .filter_map(|(_, clip)| match &clip.source {
            Source::Composition(nested) => Some(nested.id.as_str()),
            _ => None,
        })
        .collect();
    let unused: Vec<&String> = timeline
        .compositions
        .keys()
        .filter(|id| !played.contains(id.as_str()))
        .collect();
    if options.wants("unused_composition") {
        for id in &unused {
            findings.push(
                Finding::new(
                    "unused_composition",
                    0.0,
                    0.0,
                    format!("composition {id} is not played by any clip"),
                    format!(
                        "remove it if it is not needed: {{\"op\":\"remove_composition\",\"id\":\"{id}\"}}"
                    ),
                )
                .info(),
            );
        }
    }
    if options.wants("marker_past_end") {
        for marker in &timeline.markers {
            let Some((start, _)) = marker.times() else {
                continue;
            };
            if start > end + 1e-9 {
                findings.push(
                    Finding::new(
                        "marker_past_end",
                        end,
                        end,
                        format!(
                            "marker {} at {start:.3} is past the end of the timeline ({end:.3})",
                            marker.id
                        ),
                        format!(
                            "move it ({{\"op\":\"set_marker\",\"id\":\"{}\",\"at\":{}}}) or remove it",
                            marker.id,
                            number(end)
                        ),
                    )
                    .info(),
                );
            }
        }
    }
    if options.wants("hidden_marker") {
        // One note per clip or composition the markers are hidden in.
        let mut hidden: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for marker in &timeline.markers {
            if marker.hidden.is_none() {
                continue;
            }
            let owner = match (&marker.clip, &marker.composition) {
                (Some(clip), _) => format!("clip {clip}"),
                (None, Some(composition)) if unused.contains(&composition) => {
                    continue;
                }
                (None, Some(composition)) => format!("composition {composition}"),
                (None, None) => continue,
            };
            hidden.entry(owner).or_default().push(&marker.id);
        }
        for (owner, ids) in hidden {
            let listed = match ids.len() {
                n if n > 5 => format!("{} and {} more", ids[..5].join(", "), n - 5),
                _ => ids.join(", "),
            };
            let verb = match ids.len() {
                1 => "is",
                _ => "are",
            };
            let what = match owner.starts_with("clip") {
                true => format!("{verb} trimmed away from"),
                false => format!("{verb} outside what is played of"),
            };
            findings.push(
                Finding::new(
                    "hidden_marker",
                    0.0,
                    0.0,
                    format!(
                        "marker{} {listed} {what} {owner}",
                        if ids.len() == 1 { "" } else { "s" }
                    ),
                    "fine if kept for later; otherwise remove them with remove_marker",
                )
                .info(),
            );
        }
    }
}

/// Cuts that just miss the beats a project marked with `mark_beats`, on a
/// track whose other cuts are on them.
fn offbeat(timeline: &Timeline, frames: &Range<i64>, findings: &mut Vec<Finding>) {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    // Series of markers on one clip: `bar_3`, `bar_4` ...
    let mut series: BTreeMap<(String, String), Vec<(f64, String)>> = BTreeMap::new();
    for marker in &timeline.markers {
        let (Some(clip), Some((at, _)), true) =
            (&marker.clip, marker.times(), marker.via.is_empty())
        else {
            continue;
        };
        let Some((prefix, number)) = marker.id.rsplit_once('_') else {
            continue;
        };
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        series
            .entry((clip.clone(), prefix.to_string()))
            .or_default()
            .push((at, marker.id.clone()));
    }
    for ((music, prefix), mut beats) in series {
        if beats.len() < 4 {
            continue;
        }
        beats.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gaps: Vec<f64> = beats.windows(2).map(|pair| pair[1].0 - pair[0].0).collect();
        gaps.sort_by(f64::total_cmp);
        let spacing = gaps[gaps.len() / 2];
        let near = (0.04f64).max(0.6 / fps.as_f64());
        let far = (0.25f64).min(spacing / 4.0);
        if far <= near {
            continue;
        }
        let (first, last) = (
            beats[0].0 - spacing / 2.0,
            beats[beats.len() - 1].0 + spacing / 2.0,
        );
        for track in timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
        {
            let cuts: Vec<(&Clip, &Clip, f64, f64, &str)> = track
                .clips
                .windows(2)
                .filter(|pair| {
                    pair[0].end_frame == pair[1].start_frame
                        && pair.iter().all(|clip| {
                            clip.shows_picture()
                                && matches!(clip.source, Source::Media(_) | Source::Composition(_))
                        })
                })
                .filter_map(|pair| {
                    let at = seconds(pair[1].start_frame);
                    let (distance, beat) = beats
                        .iter()
                        .map(|(time, id)| (at - time, id.as_str()))
                        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))?;
                    (first <= at && at <= last).then_some((&pair[0], &pair[1], at, distance, beat))
                })
                .collect();
            let on = cuts.iter().filter(|cut| cut.3.abs() <= near).count();
            if on < 2 {
                continue;
            }
            for &(a, b, at, distance, beat) in &cuts {
                if distance.abs() <= near
                    || distance.abs() > far
                    || !(frames.start <= b.start_frame && b.start_frame <= frames.end)
                {
                    continue;
                }
                findings.push(
                    Finding::new(
                        "offbeat_cut",
                        at,
                        at,
                        format!(
                            "the cut {}|{} at {at:.3} is {:.3}s {} the beat {beat} ({on} other cuts of track {} are on {prefix} markers)",
                            a.id,
                            b.id,
                            distance.abs(),
                            if distance > 0.0 { "after" } else { "before" },
                            track.id
                        ),
                        format!(
                            "move it onto the beat: {{\"op\":\"snap\",\"track\":\"{}\",\"of\":\"{music}\",\"clips\":[\"{}\"]}}, or to @{beat} by hand",
                            track.id, b.id
                        ),
                    )
                    .about(&b.id, &track.id)
                    .info(),
                );
            }
        }
    }
}

/// Which letter color of a text is judged (`color`, `karaoke.active_color`
/// ...), and the color unless it is the text's own.
type Role = (&'static str, [u8; 3]);

/// WCAG relative luminance of an sRGB color.
fn luminance([r, g, b]: [f64; 3]) -> f64 {
    let linear = |c: f64| match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn rgb_luminance(color: [u8; 3]) -> f64 {
    luminance(color.map(|c| c as f64 / 255.0))
}

/// Luminance of a BT.709 limited-range Y'CbCr pixel.
fn yuv_luminance(y: u8, u: u8, v: u8) -> f64 {
    let y = (y as f64 - 16.0) / 219.0;
    let (cb, cr) = ((u as f64 - 128.0) / 224.0, (v as f64 - 128.0) / 224.0);
    luminance([
        (y + 1.5748 * cr).clamp(0.0, 1.0),
        (y - 0.1873 * cb - 0.4681 * cr).clamp(0.0, 1.0),
        (y + 1.8556 * cb).clamp(0.0, 1.0),
    ])
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Black stretches, and text the picture behind it makes hard to read.
fn look(
    timeline: &Timeline,
    options: &CheckOptions,
    frames: &Range<i64>,
    no_picture: &[Range<i64>],
    readable: &[(&Shown, dukcut_render::text::Sprite)],
    findings: &mut Vec<Finding>,
) -> Result<()> {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    // One small picture per second is enough to notice a black stretch.
    let step = (fps.as_f64().round() as i64).max(1);
    let mut wanted: BTreeMap<i64, (bool, Vec<usize>)> = BTreeMap::new();
    // A dip through black is black on purpose, and so is a picture fading
    // in from black or out to it.
    let mut dips: Vec<Range<i64>> = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter_map(|clip| {
            let entering = clip.transition.as_ref()?;
            matches!(entering.style, Transition::Dip { .. })
                .then(|| clip.start_frame - entering.before..clip.start_frame + entering.after)
        })
        .collect();
    for clip in timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.shows_picture())
    {
        dips.push(clip.start_frame..clip.start_frame + clip.fade_in);
        dips.push(clip.end_frame - clip.fade_out..clip.end_frame);
    }
    if options.wants("black") {
        for frame in frames.clone().step_by(step as usize) {
            if !no_picture
                .iter()
                .chain(&dips)
                .any(|range| range.contains(&frame))
            {
                wanted.entry(frame).or_default().0 = true;
            }
        }
    }
    // The letter colors of each text to judge, and why: an outline that
    // stands out from the letters makes them readable on anything.
    let mut judged: Vec<(usize, Vec<Role>)> = Vec::new();
    if options.wants("low_contrast_text") {
        for (index, (shown, _)) in readable.iter().enumerate() {
            let clip = shown.clip;
            let Source::Text { text, .. } = &clip.source else {
                continue;
            };
            if clip.rotation.values().iter().any(|&angle| angle != 0.0) {
                continue;
            }
            let colors: Vec<[u8; 3]> = text.color.values().into_iter().map(|c| c.0).collect();
            let outlined = text.outline >= 0.05
                && colors.iter().all(|&color| {
                    contrast(rgb_luminance(color), rgb_luminance(text.outline_color.0))
                        >= MIN_CONTRAST
                });
            if outlined {
                continue;
            }
            let mut roles: Vec<(&'static str, [u8; 3])> = vec![("color", [0; 3])];
            for word in &text.words {
                if let (Some(color), None) = (word.color, word.background) {
                    roles.push(("word color", color.0));
                }
            }
            if let Some(karaoke) = text.karaoke.as_ref().filter(|_| text.is_timed()) {
                if karaoke.active_background.is_none() {
                    roles.push(("karaoke.active_color", karaoke.active_color.0));
                }
                for (role, color) in [
                    ("karaoke.spoken_color", karaoke.spoken_color),
                    ("karaoke.unspoken_color", karaoke.unspoken_color),
                ] {
                    if let Some(color) = color {
                        roles.push((role, color.0));
                    }
                }
            }
            // A few moments spread over the time it is seen.
            let seen = shown.frames.clone();
            let length = seen.end - seen.start;
            let count = (length / step).clamp(1, 5);
            for n in 0..count {
                let frame = seen.start + (2 * n + 1) * length / (2 * count);
                wanted.entry(frame).or_default().1.push(judged.len());
            }
            judged.push((index, roles));
        }
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let mut compositor = Compositor::new(timeline);
    let mut small = Canvas::for_timeline(timeline, Some(160));
    let mut large = Canvas::for_timeline(timeline, Some(480));
    let mut black: Vec<Range<i64>> = Vec::new();
    // For each text and color: frames measured, frames hard to read, and
    // the lowest typical contrast.
    let mut measured: BTreeMap<(usize, usize), (usize, usize, f64)> = BTreeMap::new();
    for (&frame, (dark, texts)) in &wanted {
        if *dark {
            small.draw(&mut compositor, frame)?;
            let luma = &small.planes[0];
            if luma.iter().map(|&value| value as u64).sum::<u64>() / luma.len() as u64 <= BLACK_LUMA
            {
                let end = (frame + step).min(frames.end);
                match black.last_mut() {
                    Some(last) if last.end == frame => last.end = end,
                    _ => black.push(frame..end),
                }
            }
        }
        if texts.is_empty() {
            continue;
        }
        large.draw(&mut compositor, frame)?;
        for &which in texts {
            let (index, roles) = &judged[which];
            let (shown, sprite) = &readable[*index];
            let Some(behind) = backdrop(timeline, shown, sprite, &large, frame) else {
                continue;
            };
            let clip = shown.clip;
            let local = clip.local_seconds(frame - shown.offset, fps);
            let Source::Text { text, .. } = &clip.source else {
                continue;
            };
            for (role, (name, color)) in roles.iter().enumerate() {
                let color = match *name {
                    "color" => text.color.at(local).unwrap_or_default().0,
                    _ => *color,
                };
                let letters = rgb_luminance(color);
                let mut ratios: Vec<f64> = behind.iter().map(|&l| contrast(letters, l)).collect();
                ratios.sort_by(f64::total_cmp);
                let typical = ratios[ratios.len() / 2];
                let entry = measured
                    .entry((which, role))
                    .or_insert((0, 0, f64::INFINITY));
                entry.0 += 1;
                entry.2 = entry.2.min(typical);
                if typical < MIN_CONTRAST {
                    entry.1 += 1;
                }
            }
        }
    }
    for range in black {
        findings.push(Finding::new(
            "black",
            seconds(range.start),
            seconds(range.end),
            "the picture is black",
            "check the clip's in point, or trim this part away",
        ));
    }
    // One finding per text: its first color that is hard to read.
    let mut reported = BTreeSet::new();
    for (&(which, role), &(seen, low, lowest)) in &measured {
        if seen == 0 || low * 2 < seen || !reported.insert(which) {
            continue;
        }
        let (index, roles) = &judged[which];
        let (shown, _) = &readable[*index];
        let clip = shown.clip;
        let Source::Text { text, .. } = &clip.source else {
            continue;
        };
        let (name, color) = roles[role];
        let color = match name {
            "color" => text.color.values().first().map_or([255; 3], |c| c.0),
            _ => color,
        };
        let outline = match rgb_luminance(color) > 0.18 {
            true => "#000000",
            false => "#ffffff",
        };
        findings.push(
            Finding::new(
                "low_contrast_text",
                seconds(shown.frames.start),
                seconds(shown.frames.end),
                format!(
                    "text {} ({name} {}) has a contrast of {:.1}:1 with the picture behind it, under {MIN_CONTRAST}:1, on {low} of {seen} frames looked at",
                    clip.id,
                    hex(color),
                    lowest
                ),
                format!(
                    "give it an outline (text.outline 0.08, outline_color {outline}) or a background box (text.background), or another color"
                ),
            )
            .about(shown.path(), &shown.track.id),
        );
    }
    Ok(())
}

/// Luminance of the picture right around the letters of a text at `frame`
/// (`canvas` has the frame drawn), where no letter covers it: inside its
/// box when it has one. `None` when it is barely visible or too little of
/// the picture shows between its letters.
fn backdrop(
    timeline: &Timeline,
    shown: &Shown,
    sprite: &dukcut_render::text::Sprite,
    canvas: &Canvas,
    frame: i64,
) -> Option<Vec<f64>> {
    let clip = shown.clip;
    let Source::Text { text, .. } = &clip.source else {
        return None;
    };
    let fps = timeline.fps;
    let own = frame - shown.offset;
    if clip.opacity_at(own, fps) < 0.5 {
        return None;
    }
    let local = clip.local_seconds(own, fps);
    let scale = clip.scale.at(local).unwrap_or(1.0) as f32;
    if scale <= 0.05 {
        return None;
    }
    let position = clip
        .position
        .at(local)
        .unwrap_or([0.0, 0.0])
        .map(|v| v as f32);
    let full = (timeline.width, timeline.height);
    let rect = sprite_rect(sprite, scale, position, full);
    let k = canvas.width as f32 / full.0 as f32;
    // Around the letters by half their size, or the box they sit in.
    let margin = match text.background {
        Some(_) => 0.0,
        None => 0.5 * text.size as f32 * full.1 as f32 * scale,
    };
    let (x0, y0) = (
        ((rect.x - margin) * k).floor().max(0.0) as u32,
        ((rect.y - margin) * k).floor().max(0.0) as u32,
    );
    let (x1, y1) = (
        (((rect.x + rect.width + margin) * k).ceil() as u32).min(canvas.width),
        (((rect.y + rect.height + margin) * k).ceil() as u32).min(canvas.height),
    );
    // A box is part of the sprite; its letters are what is more opaque.
    let glyph = match text.background {
        Some(_) => (text.background_opacity * 255.0) as u8 + 24,
        None => 24,
    };
    let per_pixel = 1.0 / (k * scale);
    let mut out = Vec::new();
    for cy in y0..y1 {
        for cx in x0..x1 {
            // The sprite pixels this canvas pixel covers.
            let sx0 = ((cx as f32 / k - rect.x) / scale).floor() as i64;
            let sy0 = ((cy as f32 / k - rect.y) / scale).floor() as i64;
            let reach = per_pixel.ceil() as i64;
            let mut covered = false;
            let mut inside = false;
            'scan: for sy in sy0..=sy0 + reach {
                for sx in sx0..=sx0 + reach {
                    if sx < 0 || sy < 0 || sx >= sprite.width as i64 || sy >= sprite.height as i64 {
                        continue;
                    }
                    inside = true;
                    if sprite.alpha_at(sx as u32, sy as u32) > glyph {
                        covered = true;
                        break 'scan;
                    }
                }
            }
            if covered || (text.background.is_some() && !inside) {
                continue;
            }
            let at = (cy * canvas.width + cx) as usize;
            let chroma = ((cy / 2) * (canvas.width / 2) + cx / 2) as usize;
            out.push(yuv_luminance(
                canvas.planes[0][at],
                canvas.planes[1][chroma],
                canvas.planes[2][chroma],
            ));
        }
    }
    (out.len() >= 12).then_some(out)
}

/// A clip edge where sound starts or stops without a fade.
struct Edge {
    frame: i64,
    clip: String,
    id: String,
    track: String,
    starts: bool,
    /// The clip on the other side plays the same recording.
    same_recording: bool,
    /// A clip with a picture touches it on the other side.
    picture_neighbour: Option<String>,
    /// For a clip that starts: the clip whose sound stops there on the
    /// same track, also without a fade. The cut is one edge of both.
    after: Option<String>,
}

/// Every hard edge of a clip's sound inside `frames`, compositions included.
fn hard_edges(timeline: &Timeline, frames: &Range<i64>) -> Vec<Edge> {
    let fps = timeline.fps;
    let tolerance = 1.5 / fps.as_f64();
    let mut edges = Vec::new();
    for scope in scopes(timeline, frames.clone()) {
        for track in &scope.timeline.tracks {
            for (index, clip) in track.clips.iter().enumerate() {
                if !clip.plays_audio() {
                    continue;
                }
                let span = source_span(clip, fps);
                let previous = index
                    .checked_sub(1)
                    .map(|i| &track.clips[i])
                    .filter(|other| other.end_frame == clip.start_frame);
                let next = track
                    .clips
                    .get(index + 1)
                    .filter(|other| other.start_frame == clip.end_frame);
                // Whether `other` plays the same recording, and on from
                // where this clip leaves it.
                let relation = |other: Option<&Clip>, before: bool| -> (bool, bool) {
                    let (Some(other), Some((asset, from, to, _))) = (other, &span) else {
                        return (false, false);
                    };
                    match source_span(other, fps) {
                        Some((other_asset, a, b, _)) if other_asset == *asset => {
                            let gap = match before {
                                true => b - from,
                                false => a - to,
                            };
                            (true, gap.abs() <= tolerance)
                        }
                        _ => (false, false),
                    }
                };
                let neighbour = |other: Option<&Clip>| {
                    other
                        .filter(|other| other.shows_picture() && clip.shows_picture())
                        .map(|other| other.id.clone())
                };
                let (same_before, continues_before) = relation(previous, true);
                let (same_after, continues_after) = relation(next, false);
                let start = clip.start_frame + scope.offset;
                let end = clip.end_frame + scope.offset;
                let path = format!("{}{}", scope.prefix, clip.id);
                if clip.fade_in == 0 && clip.transition.is_none() && !continues_before && start > 0
                {
                    edges.push(Edge {
                        frame: start,
                        clip: path.clone(),
                        id: clip.id.clone(),
                        track: track.id.clone(),
                        starts: true,
                        same_recording: same_before,
                        picture_neighbour: neighbour(previous),
                        after: None,
                    });
                }
                let next_fades = next.is_some_and(|next| next.transition.is_some());
                if clip.fade_out == 0 && !next_fades && !continues_after {
                    edges.push(Edge {
                        frame: end,
                        clip: path,
                        id: clip.id.clone(),
                        track: track.id.clone(),
                        starts: false,
                        same_recording: same_after,
                        picture_neighbour: neighbour(next),
                        after: None,
                    });
                }
            }
        }
    }
    // Where the video starts or ends, a player starts or stops anyway.
    edges.retain(|edge| {
        frames.start < edge.frame && edge.frame <= frames.end && edge.frame < timeline.frames
    });
    edges.sort_by_key(|edge| edge.frame);
    edges.dedup_by_key(|edge| (edge.frame, edge.starts, edge.track.clone()));
    // Where one clip stops and the next starts on a track, the cut is one
    // edge: the one that starts tells of both.
    let stopping: Vec<(i64, String, String)> = edges
        .iter()
        .filter(|edge| !edge.starts)
        .map(|edge| (edge.frame, edge.track.clone(), edge.id.clone()))
        .collect();
    let mut joined = Vec::new();
    for edge in &mut edges {
        if edge.starts
            && let Some((_, _, id)) = stopping
                .iter()
                .find(|(frame, track, _)| *frame == edge.frame && *track == edge.track)
        {
            edge.after = Some(id.clone());
            joined.push((edge.frame, edge.track.clone()));
        }
    }
    edges.retain(|edge| edge.starts || !joined.contains(&(edge.frame, edge.track.clone())));
    edges
}

/// RMS and mean step between samples of one stretch of interleaved stereo.
fn measure(samples: &[f32]) -> (f64, f64) {
    let pairs = samples.as_chunks::<2>().0;
    if pairs.is_empty() {
        return (0.0, 0.0);
    }
    let rms = (pairs
        .iter()
        .map(|p| (p[0] as f64).powi(2).max((p[1] as f64).powi(2)))
        .sum::<f64>()
        / pairs.len() as f64)
        .sqrt();
    let slope = pairs
        .windows(2)
        .map(|w| ((w[1][0] - w[0][0]).abs() as f64).max((w[1][1] - w[0][1]).abs() as f64))
        .sum::<f64>()
        / (pairs.len().max(2) - 1) as f64;
    (rms, slope)
}

fn db(amplitude: f64) -> f64 {
    (20.0 * amplitude.max(1e-6).log10()).max(-120.0)
}

/// Mixes the timeline's sound as a render does and looks at it.
fn listen(
    timeline: &Timeline,
    options: &CheckOptions,
    frames: &Range<i64>,
    whole: bool,
    findings: &mut Vec<Finding>,
) -> Result<Loudness> {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    // The same mix a render makes, so clipping the limiter removes is
    // not reported.
    let mut mixer = Master::new(timeline)?;
    let per_track = options.wants_any(&["music_over_voice", "mono_side"]);
    if per_track {
        mixer.record_tracks();
    }
    let edges = match options.wants("abrupt_audio") {
        true => hard_edges(timeline, frames),
        false => Vec::new(),
    };
    let window = (timeline.sample_rate / 100).max(1) as usize * 2;
    let edge_frames: BTreeSet<i64> = edges.iter().map(|edge| edge.frame).collect();
    let mut tails: BTreeMap<i64, Vec<f32>> = BTreeMap::new();
    let mut heads: BTreeMap<i64, Vec<f32>> = BTreeMap::new();
    let mut meter = LoudnessMeter::new(timeline.sample_rate);
    let mut loudest = 0f32;
    let mut clipped: Vec<(Range<i64>, f32)> = Vec::new();
    let mut silent: Vec<Range<i64>> = Vec::new();
    for frame in frames.clone() {
        let samples = mixer.mix(frame)?;
        if edge_frames.contains(&(frame + 1)) {
            tails.insert(
                frame + 1,
                samples[samples.len().saturating_sub(window)..].to_vec(),
            );
        }
        if edge_frames.contains(&frame) {
            heads.insert(frame, samples[..window.min(samples.len())].to_vec());
        }
        meter.push(samples);
        loudest = samples.iter().fold(loudest, |peak, s| peak.max(s.abs()));
        let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>()
            / samples.len().max(1) as f32)
            .sqrt();
        let peak = mixer.peak;
        if peak > 1.0 {
            match clipped.last_mut() {
                Some((range, loudest)) if range.end == frame => {
                    (range.end, *loudest) = (frame + 1, loudest.max(peak))
                }
                _ => clipped.push((frame..frame + 1, peak)),
            }
        }
        if rms < SILENCE_RMS {
            match silent.last_mut() {
                Some(range) if range.end == frame => range.end = frame + 1,
                _ => silent.push(frame..frame + 1),
            }
        }
    }
    let loudness = Loudness {
        integrated: meter.integrated(),
        // Digital silence reads -120 rather than minus infinity.
        peak_db: (20.0 * (loudest as f64).log10()).max(-120.0),
        before_normalization: mixer.measured,
    };
    for (range, peak) in clipped {
        let over = 20.0 * peak.log10();
        findings.push(Finding::new(
            "clipping",
            seconds(range.start),
            seconds(range.end),
            format!("the mixed audio exceeds full scale by {over:.1} dB and will distort"),
            format!(
                "lower gain_db on the clips playing here by at least {:.1}, or set output.limiter",
                (over * 10.0).ceil() / 10.0
            ),
        ));
    }
    for range in silent
        .into_iter()
        .filter(|range| seconds(range.end) - seconds(range.start) >= MIN_SILENCE_SECONDS)
    {
        findings.push(Finding::new(
            "silence",
            seconds(range.start),
            seconds(range.end),
            format!(
                "no sound for {:.1}s",
                seconds(range.end) - seconds(range.start)
            ),
            "intended? otherwise add audio here or cut the range",
        ));
    }
    if whole
        && timeline.loudness.is_none()
        && options.wants("loudness")
        && let Some(lufs) = loudness.integrated
    {
        let how = match lufs {
            lufs if lufs < QUIET_LUFS => "quiet",
            lufs if lufs > LOUD_LUFS => "loud",
            _ => "",
        };
        if !how.is_empty() {
            findings.push(Finding::new(
                "loudness",
                0.0,
                seconds(timeline.frames),
                format!(
                    "the mix is {lufs:.1} LUFS, too {how} next to other videos (between {QUIET_LUFS} and {LOUD_LUFS} is usual)"
                ),
                "bring it to a target: {\"op\":\"set_output\",\"fields\":{\"loudness\":-14}}",
            ));
        }
    }

    for edge in &edges {
        let (Some(before), Some(after)) = (tails.get(&edge.frame), heads.get(&edge.frame)) else {
            continue;
        };
        let ((rms_before, slope_before), (rms_after, slope_after)) =
            (measure(before), measure(after));
        let (own, other) = match (edge.starts, &edge.after) {
            (true, Some(_)) => (rms_after.max(rms_before), rms_after.min(rms_before)),
            (true, None) => (rms_after, rms_before),
            (false, _) => (rms_before, rms_after),
        };
        if own < EDGE_RMS {
            continue;
        }
        let step = match (before.len() >= 2, after.len() >= 2) {
            (true, true) => {
                let (l, r) = (before[before.len() - 2], before[before.len() - 1]);
                ((after[0] - l).abs() as f64).max((after[1] - r).abs() as f64)
            }
            _ => 0.0,
        };
        let slope = slope_before.max(slope_after);
        let change = db(own) - db(other);
        let abrupt = match edge.same_recording {
            true => step > 0.1 && step > 8.0 * slope,
            false => change >= 20.0 || (step > 0.05 && step > 4.0 * slope),
        };
        if !abrupt {
            continue;
        }
        let at = seconds(edge.frame);
        let (verb, field) = match edge.starts {
            true => ("starts", "fade_in"),
            false => ("stops", "fade_out"),
        };
        let hint = match &edge.picture_neighbour {
            // A fade would also dim the picture at a cut between two
            // pictures; a dissolve of two frames crosses both over.
            Some(neighbour) => {
                let incoming = match edge.starts {
                    true => &edge.id,
                    false => neighbour,
                };
                format!(
                    "cross the sound over with a 2-frame dissolve: {{\"op\":\"set\",\"clip\":\"{incoming}\",\"fields\":{{\"transition\":{{\"kind\":\"dissolve\",\"duration\":{}}}}}}} (or move the sound to an audio track and fade it over 0.03 s)",
                    number(2.0 / fps.as_f64())
                )
            }
            None => match &edge.after {
                Some(before) => format!(
                    "fade both: {{\"op\":\"set\",\"clip\":\"{before}\",\"fields\":{{\"fade_out\":0.03}}}} and {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"fade_in\":0.03}}}}, or a dissolve on {}",
                    edge.id, edge.id
                ),
                None => format!(
                    "fade it: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"{field}\":0.03}}}}",
                    edge.id
                ),
            },
        };
        let what = match edge.same_recording {
            true => format!("the cut jumps by {step:.2} in one sample within one recording"),
            false => format!(
                "{:.1} dBFS against {:.1} dBFS across the cut, a jump of {step:.2} in one sample",
                db(own),
                db(other)
            ),
        };
        let start = match edge.starts {
            true => at,
            false => ((at - 0.01) * 1000.0).round() / 1000.0,
        };
        findings.push(
            Finding::new(
                "abrupt_audio",
                start,
                start + 0.01,
                match &edge.after {
                    Some(before) => format!(
                        "the sound changes at the cut {before}|{} without a fade ({what}): it may click",
                        edge.id
                    ),
                    None => format!(
                        "clip {}'s sound {verb} without a fade ({what}): it may click",
                        edge.id
                    ),
                },
                hint,
            )
            .about(edge.clip.clone(), &edge.track),
        );
    }

    if per_track {
        let energy = mixer.track_energy();
        if options.wants("music_over_voice") {
            over_voice(timeline, frames, &energy, findings);
        }
        if options.wants("mono_side") {
            one_sided(timeline, frames, &energy, findings);
        }
    }
    Ok(loudness)
}

/// Level in dBFS of tracks over frames, from their energy.
fn level(energy: &BTreeMap<i64, Vec<TrackEnergy>>, track: usize, frames: Range<i64>) -> [f64; 2] {
    let (mut squares, mut samples) = ([0f64; 2], 0usize);
    for (_, each) in energy.range(frames) {
        if let Some(found) = each.get(track) {
            squares[0] += found.squares[0];
            squares[1] += found.squares[1];
            samples += found.samples;
        }
    }
    squares.map(|sum| 10.0 * (sum / samples.max(1) as f64).max(1e-12).log10())
}

fn both(levels: [f64; 2]) -> f64 {
    10.0 * ((10f64.powf(levels[0] / 10.0) + 10f64.powf(levels[1] / 10.0)) / 2.0).log10()
}

/// Other tracks nearly as loud as the voice while words are said.
fn over_voice(
    timeline: &Timeline,
    frames: &Range<i64>,
    energy: &BTreeMap<i64, Vec<TrackEnergy>>,
    findings: &mut Vec<Finding>,
) {
    let fps = timeline.fps;
    let frame_of = |seconds: f64| dukcut_core::Time::from_secs_f64(seconds).round_to_frame(fps);
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let (words, _) = spoken(timeline);
    // Stretches of speech by the project track that carries them.
    let mut speech: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
    for word in &words {
        let outer = word.via.first().unwrap_or(&word.clip);
        let Some(track) = timeline
            .tracks
            .iter()
            .position(|track| track.clips.iter().any(|clip| clip.id == *outer))
        else {
            continue;
        };
        let spans = speech.entry(track).or_default();
        match spans.last_mut() {
            Some(last) if word.start - last.1 <= 0.5 => last.1 = last.1.max(word.end),
            _ => spans.push((word.start, word.end)),
        }
    }
    for (&voice, spans) in &speech {
        for (other, track) in timeline.tracks.iter().enumerate() {
            if other == voice
                || track
                    .duck
                    .as_ref()
                    .is_some_and(|duck| duck.under.contains(&voice))
            {
                continue;
            }
            // Runs of speech with too little between voice and this track.
            let mut runs: Vec<(f64, f64, f64)> = Vec::new();
            for &(from, to) in spans.iter().filter(|(from, to)| to - from >= 1.0) {
                let range = frame_of(from).max(frames.start)..frame_of(to).min(frames.end);
                if range.end - range.start < fps.as_f64() as i64 {
                    continue;
                }
                let (voiced, under) = (
                    both(level(energy, voice, range.clone())),
                    both(level(energy, other, range.clone())),
                );
                if under < -50.0 || voiced - under >= VOICE_OVER_DB {
                    continue;
                }
                let (a, b) = (seconds(range.start), seconds(range.end));
                match runs.last_mut() {
                    Some(last) if a - last.1 <= 2.0 => {
                        last.1 = b;
                        last.2 = last.2.min(voiced - under);
                    }
                    _ => runs.push((a, b, voiced - under)),
                }
            }
            let voice_id = &timeline.tracks[voice].id;
            for (a, b, margin) in runs {
                let hint = match &track.duck {
                    Some(_) => format!(
                        "add {voice_id} to the duck.under of track {}, or lower its clips' gain_db by {:.0}",
                        track.id,
                        (VOICE_OVER_DB - margin).ceil()
                    ),
                    None => format!(
                        "duck it under the voice: {{\"op\":\"set_track\",\"track\":\"{}\",\"fields\":{{\"duck\":{{\"under\":[\"{voice_id}\"]}}}}}}, or lower its clips' gain_db by {:.0}",
                        track.id,
                        (VOICE_OVER_DB - margin).ceil()
                    ),
                };
                findings.push(
                    Finding::new(
                        "music_over_voice",
                        a,
                        b,
                        format!(
                            "track {} is only {margin:.1} dB under the speech on track {voice_id} (about {VOICE_OVER_DB:.0} dB keeps words clear)",
                            track.id
                        ),
                        hint,
                    )
                    .on_track(&track.id),
                );
            }
        }
    }
}

/// Clips that play sound on one side only.
fn one_sided(
    timeline: &Timeline,
    frames: &Range<i64>,
    energy: &BTreeMap<i64, Vec<TrackEnergy>>,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for (t, track) in timeline.tracks.iter().enumerate() {
        for (index, clip) in track.clips.iter().enumerate() {
            let Source::Media(media) = &clip.source else {
                continue;
            };
            if !media.audio
                || clip.audio.channels != Channels::Stereo
                || clip.audio.pan.values().iter().any(|&pan| pan != 0.0)
            {
                continue;
            }
            // Its own frames, without the transitions it shares.
            let start = clip.start_frame
                + clip
                    .transition
                    .as_ref()
                    .map_or(0, |entering| entering.after);
            let end = clip.end_frame
                - track
                    .clips
                    .get(index + 1)
                    .and_then(|next| next.transition.as_ref())
                    .map_or(0, |entering| entering.before);
            let range = start.max(frames.start)..end.min(frames.end);
            if range.end - range.start < 2 {
                continue;
            }
            let [left, right] = level(energy, t, range);
            let (loud, quiet) = (left.max(right), left.min(right));
            if loud < -50.0 || loud - quiet < MONO_SIDE_DB {
                continue;
            }
            let side = match left > right {
                true => "left",
                false => "right",
            };
            let other = match left > right {
                true => "right",
                false => "left",
            };
            let hint = match clip.audio.chain().is_empty() {
                true => format!(
                    "play that channel on both sides: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"audio\":{{\"channels\":\"{side}\"}}}}}}",
                    clip.id
                ),
                false => format!("set audio.channels of clip {} to \"{side}\"", clip.id),
            };
            findings.push(
                Finding::new(
                    "mono_side",
                    seconds(clip.start_frame),
                    seconds(clip.end_frame),
                    format!(
                        "clip {} has sound on its {side} channel only ({other} is {:.0} dB lower): it plays from one side",
                        clip.id,
                        loud - quiet
                    ),
                    hint,
                )
                .about(&clip.id, &track.id),
            );
        }
    }
}

/// Angles in radians that cover every turn `rotation` passes through:
/// its keys (and, where an ease overshoots, the values it passes on the
/// way), and steps of at most 5° between them.
fn turns(rotation: &Animated<f64>) -> Vec<f32> {
    let values = rotation.swept();
    let mut angles: Vec<f64> = values.first().copied().into_iter().collect();
    for pair in values.windows(2) {
        let steps = ((pair[1] - pair[0]).abs() / 5.0).ceil().clamp(1.0, 720.0) as usize;
        angles.extend((1..=steps).map(|n| pair[0] + (pair[1] - pair[0]) * n as f64 / steps as f64));
    }
    angles.into_iter().map(|a| a.to_radians() as f32).collect()
}
