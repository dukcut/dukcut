//! Visualizer clips: their settings, and the track or clip whose sound
//! they show.

use super::super::{Hears, Issue, Source, Track};
use super::{ClipAt, gradient_issues};
use crate::TrackKind;
use crate::project::{self, Layout, VisualizerKind};

/// What is wrong with a visualizer's own settings, on a timeline whose
/// sound has `sample_rate`.
pub(in crate::timeline) fn visualizer_issues(
    visualizer: &project::Visualizer,
    kind: TrackKind,
    at: ClipAt,
    sample_rate: u32,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut extra = Vec::new();
    let mut wrong = |field: &str, message: String, hint: Option<&str>| {
        let issue = at.issue("invalid_value", &format!("visualizer/{field}"), message);
        issues.push(match hint {
            None => issue,
            Some(hint) => issue.hint(hint),
        });
    };
    if kind != TrackKind::Video {
        extra.push(
            Issue::new(
                "missing_stream",
                format!("{}/visualizer", at.path),
                format!("clip {} is a visualizer on an audio track", at.id),
            )
            .hint("move it to a video track; it shows the sound of the audio tracks from there"),
        );
    }
    let level = visualizer.kind == VisualizerKind::Level;
    let waveform = visualizer.kind == VisualizerKind::Waveform;
    if !visualizer
        .size
        .iter()
        .all(|side| *side > 0.0 && *side <= 4.0)
    {
        wrong(
            "size",
            format!(
                "visualizer size is {:?}, each side must be above 0 and at most 4",
                visualizer.size
            ),
            None,
        );
    }
    match visualizer.count {
        Some(_) if level => wrong(
            "count",
            "a level is one value, it has no count".into(),
            Some(r#"use "kind": "bars" for several bars"#),
        ),
        Some(count) if !(1..=512).contains(&count) => wrong(
            "count",
            format!("visualizer count is {count}, must be between 1 and 512"),
            Some("32 bars or 64 waveform bars look good at most sizes"),
        ),
        _ => {}
    }
    if !(0.0..=0.9).contains(&visualizer.gap()) {
        wrong(
            "gap",
            format!(
                "visualizer gap is {}, must be between 0 and 0.9",
                visualizer.gap()
            ),
            None,
        );
    }
    if visualizer.kind == VisualizerKind::Bars {
        let nyquist = sample_rate as f64 / 2.0;
        if !(visualizer.low >= 20.0
            && visualizer.low < visualizer.high
            && visualizer.high <= nyquist)
        {
            wrong(
                "low",
                format!(
                    "visualizer low and high are {} and {} Hz, they must rise from 20 Hz up to {nyquist} Hz",
                    visualizer.low, visualizer.high
                ),
                Some("speech sits between 80 and 8000 Hz, music between 40 and 16000"),
            );
        }
    }
    if !(visualizer.floor_db >= -120.0 && visualizer.floor_db <= -6.0) {
        wrong(
            "floor_db",
            format!(
                "visualizer floor_db is {}, must be between -120 and -6",
                visualizer.floor_db
            ),
            Some("-60 shows quiet sounds, -40 only louder ones"),
        );
    }
    if !(-60.0..=60.0).contains(&visualizer.gain_db) {
        wrong(
            "gain_db",
            format!(
                "visualizer gain_db is {}, must be between -60 and 60",
                visualizer.gain_db
            ),
            None,
        );
    }
    for (field, seconds) in [
        ("attack", visualizer.attack),
        ("release", visualizer.release),
    ] {
        if !(0.0..=2.0).contains(&seconds) {
            wrong(
                field,
                format!("visualizer {field} is {seconds}, must be between 0 and 2 seconds"),
                None,
            );
        }
    }
    match visualizer.seconds {
        Some(_) if !waveform => wrong(
            "seconds",
            "seconds applies only to a waveform".into(),
            Some(r#"set "kind": "waveform""#),
        ),
        Some(seconds) if !(seconds > 0.0 && seconds <= 60.0) => wrong(
            "seconds",
            format!("visualizer seconds is {seconds}, must be above 0 and at most 60"),
            None,
        ),
        _ => {}
    }
    let whole = waveform && visualizer.seconds.is_none();
    if !whole && (visualizer.played_color.is_some() || visualizer.unplayed_opacity != 0.4) {
        wrong(
            "played_color",
            "played_color and unplayed_opacity apply only to a waveform of the whole clip".into(),
            Some(r#"set "kind": "waveform" and leave out "seconds""#),
        );
    }
    if !(0.0..=1.0).contains(&visualizer.unplayed_opacity) {
        wrong(
            "unplayed_opacity",
            format!(
                "visualizer unplayed_opacity is {}, must be between 0 and 1",
                visualizer.unplayed_opacity
            ),
            None,
        );
    }
    match visualizer.inner {
        Some(_) if visualizer.layout() != Layout::Radial => wrong(
            "inner",
            "inner applies only to a radial layout".into(),
            Some(r#"set "layout": "radial""#),
        ),
        Some(inner) if !(0.0..1.0).contains(&inner) => wrong(
            "inner",
            format!("visualizer inner is {inner}, must be from 0 to below 1"),
            None,
        ),
        _ => {}
    }
    if let Some(listen) = &visualizer.source
        && listen.track.is_some() == listen.clip.is_some()
    {
        wrong(
            "source",
            "a visualizer's source names exactly one of track and clip".into(),
            Some(
                r#"{"track": "voice"} or {"clip": "interview"}; leave source out for the whole mix"#,
            ),
        );
    }
    let animation = visualizer.color.problem();
    if let Some(problem) = animation {
        wrong("color", format!("visualizer color {problem}"), None);
    }
    if let Some(gradient) = &visualizer.gradient {
        if visualizer.has_color() {
            extra.push(
                at.issue(
                    "color_and_gradient",
                    "visualizer/gradient",
                    "a visualizer has a color or a gradient, not both",
                )
                .hint("remove visualizer.color, or put the color in the gradient's stops"),
            );
        }
        extra.extend(gradient_issues(
            gradient,
            &format!("{}/visualizer/gradient", at.path),
            &format!("clip {}", at.id),
            false,
        ));
    }
    issues.extend(extra);
    issues
}

/// Links each visualizer among `tracks` (those of the project or of one
/// composition, at JSON pointer `prefix`) to the track or clip whose sound
/// it shows in `resolved`. Returns what is wrong with them.
pub(in crate::timeline) fn link_visualizers(
    tracks: &[project::Track],
    resolved: &mut [Track],
    prefix: &str,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (t, track) in tracks.iter().enumerate() {
        for (c, clip) in track.clips.iter().enumerate() {
            let Some(listen) = clip
                .visualizer
                .as_ref()
                .and_then(|visualizer| visualizer.source.as_ref())
            else {
                continue;
            };
            let path = format!("{prefix}/tracks/{t}/clips/{c}/visualizer/source");
            let hears = if let Some(id) = &listen.track {
                match tracks.iter().position(|other| &other.id == id) {
                    Some(index) => Hears::Track(index),
                    None => {
                        let known: Vec<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
                        issues.push(
                            Issue::new(
                                "unknown_track",
                                format!("{path}/track"),
                                format!(
                                    "clip {}: visualizer source names no track {id:?}",
                                    clip.id
                                ),
                            )
                            .hint(format!(
                                "a track of the same timeline: {}",
                                known.join(", ")
                            )),
                        );
                        continue;
                    }
                }
            } else if let Some(id) = &listen.clip {
                let found = resolved.iter().enumerate().find_map(|(index, track)| {
                    let at = track.clips.iter().position(|other| &other.id == id)?;
                    Some((index, at))
                });
                match found {
                    Some((index, at)) => Hears::Clip(index, at),
                    // A clip of this timeline that failed to resolve has
                    // its own issues.
                    None if tracks.iter().any(|t| t.clips.iter().any(|o| &o.id == id)) => {
                        continue;
                    }
                    None => {
                        issues.push(
                            Issue::new(
                                "unknown_clip",
                                format!("{path}/clip"),
                                format!("clip {}: visualizer source names no clip {id:?}", clip.id),
                            )
                            .hint("a clip of the same timeline (the project's, or the composition it is in) that plays sound"),
                        );
                        continue;
                    }
                }
            } else {
                // Reported by `visualizer_issues`.
                continue;
            };
            for shown in resolved[t].clips.iter_mut().filter(|c| c.id == clip.id) {
                if let Source::Visualizer(visualizer) = &mut shown.source {
                    visualizer.hears = hears;
                }
            }
        }
    }
    issues
}
