//! Whether text can be read: large enough, and seen long enough.

use dukcut_core::project::{Animated, CheckRule, Text};
use dukcut_core::{Source, Timeline};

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
    for shown in texts {
        let (clip, track) = (shown.clip, shown.track);
        let Source::Text { text, .. } = &clip.source else {
            continue;
        };
        let path = shown.path();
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
    let characters = text.shown().chars().filter(|c| !c.is_whitespace()).count();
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
