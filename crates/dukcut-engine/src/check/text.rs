//! Whether text can be read: large enough, and seen long enough.

use dukcut_core::project::{Animated, CheckRule, Text};
use dukcut_core::{Font, Source, Timeline};

use super::limits::{READ_BASE, READ_CHARS_PER_SECOND, SMALL_TEXT};
use super::scope::Shown;
use super::{CheckOptions, Finding, number};

/// Text too small to read on a phone, or gone before it can be read.
pub(super) fn readability(
    timeline: &Timeline,
    texts: &[Shown],
    options: &CheckOptions,
    findings: &mut Vec<Finding>,
) {
    let mut fonts_seen = std::collections::HashSet::new();
    for shown in texts {
        let (clip, track) = (shown.clip, shown.track);
        let Source::Text { text, font } = &clip.source else {
            continue;
        };
        let path = shown.path();
        if let Some(Font::Named { query, dirs, .. }) = font
            && options.wants_any(&[CheckRule::FontNotFound, CheckRule::FontSubstituted])
            && fonts_seen.insert(format!("{path} name"))
            && let Some(finding) = named(timeline, shown, query, dirs, options)
        {
            findings.push(finding.about(&path, &track.id));
        }
        if options.wants_any(&[CheckRule::FontFallback, CheckRule::MissingGlyph])
            && fonts_seen.insert(path.clone())
        {
            fonts(
                timeline,
                shown,
                text,
                font.as_ref().and_then(dukcut_core::Font::face),
                options,
                findings,
            );
        }
        if options.wants(CheckRule::TextTooSmall)
            && let Some(finding) = too_small(timeline, shown, text)
        {
            findings.push(finding.about(&path, &track.id));
        }
        // Captions whose words carry times follow the voice, which sets
        // their pace.
        if options.wants(CheckRule::TextTooBrief)
            && !text.is_timed()
            && let Some(finding) = too_brief(timeline, shown, text)
        {
            findings.push(finding.about(&path, &track.id));
        }
    }
}

/// A font named by family that no font has (`font_not_found`), or whose
/// weight, slope or stretch is not there and a neighbour is drawn
/// (`font_substituted`).
fn named(
    timeline: &Timeline,
    shown: &Shown,
    query: &str,
    dirs: &[std::path::PathBuf],
    options: &CheckOptions,
) -> Option<Finding> {
    use dukcut_render::family::{self, Lookup};
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let (start, end) = (seconds(shown.frames.start), seconds(shown.frames.end));
    let id = &shown.clip.id;
    match family::find(query, dirs) {
        Lookup::NotFound { similar } if options.wants(CheckRule::FontNotFound) => {
            let default = dukcut_render::text::default_font_name()
                .unwrap_or_else(|| "none is installed".to_string());
            let close = match similar.is_empty() {
                true => String::new(),
                false => format!("; close names: {}", similar.join(", ")),
            };
            Some(Finding::new(
                CheckRule::FontNotFound,
                start,
                end,
                format!(
                    "text {id}: no font named \"{query}\" among the project's fonts or the installed ones, so it is drawn with the default font ({default}){close}"
                ),
                "fix the name (`dukcut fonts` lists them), or put the font's files in a fonts folder beside the project file",
            ))
        }
        Lookup::Found(found)
            if options.wants(CheckRule::FontSubstituted) && !found.missing.is_empty() =>
        {
            let face = &found.face;
            let variable = match face.variable {
                true => {
                    " It is a variable font: only its default instance is drawn, its axes are not set."
                }
                false => "",
            };
            Some(Finding::new(
                CheckRule::FontSubstituted,
                start,
                end,
                format!(
                    "text {id}: font \"{query}\" has no {}, so {} {} ({}) is drawn.{variable}",
                    found.missing.join(" or "),
                    face.family,
                    face.style,
                    face.path.display(),
                ),
                "name a weight and style the family has (`dukcut fonts \"FAMILY\"` lists them), or add the font file that has it to the project's fonts folder",
            ))
        }
        _ => None,
    }
}

/// Characters the text's font lacks: drawn from another installed font
/// (`font_fallback`), or by none (`missing_glyph`).
fn fonts(
    timeline: &Timeline,
    shown: &Shown,
    text: &Text,
    font: Option<(&std::path::Path, u32)>,
    options: &CheckOptions,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let (start, end) = (seconds(shown.frames.start), seconds(shown.frames.end));
    // A font that cannot be read is reported when the project is loaded.
    let Ok(coverage) = dukcut_render::text::coverage(&text.shown(), font) else {
        return;
    };
    let path = shown.path();
    if options.wants(CheckRule::FontFallback) && !coverage.fallbacks.is_empty() {
        let used: Vec<String> = coverage
            .fallbacks
            .iter()
            .map(|(name, chars)| format!("\"{chars}\" with {name}"))
            .collect();
        findings.push(
            Finding::new(
                CheckRule::FontFallback,
                start,
                end,
                format!(
                    "text {} draws {}, which its font {} lacks; how they look depends on the fonts installed where it is rendered",
                    shown.clip.id,
                    used.join(", "),
                    coverage.font
                ),
                "set text.font to a font file that has these characters, kept with the project, for the same picture everywhere",
            )
            .info()
            .about(&path, &shown.track.id),
        );
    }
    if options.wants(CheckRule::MissingGlyph) && !coverage.missing.is_empty() {
        let codes: Vec<String> = coverage
            .missing
            .chars()
            .map(|c| format!("U+{:04X}", c as u32))
            .collect();
        findings.push(
            Finding::new(
                CheckRule::MissingGlyph,
                start,
                end,
                format!(
                    "text {} has characters no installed font can draw, shown as empty boxes: \"{}\" ({})",
                    shown.clip.id,
                    coverage.missing,
                    codes.join(" ")
                ),
                "set text.font to a font file that has them, or install one, or remove them from the text",
            )
            .about(&path, &shown.track.id),
        );
    }
}

fn too_small(timeline: &Timeline, shown: &Shown, text: &Text) -> Option<Finding> {
    let fps = timeline.fps;
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    let clip = shown.clip;
    // The size it has for most of the time it is seen: a pop-in from
    // nothing is not small text.
    let scale = typical(&clip.scale, clip.local_seconds(clip.end_frame, fps));
    let height = text.size * scale;
    (height < SMALL_TEXT).then(|| Finding::new(
        CheckRule::TextTooSmall,
        seconds(shown.frames.start),
        seconds(shown.frames.end),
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
    ))
}

fn too_brief(timeline: &Timeline, shown: &Shown, text: &Text) -> Option<Finding> {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let clip = shown.clip;
    // A number is read as it ends.
    let last = clip.local_seconds(clip.end_frame - 1, timeline.fps);
    let characters = text
        .shown_at(last)
        .chars()
        .filter(|c| !c.is_whitespace())
        .count();
    let needed = READ_BASE + characters as f64 / READ_CHARS_PER_SECOND;
    let lasts = seconds(clip.end_frame) - seconds(clip.start_frame);
    if characters == 0 || lasts + 1e-6 >= needed {
        return None;
    }
    Some(Finding::new(
        CheckRule::TextTooBrief,
        seconds(shown.frames.start),
        seconds(shown.frames.end),
        format!(
            "text {} shows {characters} characters for {lasts:.2}s; reading them takes about {needed:.2}s",
            clip.id
        ),
        format!(
            "lengthen it: {{\"op\":\"trim\",\"clip\":\"{}\",\"tail\":{}}} (if nothing follows it on its track), or shorten the text",
            clip.id,
            number(-(needed - lasts))
        ),
    ))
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
