//! A linter for timelines: problems an agent would otherwise have to watch
//! the video or listen to it to notice.
//!
//! Most rules read the timeline alone. `black` and `low_contrast_text` look
//! at small pictures of sampled frames, drawn on every core, what each
//! frame showed kept between checks by what the frame shows (`memo`);
//! the sound rules measure the mix a render makes, mixed once from start to
//! end, with each track's level kept on the way.

mod censor;
mod delivery;
mod edges;
mod levels;
mod limits;
mod memo;
mod picture;
mod placement;
mod rhythm;
mod scope;
mod sound;
mod sources;
mod structure;
mod text;

use std::ops::Range;
use std::path::PathBuf;

use anyhow::Result;
use dukcut_core::project::CheckRule;
use dukcut_core::{Issue, Timeline};
use schemars::JsonSchema;
use serde::Serialize;

use crate::compose::Mixer;
use crate::preset::Preset;
use memo::Memo;
pub use memo::folder as cache_folder;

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
        rule: CheckRule,
        start: f64,
        end: f64,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Finding {
            code: rule.code(),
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
        let Ok((rule, id)) = dukcut_core::project::check_ignore_entry(entry) else {
            return false;
        };
        rule.code() == self.code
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
    /// Only these rules, when given.
    pub only: Option<Vec<CheckRule>>,
    /// Not these rules.
    pub skip: Vec<CheckRule>,
    /// Where what was measured on the pictures is kept between checks
    /// (see [`cache_folder`]), so a later check only draws the frames
    /// that changed. Nothing is kept when `None`.
    pub cache: Option<PathBuf>,
    /// Where the video goes (`--for`): its limits are checked, and its
    /// loudness target is heard where the project sets none.
    pub preset: Option<&'static Preset>,
    /// Problems with the definitions of the project's variants, found
    /// beforehand (see [`crate::resolve_variant`]), each reported as an
    /// `invalid_variant` finding.
    pub variants: Vec<Issue>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions {
            frames: None,
            pictures: true,
            audio: true,
            only: None,
            skip: Vec::new(),
            cache: None,
            preset: None,
            variants: Vec::new(),
        }
    }
}

impl CheckOptions {
    fn wants(&self, rule: CheckRule) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains(&rule)) && !self.skip.contains(&rule)
    }

    fn wants_any(&self, rules: &[CheckRule]) -> bool {
        rules.iter().any(|&rule| self.wants(rule))
    }

    /// Whether findings with `code` are reported.
    fn wants_code(&self, code: &str) -> bool {
        CheckRule::parse(code).is_some_and(|rule| self.wants(rule))
    }
}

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
///
/// The rules run in a fixed order: findings that start together are
/// listed in it.
pub fn inspect(timeline: &Timeline, options: &CheckOptions) -> Result<Report> {
    let targeted;
    let timeline = match options.preset {
        Some(preset) if timeline.loudness.is_none() => {
            let mut changed = timeline.clone();
            preset.apply(&mut changed);
            targeted = changed;
            &targeted
        }
        _ => timeline,
    };
    let frames = options.frames.clone().unwrap_or(0..timeline.frames);
    let whole = frames == (0..timeline.frames);
    let mut findings = Vec::new();

    let no_picture = structure::no_picture(timeline, &frames);
    structure::gaps(timeline, &no_picture, &mut findings);
    structure::nothing_beneath(timeline, &frames, &mut findings);
    structure::empty_mattes(timeline, &frames, &mut findings);
    sound::stretched_audio(timeline, &frames, &mut findings);
    sound::cut_tails(timeline, &frames, &mut findings);
    sound::silent_visualizers(timeline, &frames, &mut findings)?;
    if options.wants_any(&[CheckRule::UnnamedChannels, CheckRule::UnchosenStream]) {
        sources::unpicked_sound(timeline, &frames, &mut findings);
    }

    // Text is laid out for the real canvas to see where its edges fall.
    let mut texts = Vec::new();
    scope::placed(timeline, 0, frames.clone(), "", &mut texts);
    let readable = placement::text_edges(timeline, &texts, options, &mut findings)?;
    text::readability(timeline, &texts, options, &mut findings);
    if options.wants(CheckRule::Upscaled) {
        placement::enlarged(
            timeline,
            0,
            frames.clone(),
            "",
            placement::Grown::NONE,
            &mut findings,
        );
    }
    if options.wants(CheckRule::IgnoredRotation) {
        placement::ignored_rotation(timeline, frames.clone(), &mut findings);
    }
    if options.wants(CheckRule::VariableFrameRate) {
        placement::variable_frame_rate(timeline, frames.clone(), &mut findings);
    }
    if options.wants(CheckRule::UndecodableAlpha) {
        placement::undecodable_alpha(timeline, frames.clone(), &mut findings);
    }

    for scope in &scope::scopes(timeline, frames.clone()) {
        structure::structure(timeline, scope, options, &no_picture, &mut findings);
        if options.wants(CheckRule::WeakCensor) {
            censor::weak_censor(timeline, scope, &mut findings);
        }
        if options.wants(CheckRule::AudioCutMidWord) {
            rhythm::mid_word(timeline, scope, &mut findings);
        }
    }

    if whole {
        structure::hygiene(timeline, options, &mut findings);
        delivery::variants(&options.variants, &mut findings);
    }
    if let Some(preset) = options.preset {
        delivery::limits(timeline, preset, &mut findings);
        if whole {
            delivery::chapters(timeline, preset, &mut findings);
        }
    }
    if options.wants(CheckRule::OffbeatCut) {
        rhythm::offbeat(timeline, &frames, &mut findings);
    }

    let mut memo = Memo::open(options.cache.as_deref());
    if options.pictures && options.wants_any(&[CheckRule::Black, CheckRule::LowContrastText]) {
        picture::look(
            timeline,
            options,
            &frames,
            &no_picture,
            &readable,
            &mut memo,
            &mut findings,
        )?;
    }

    let mut audio = None;
    if options.audio && Mixer::has_audio(timeline) {
        audio = Some(sound::listen(
            timeline,
            options,
            &frames,
            whole,
            &mut memo,
            &mut findings,
        )?);
    }
    memo.save();

    Ok(report(timeline, options, findings, audio))
}

/// The findings asked for and not ignored, earliest first.
fn report(
    timeline: &Timeline,
    options: &CheckOptions,
    mut findings: Vec<Finding>,
    audio: Option<Loudness>,
) -> Report {
    findings.retain(|finding| options.wants_code(finding.code));
    let before = findings.len();
    findings.retain(|finding| {
        !timeline
            .check_ignore
            .iter()
            .any(|entry| finding.ignored_by(entry))
    });
    let ignored = before - findings.len();
    findings.sort_by(|a, b| a.start.total_cmp(&b.start));
    Report {
        findings,
        audio,
        ignored,
    }
}

/// A number as JSON writes it, to the millisecond.
fn number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    match rounded == 0.0 {
        true => "0".into(),
        false => format!("{rounded}"),
    }
}
