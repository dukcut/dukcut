//! Rules about where the video goes: the limits of the platform `--for`
//! names, and variants that cannot be made.

use dukcut_core::project::CheckRule;
use dukcut_core::{Issue, Timeline};

use super::{Finding, number};
use crate::preset::Preset;

/// What a variant to add for `preset`'s aspect looks like, for hints.
fn variant_hint(preset: &Preset, [w, h]: [u32; 2]) -> String {
    let (width, height) = match w < h {
        true => (1080, 1080 * h / w),
        false => (1920, 1920 * h / w),
    };
    let name = match w < h {
        true => "vertical",
        false => "wide",
    };
    format!(
        "add a variant at {w}:{h} and render it: \"variants\": {{\"{name}\": {{\"width\": {width}, \"height\": {height}}}}}, then `dukcut render --variant {name} --for {}`",
        preset.name
    )
}

/// Where `timeline` goes beyond what `preset`'s platform takes.
pub(super) fn limits(timeline: &Timeline, preset: &Preset, findings: &mut Vec<Finding>) {
    let seconds = timeline.duration().as_secs_f64();
    let (width, height) = (timeline.width, timeline.height);
    let name = preset.name;
    if let Some([w, h]) = preset.aspect {
        // Off by more than a pixel or so of rounding.
        let off = (width as f64 / height as f64) / (w as f64 / h as f64);
        if (off - 1.0).abs() > 0.01 {
            let how = match off > 1.0 {
                true => "with bars above and below",
                false => "with bars at the sides",
            };
            findings.push(Finding::new(
                CheckRule::PresetAspect,
                0.0,
                seconds,
                format!("the video is {width}x{height}; {name} shows {w}:{h}, so it is shown {how} or cropped"),
                variant_hint(preset, [w, h]),
            ));
        }
    }
    if let Some(longest) = preset.max_duration
        && seconds > longest + 1e-6
    {
        findings.push(Finding::new(
            CheckRule::PresetDuration,
            longest,
            seconds,
            format!(
                "the video is {}s long; {name} takes at most {}s",
                number(seconds),
                number(longest)
            ),
            format!(
                "cut it to {}s, or render the part that fits with --range 0:{}",
                number(longest),
                number(longest)
            ),
        ));
    }
    if let Some(most) = preset.max_fps
        && timeline.fps.as_f64() > most + 1e-6
    {
        findings.push(Finding::new(
            CheckRule::PresetFps,
            0.0,
            seconds,
            format!(
                "the video has {} fps; {name} plays at most {most}",
                timeline.fps
            ),
            format!("set output.fps to {most} or less, or give a variant \"fps\""),
        ));
    }
    if let Some([w, h]) = preset.max_size {
        let (long, short) = (width.max(height), width.min(height));
        if long > w.max(h) || short > w.min(h) {
            findings.push(
                Finding::new(
                    CheckRule::PresetSize,
                    0.0,
                    seconds,
                    format!("the video is {width}x{height}; {name} keeps at most {w}x{h} and scales the rest down"),
                    format!("render it at {w}x{h} or less (a variant can), so you choose how it is scaled"),
                )
                .info(),
            );
        }
    }
}

/// What YouTube asks of chapters before it shows them: at least this
/// many, each at least this many seconds long.
const YOUTUBE_CHAPTERS: usize = 3;
const YOUTUBE_CHAPTER_SECONDS: f64 = 10.0;

/// For YouTube, chapters it would not show: it takes a file's (or a
/// description's) chapters only when there are at least three and each
/// lasts ten seconds or more.
pub(super) fn chapters(timeline: &Timeline, preset: &Preset, findings: &mut Vec<Finding>) {
    if preset.name != "youtube" {
        return;
    }
    let chapters = dukcut_core::marker::chapters(timeline, &(0..timeline.frames));
    if chapters.is_empty() {
        return;
    }
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    if chapters.len() < YOUTUBE_CHAPTERS {
        findings.push(Finding::new(
            CheckRule::PresetChapters,
            0.0,
            timeline.duration().as_secs_f64(),
            format!(
                "{} chapters; YouTube shows chapters only when there are at least {YOUTUBE_CHAPTERS}",
                chapters.len()
            ),
            "give more markers a \"chapter\" title (the first chapter, \"Intro\", is added at 0 when no marked one starts there)",
        ));
    }
    for chapter in &chapters {
        let (start, end) = (seconds(chapter.start), seconds(chapter.end));
        if end - start < YOUTUBE_CHAPTER_SECONDS - 1e-6 {
            let which = match &chapter.marker {
                Some(id) => format!("marker {id}"),
                None => "the opening chapter".into(),
            };
            findings.push(Finding::new(
                CheckRule::PresetChapters,
                start,
                end,
                format!(
                    "chapter {:?} ({which}) lasts {}s; YouTube wants each chapter to last at least {}s",
                    chapter.title,
                    number(end - start),
                    number(YOUTUBE_CHAPTER_SECONDS)
                ),
                match &chapter.marker {
                    Some(id) => format!("move marker {id} or the next chapter's marker so it lasts 10s, or remove its chapter title with set_marker"),
                    None => "put the first chapter's marker at 0, or 10s or more into the video".into(),
                },
            ));
        }
    }
}

/// The problems of the project's variants, as findings.
pub(super) fn variants(issues: &[Issue], findings: &mut Vec<Finding>) {
    for issue in issues {
        let hint = issue
            .hint
            .clone()
            .unwrap_or_else(|| format!("fix {} in the project file", issue.path));
        findings.push(Finding::new(
            CheckRule::InvalidVariant,
            0.0,
            0.0,
            format!("{}  {} ({})", issue.path, issue.message, issue.code),
            hint,
        ));
    }
}
