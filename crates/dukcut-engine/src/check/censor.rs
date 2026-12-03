//! `weak_censor`: a region an adjustment clip pixelates or blurs too
//! lightly to hide what is in it, or lets show through as it fades.

use dukcut_core::project::CheckRule;
use dukcut_core::{Clip, Timeline};

use super::scope::Scope;
use super::{Finding, number};

/// Fewer blocks than this across the region's shorter side hide a face;
/// more leave it recognizable.
pub(crate) const MOSAIC_BLOCKS: f64 = 10.0;

/// A blur radius smaller than the region's shorter side over this leaves
/// its shapes readable.
pub(crate) const BLUR_SPAN: f64 = 6.0;

/// The adjustment clips of `scope` that pixelate or blur inside a mask
/// (not an inverted one) and do it too lightly to hide anything, or fade.
/// A blur counts only over a region no more than half the canvas each way:
/// a larger one is a look, such as a softened background.
pub(super) fn weak_censor(timeline: &Timeline, scope: &Scope, findings: &mut Vec<Finding>) {
    let canvas = (scope.timeline.width as f64, scope.timeline.height as f64);
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &scope.timeline.tracks {
        for clip in &track.clips {
            let Some(problems) = problems(clip, canvas) else {
                continue;
            };
            let shown = clip.shown();
            let (start, end) = (shown.start + scope.offset, shown.end + scope.offset);
            let inside = start < scope.within.end && end > scope.within.start;
            for (what, hint) in problems.into_iter().filter(|_| inside) {
                findings.push(
                    Finding::new(
                        CheckRule::WeakCensor,
                        seconds(start.max(scope.within.start)),
                        seconds(end.min(scope.within.end)),
                        format!("adjustment clip {} {what}", clip.id),
                        hint,
                    )
                    .about(format!("{}{}", scope.prefix, clip.id), &track.id),
                );
            }
        }
    }
}

/// What makes `clip` hide its region badly on a canvas of `(width,
/// height)`, as messages and hints; `None` when it hides nothing.
fn problems(clip: &Clip, (width, height): (f64, f64)) -> Option<Vec<(String, String)>> {
    let mask = clip.mask.as_ref().filter(|mask| !mask.invert)?;
    if !clip.is_adjustment() {
        return None;
    }
    let on = |values: Vec<f64>| -> Option<f64> {
        let values: Vec<f64> = values.into_iter().filter(|v| *v > 0.0).collect();
        (!values.is_empty()).then(|| values.into_iter().fold(f64::INFINITY, f64::min))
    };
    let (mosaic, blur) = (
        on(clip.effects.pixelate.values()),
        on(clip.effects.blur.values()),
    );
    // A region of no size, as one that grows from nothing starts, hides
    // nothing to judge.
    let sizes: Vec<[f64; 2]> = (mask.size.values().into_iter())
        .filter(|[w, h]| *w > 0.0 && *h > 0.0)
        .collect();
    if sizes.is_empty() {
        return None;
    }
    // The region's shorter side at its smallest, in canvas heights.
    let side = sizes
        .iter()
        .map(|[w, h]| (w * width / height).min(*h))
        .fold(f64::INFINITY, f64::min);
    let small = sizes.iter().all(|[w, h]| *w <= 0.5 && *h <= 0.5);
    let mut found = Vec::new();
    match (mosaic, blur) {
        (Some(block), _) if block < side / MOSAIC_BLOCKS => found.push((
            format!(
                "pixelates its region with blocks of {} of the canvas height: {:.0} across its shorter side leave what is in it recognizable",
                number(block),
                side / block
            ),
            format!(
                "set effects.pixelate to at least {} (fewer than {MOSAIC_BLOCKS} blocks across), or cover the region with a shape; ignore with check.ignore \"weak_censor:{}\" if it hides nothing",
                number((side / MOSAIC_BLOCKS * 1000.0).ceil() / 1000.0),
                clip.id
            ),
        )),
        (None, Some(radius)) if small && radius < side / BLUR_SPAN => found.push((
            format!(
                "blurs its region by {} of the canvas height, too little to hide what is in it",
                number(radius)
            ),
            format!(
                "set effects.blur to at least {}, or better pixelate it (effects.pixelate {}) or cover it with a shape; ignore with check.ignore \"weak_censor:{}\" if it hides nothing",
                number((side / BLUR_SPAN * 1000.0).ceil() / 1000.0),
                number((side / 8.0 * 1000.0).ceil() / 1000.0),
                clip.id
            ),
        )),
        (None, None) => return None,
        _ => {}
    }
    let fades = clip.fade_in > 0
        || clip.fade_out > 0
        || clip.transition.is_some()
        || clip.opacity.values().iter().any(|v| *v < 1.0);
    let hides = mosaic.is_some() || small;
    if fades && hides {
        found.push((
            "fades or is partly transparent, which lets what it hides show through".into(),
            "keep its opacity at 1, with no fade_in, fade_out or transition; to end it, cut it"
                .into(),
        ));
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(fields: &str) -> Clip {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 1920, "height": 1080, "fps": 30}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [
                  {{"id": "s", "shape": {{"size": [1, 1]}}, "start": 0, "duration": 2}}]}},
                  {{"id": "c", "kind": "video", "clips": [
                  {{"id": "hide", "adjustment": {{}}, "start": 0, "duration": 2{fields}}}]}}]}}"#
        );
        let project: dukcut_core::Project = serde_json::from_str(&json).unwrap();
        let mut probe = |_: &std::path::Path| unreachable!();
        let timeline =
            dukcut_core::resolve(&project, std::path::Path::new("."), &mut probe).unwrap();
        timeline.tracks[1].clips[0].clone()
    }

    fn codes(fields: &str) -> usize {
        problems(&clip(fields), (1920.0, 1080.0)).map_or(0, |found| found.len())
    }

    #[test]
    fn light_censors_and_fades_are_found() {
        // A face 0.3 of the canvas high: blocks of 0.03 make 10 across.
        let region = r#", "mask": {"size": [0.2, 0.3]}"#;
        assert_eq!(
            codes(&format!(r#"{region}, "effects": {{"pixelate": 0.04}}"#)),
            0
        );
        assert_eq!(
            codes(&format!(r#"{region}, "effects": {{"pixelate": 0.02}}"#)),
            1
        );
        assert_eq!(
            codes(&format!(r#"{region}, "effects": {{"blur": 0.01}}"#)),
            1
        );
        assert_eq!(
            codes(&format!(r#"{region}, "effects": {{"blur": 0.06}}"#)),
            0
        );
        let faded = format!(r#"{region}, "effects": {{"pixelate": 0.04}}, "opacity": 0.8"#);
        assert_eq!(codes(&faded), 1);
        // A light blur over a large region is a look, and an inverted
        // region a spotlight.
        assert_eq!(
            codes(r#", "mask": {"size": [0.9, 0.3]}, "effects": {"blur": 0.01}"#),
            0
        );
        let inverted =
            r#", "mask": {"size": [0.2, 0.3], "invert": true}, "effects": {"pixelate": 0.01}"#;
        assert_eq!(codes(inverted), 0);
    }
}
