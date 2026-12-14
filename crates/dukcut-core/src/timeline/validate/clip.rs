//! Checks of one clip's own settings, whatever it plays.

use super::{ClipAt, look_hint, look_range};
use crate::project::{
    self, Animated, Blend, BlendMode, ChromaKey, Frames, LumaKey, MaskKind, shake_range,
};
use crate::timeline::{Clip, Issue};
use crate::{FrameRate, MediaInfo};

/// Problems with when a clip starts, where in its source, and how long.
pub(in crate::timeline) fn time_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (name, value, min) in [
        ("start", clip.start, 0.0),
        ("in", clip.source_in, 0.0),
        ("duration", clip.duration, f64::MIN_POSITIVE),
    ] {
        if !value.is_finite() || value < min {
            let bound = if min > 0.0 {
                "greater than 0"
            } else {
                "0 or greater"
            };
            issues.push(at.issue(
                "invalid_time",
                name,
                format!("{name} is {value}, must be {bound}"),
            ));
        }
    }
    issues
}

/// The problem with the clip's animated value `name`, if any: `problem`
/// with its keyframes, or a value outside `range`.
fn animated_issue(
    at: ClipAt,
    name: &str,
    problem: Option<&'static str>,
    in_range: bool,
    range: &str,
) -> Option<Issue> {
    // `grade/hue` reads as `grade hue`.
    let label = name.replace('/', " ");
    if let Some(problem) = problem {
        Some(
            at.issue("invalid_animation", name, format!("{label} {problem}"))
                .hint(r#"use a number, or keyframes like [{"t": 0, "v": 0}, {"t": 1, "v": 1}]"#),
        )
    } else if !in_range {
        Some(at.issue("invalid_value", name, format!("{label} must be {range}")))
    } else {
        None
    }
}

/// Whether every one of `values` is finite and `ok`.
fn all(values: Vec<f64>, ok: fn(f64) -> bool) -> bool {
    values
        .into_iter()
        .all(|value| value.is_finite() && ok(value))
}

/// Problems with the clip's animated numbers and colors, its grade and
/// effects and its chroma key's settings among them.
pub(in crate::timeline) fn animation_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut animated = |name: &str, problem: Option<&'static str>, in_range: bool, range: &str| {
        issues.extend(animated_issue(at, name, problem, in_range, range));
    };
    animated(
        "opacity",
        clip.opacity.problem(),
        all(clip.opacity.values(), |v| (0.0..=1.0).contains(&v)),
        "between 0 and 1",
    );
    let scale_ok = clip
        .scale
        .values()
        .iter()
        .all(|s| s.xy().iter().all(|v| v.is_finite() && *v != 0.0));
    animated("scale", clip.scale.problem(), scale_ok, "non-zero");
    animated(
        "gain_db",
        clip.gain_db.problem(),
        all(clip.gain_db.values(), |_| true),
        "finite",
    );
    animated(
        "audio/pan",
        clip.audio.pan.problem(),
        all(clip.audio.pan.values(), |v| (-1.0..=1.0).contains(&v)),
        "between -1 (left) and 1 (right)",
    );
    animated(
        "rotation",
        clip.rotation.problem(),
        all(clip.rotation.values(), |_| true),
        "finite",
    );
    if let Some(plane) = &clip.plane {
        let camera = &plane.camera;
        if let Some((field, msg)) = camera.motion_problem() {
            animated(&format!("plane/camera/{field}"), Some(msg), false, "valid");
        }
        for (field, value) in [
            ("plane/depth", &plane.depth),
            ("plane/camera/depth", &camera.depth),
        ] {
            animated(
                field,
                value.problem(),
                all(value.values(), |_| true),
                "finite",
            );
        }
        for (field, value) in [
            ("plane/tilt", &plane.tilt),
            ("plane/camera/tilt", &camera.tilt),
            ("plane/camera/position", &camera.position),
        ] {
            animated(
                field,
                value.problem(),
                value.values().iter().flatten().all(|n| n.is_finite()),
                "finite",
            );
        }
        animated(
            "plane/camera/fov",
            camera.fov.problem(),
            all(camera.fov.values(), |n| (1.0..=179.0).contains(&n)),
            "1 to 179 degrees",
        );
        animated(
            "plane/camera/near",
            None,
            camera.near.is_finite() && camera.near > 0.0,
            "positive",
        );
        animated(
            "plane",
            None,
            clip.adjustment.is_none(),
            "on a picture, not an adjustment",
        );
    }
    let position_ok = clip
        .position
        .values()
        .iter()
        .all(|value| value.components().iter().all(|v| v.is_finite()));
    animated("position", clip.position.problem(), position_ok, "finite");
    let anchor_ok = clip
        .anchor
        .values()
        .iter()
        .all(|value| value.components().iter().all(|v| v.is_finite()));
    animated("anchor", clip.anchor.problem(), anchor_ok, "finite");
    animated(
        "radius",
        clip.radius.problem(),
        all(clip.radius.values(), |v| (0.0..=4.0).contains(&v)),
        "between 0 and 4",
    );
    if let Some(text) = &clip.text {
        animated("text/color", text.color.problem(), true, "");
    }
    if let Some(shape) = &clip.shape {
        animated("shape/color", shape.color.problem(), true, "");
    }
    // With hints, so not through `animated`.
    let mut looked = Vec::new();
    let looks = clip
        .grade
        .values()
        .map(|(name, value, _)| ("grade", name, value))
        .into_iter()
        .chain(
            clip.effects
                .values()
                .into_iter()
                .map(|(name, value, _)| ("effects", name, value)),
        );
    for (group, name, value) in looks {
        let (low, high, range) = look_range(name);
        let in_range = value
            .values()
            .into_iter()
            .all(|v| v.is_finite() && (low..=high).contains(&v));
        let path = format!("{group}/{name}");
        let issue = animated_issue(at, &path, value.problem(), in_range, range);
        looked.extend(issue.map(|issue| match (issue.code, look_hint(name)) {
            ("invalid_value", Some(hint)) => issue.hint(hint),
            _ => issue,
        }));
    }
    for (name, center) in clip.effects.centers() {
        let inside = center.values().iter().all(|point| {
            point
                .iter()
                .all(|v| v.is_finite() && (-1.0..=1.0).contains(v))
        });
        looked.extend(
            animated_issue(
                at,
                &format!("effects/{name}"),
                center.problem(),
                inside,
                "between -1 and 1 each way",
            )
            .map(|issue| match issue.code {
                "invalid_value" => issue
                    .hint("[0, 0] is the middle of the picture, [1, 1] its bottom-right corner"),
                _ => issue,
            }),
        );
    }
    if let Some(lut) = &clip.grade.lut {
        animated(
            "grade/lut/intensity",
            lut.intensity.problem(),
            all(lut.intensity.values(), |v| (0.0..=1.0).contains(&v)),
            "between 0 and 1",
        );
    }
    for (name, value) in clip.chroma_key.iter().flat_map(ChromaKey::values) {
        animated(
            &format!("chroma_key/{name}"),
            value.problem(),
            all(value.values(), |v| (0.0..=1.0).contains(&v)),
            "between 0 and 1",
        );
    }
    for (name, value) in clip.luma_key.iter().flat_map(LumaKey::values) {
        animated(
            &format!("luma_key/{name}"),
            value.problem(),
            all(value.values(), |v| (0.0..=1.0).contains(&v)),
            "between 0 and 1",
        );
    }
    issues.extend(looked);
    issues.extend(noise_issues(&clip.effects, at));
    issues.extend(shake_issues(clip, at));
    if let Some(blur) = &clip.motion_blur {
        issues.extend(shutter_issue(blur, |code, message| {
            at.issue(code, "motion_blur/shutter", message)
        }));
    }
    issues
}

/// The problem with the shutter of a motion blur, if any, as `issue` words
/// it from a code and a message.
pub(in crate::timeline) fn shutter_issue(
    blur: &project::MotionBlur,
    issue: impl Fn(&'static str, String) -> Issue,
) -> Option<Issue> {
    let (low, high, range) = project::SHUTTER_RANGE;
    if let Some(problem) = blur.shutter.problem() {
        return Some(
            issue(
                "invalid_animation",
                format!("motion_blur shutter {problem}"),
            )
            .hint(r#"use a number, or keyframes like [{"t": 0, "v": 0}, {"t": 1, "v": 1}]"#),
        );
    }
    let in_range =
        (blur.shutter.values().iter()).all(|v| v.is_finite() && (low..=high).contains(v));
    (!in_range).then(|| {
        issue(
            "invalid_value",
            format!("motion_blur shutter must be {range}"),
        )
        .hint("a fraction of the time between frames: 0.5 is film's 180° shutter, 1 a streak the whole way between frames, 0 no blur")
    })
}

/// Problems with the settings of the clip's grain, glitch and displace that
/// cannot be animated.
fn noise_issues(effects: &project::Effects, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    let phases = (effects.glitch.iter().map(|g| ("glitch", g.phase)))
        .chain(effects.grain.iter().map(|g| ("grain", g.phase)))
        .chain(effects.displace.iter().map(|d| ("displace", d.phase)));
    for (name, phase) in phases {
        if !phase.is_finite() {
            issues.push(
                at.issue(
                    "invalid_value",
                    &format!("effects/{name}/phase"),
                    format!("{name} phase must be a finite number of seconds"),
                )
                .hint("leave it out: edits that trim the clip's start set it"),
            );
        }
    }
    if let Some(glitch) = &effects.glitch
        && !(1..=project::MOST_HOLD).contains(&glitch.hold)
    {
        issues.push(
            at.issue(
                "invalid_value",
                "effects/glitch/hold",
                format!(
                    "glitch hold is {}, must be between 1 and {}",
                    glitch.hold,
                    project::MOST_HOLD
                ),
            )
            .hint("frames each pattern is held: 1 changes it every frame, 2 or 3 stutters"),
        );
    }
    if let Some(grain) = &effects.grain
        && grain.hold > project::MOST_HOLD
    {
        issues.push(
            at.issue(
                "invalid_value",
                "effects/grain/hold",
                format!(
                    "grain hold is {}, must be between 0 and {}",
                    grain.hold,
                    project::MOST_HOLD
                ),
            )
            .hint("0 keeps grain fixed like paper stock, 1 changes every frame, 2 or 3 boils"),
        );
    }
    if let Some(displace) = &effects.displace {
        if displace.hold > project::MOST_HOLD {
            issues.push(
                at.issue(
                    "invalid_value",
                    "effects/displace/hold",
                    format!(
                        "displace hold is {}, must be between 0 and {}",
                        displace.hold,
                        project::MOST_HOLD
                    ),
                )
                .hint("0 evolves smoothly or stays static, 3 or 4 gives hand-drawn line boil"),
            );
        }
        if !displace.speed.is_finite()
            || !(0.0..=project::MOST_DISPLACE_SPEED).contains(&displace.speed)
        {
            issues.push(
                at.issue(
                    "invalid_value",
                    "effects/displace/speed",
                    format!(
                        "displace speed is {}, must be between 0 and {}",
                        displace.speed,
                        project::MOST_DISPLACE_SPEED
                    ),
                )
                .hint("cycles per second: 0 stays static (or steps with hold), 0.5 to 2 shimmers"),
            );
        }
    }
    issues
}

/// Problems with the clip's shake.
fn shake_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let Some(shake) = &clip.shake else {
        return Vec::new();
    };
    let mut issues = Vec::new();
    for (name, value) in shake.values() {
        let (low, high, range) = shake_range(name);
        let in_range = (value.values().iter()).all(|v| v.is_finite() && (low..=high).contains(v));
        let issue = animated_issue(
            at,
            &format!("shake/{name}"),
            value.problem(),
            in_range,
            range,
        );
        issues.extend(issue.map(|issue| match issue.code {
            "invalid_value" => issue.hint(match name {
                "amount" => "a fraction of the canvas height: 0.01 is a tremble, 0.03 a hard hit",
                "rotation" => "degrees each way: 1 is a slight roll, 5 a violent one",
                _ => "a fraction of the size: 0.03 zooms between 0.97 and 1.03 times",
            }),
            _ => issue,
        }));
    }
    let (low, high, range) = shake_range("frequency");
    if !(shake.frequency.is_finite() && (low..=high).contains(&shake.frequency)) {
        issues.push(
            at.issue(
                "invalid_value",
                "shake/frequency",
                format!("shake frequency is {}, must be {range}", shake.frequency),
            )
            .hint("about how many times a second it changes direction: 3 is a handheld sway, 12 a shake, 25 a rattle"),
        );
    }
    issues
}

/// The problem with the clip's speed or speed ramp, if any.
pub(in crate::timeline) fn speed_issue(clip: &project::Clip, at: ClipAt) -> Option<Issue> {
    let forward: fn(f64) -> bool = |v| (0.1..=10.0).contains(&v);
    let backward: fn(f64) -> bool = |v| (-10.0..=-0.1).contains(&v);
    let speed_ok = match clip.speed.fixed() {
        Some(speed) => speed == 0.0 || forward(speed) || backward(speed),
        None => all(clip.speed.values(), forward) || all(clip.speed.values(), backward),
    };
    if clip.speed.problem().is_some() {
        animated_issue(at, "speed", clip.speed.problem(), true, "")
    } else if !speed_ok {
        let values = clip.speed.values();
        let one_way = values.iter().all(|&v| forward(v) || backward(v));
        let (found, hint) = match clip.speed.fixed() {
            Some(speed) => (
                format!(
                    "speed is {speed}, must be 0 (a freeze frame), between 0.1 and 10, or between -10 and -0.1 (backwards)"
                ),
                "2 plays twice as fast, 0.5 at half speed, -1 backwards; use keyframes for a speed ramp",
            ),
            // Each key is fine on its own: the ramp changes direction.
            None if one_way => (
                "a speed ramp cannot change direction: its keyframes must all be between 0.1 and 10 or all between -10 and -0.1".to_string(),
                "to rewind, follow the clip with one of the same asset at a negative speed whose stretch ends where this one stops: in + duration × |speed|",
            ),
            None => (
                "every speed keyframe must be between 0.1 and 10, or every one between -10 and -0.1".to_string(),
                "to end a ramp on a still picture, follow the clip with one at speed 0",
            ),
        };
        Some(at.issue("invalid_value", "speed", found).hint(hint))
    } else if clip.speed.overshoots() {
        // Past its keys a ramp could leave 0.1 to 10, stop or turn round.
        Some(
            at.issue(
                "invalid_value",
                "speed",
                "a speed ramp's eases must stay between its keyframes, and back, elastic, a spring with bounce and a cubic bezier with y1 or y2 outside 0 to 1 overshoot them",
            )
            .hint(r#"use a curve that does not overshoot, such as in_out_cubic, out_expo, out_bounce, {"kind": "spring", "bounce": 0} or a bezier with y1 and y2 between 0 and 1"#),
        )
    } else {
        None
    }
}

/// The problem with the color the clip's chroma key takes out, if any.
pub(in crate::timeline) fn chroma_key_issue(clip: &project::Clip, at: ClipAt) -> Option<Issue> {
    let key = clip.chroma_key.as_ref()?;
    // Gray has no chroma to tell the screen from anything else by.
    let [r, g, b] = key.color.0.map(|c| c as f64 / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let (cb, cr) = ((b - y) / 1.8556, (r - y) / 1.5748);
    (cb.hypot(cr) < 0.02).then(|| {
        at.issue(
            "invalid_value",
            "chroma_key/color",
            format!(
                "chroma key color {} is gray, so it cannot be told apart by its color",
                String::from(key.color)
            ),
        )
        .hint("use the color of the screen: #00b140 for green, #0047bb for blue")
    })
}

/// Problems with the curves of the clip's grade.
pub(in crate::timeline) fn curve_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (name, curve) in clip.grade.curves.all() {
        let path = format!("grade/curves/{name}");
        if let Some(problem) = curve.problem() {
            issues.push(at.issue(
                "invalid_animation",
                &path,
                format!("grade curve {name} {problem}"),
            ));
            continue;
        }
        let keys = curve.values();
        if keys.iter().any(|points| points.len() != keys[0].len()) {
            let counts: Vec<String> = keys.iter().map(|points| points.len().to_string()).collect();
            issues.push(
                at.issue(
                    "invalid_value",
                    &path,
                    format!(
                        "grade curve {name}: its keyframes have {} points, they must all have as many",
                        counts.join(", ")
                    ),
                )
                .hint("a keyframe mixes into the next point by point: give a straight curve the same points on the diagonal, like [[0, 0], [0.5, 0.5], [1, 1]]"),
            );
            continue;
        }
        // Every curve it goes through, overshoots included.
        let problem = curve.swept().iter().find_map(|points| {
            if points.len() == 1 {
                Some("needs at least two points, or none".to_string())
            } else if points
                .iter()
                .flatten()
                .any(|v| !(v.is_finite() && (0.0..=1.0).contains(v)))
            {
                Some("points must be between 0 and 1".to_string())
            } else if points.windows(2).any(|pair| pair[1][0] <= pair[0][0]) {
                Some(
                    "points must be in order of rising input, no two at the same input".to_string(),
                )
            } else {
                None
            }
        });
        if let Some(problem) = problem {
            issues.push(
                at.issue(
                    "invalid_value",
                    &path,
                    format!("grade curve {name}: {problem}"),
                )
                .hint(match curve.fixed() {
                    Some(_) => "a curve is a list of [input, output] points from 0 to 1, like [[0, 0], [0.5, 0.6], [1, 1]]",
                    None => "a keyframe's value is a whole curve, a list of [input, output] points from 0 to 1, like [[0, 0], [0.5, 0.6], [1, 1]]; an ease that overshoots can take points past 0 or 1",
                }),
            );
        }
    }
    issues
}

/// Problems with the clip's fades.
pub(in crate::timeline) fn fade_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (name, value) in [("fade_in", clip.fade_in), ("fade_out", clip.fade_out)] {
        if !value.is_finite() || value < 0.0 {
            issues.push(at.issue(
                "invalid_time",
                name,
                format!("{name} is {value}, must be 0 or greater"),
            ));
        }
    }
    if clip.duration > 0.0 && clip.fade_in + clip.fade_out > clip.duration + 1e-9 {
        issues.push(
            at.issue(
                "invalid_time",
                "fade_out",
                "fades add up to more than its duration",
            )
            .hint(format!(
                "keep fade_in + fade_out at or below {:.3}",
                clip.duration
            )),
        );
    }
    issues
}

/// The problem with the clip's crop, if any.
pub(in crate::timeline) fn crop_issue(clip: &project::Clip, at: ClipAt) -> Option<Issue> {
    let crop = clip.crop.as_ref()?;
    let outside = crop.values().into_iter().find(|crop| {
        let [x, y, w, h] = *crop;
        let inside = crop.iter().all(|v| v.is_finite())
            && x >= 0.0
            && y >= 0.0
            && w > 0.0
            && h > 0.0
            && x + w <= 1.0 + 1e-9
            && y + h <= 1.0 + 1e-9;
        !inside
    });
    if let Some(problem) = crop.problem() {
        Some(
            at.issue("invalid_animation", "crop", format!("crop {problem}"))
                .hint(r#"use [x, y, width, height], or keyframes like [{"t": 0, "v": [0, 0, 1, 1]}, {"t": 1, "v": [0.25, 0.25, 0.5, 0.5]}]"#),
        )
    } else {
        outside.map(|crop| {
            at.issue(
                "invalid_value",
                "crop",
                format!("crop {crop:?} is not inside the picture"),
            )
            .hint("[x, y, width, height] as fractions from 0 to 1, with x + width and y + height at most 1")
        })
    }
}

/// Problems with the clip's drop shadow.
pub(in crate::timeline) fn shadow_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let Some(shadow) = &clip.shadow else {
        return Vec::new();
    };
    let offset_ok = shadow
        .offset
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 1.0);
    [
        (
            "opacity",
            (0.0..=1.0).contains(&shadow.opacity),
            "between 0 and 1",
        ),
        ("offset", offset_ok, "two numbers between -1 and 1"),
        (
            "blur",
            (0.0..=0.5).contains(&shadow.blur),
            "between 0 and 0.5",
        ),
    ]
    .into_iter()
    .filter(|(_, ok, _)| !ok)
    .map(|(name, _, range)| {
        at.issue(
            "invalid_value",
            &format!("shadow/{name}"),
            format!("shadow {name} must be {range}"),
        )
        .hint(r##"for example {"color": "#000000", "opacity": 0.5, "offset": [0, 0.01], "blur": 0.01}"##)
    })
    .collect()
}

/// Problems with the clip's mask.
pub(in crate::timeline) fn mask_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    let Some(mask) = &clip.mask else {
        return issues;
    };
    let pairs = |values: Vec<[f64; 2]>, ok: fn(f64) -> bool| {
        values.iter().flatten().all(|v| v.is_finite() && ok(*v))
    };
    for (field, problem, in_range, range) in [
        (
            "size",
            mask.size.problem(),
            pairs(mask.size.values(), |v| (0.0..=4.0).contains(&v)),
            "between 0 and 4 on each side",
        ),
        (
            "position",
            mask.position.problem(),
            pairs(mask.position.values(), |v| v.abs() <= 4.0),
            "between -4 and 4",
        ),
        (
            "radius",
            mask.radius.problem(),
            all(mask.radius.values(), |v| (0.0..=4.0).contains(&v)),
            "between 0 and 4",
        ),
        (
            "feather",
            mask.feather.problem(),
            all(mask.feather.values(), |v| (0.0..=1.0).contains(&v)),
            "between 0 and 1",
        ),
    ] {
        let at_field = format!("mask/{field}");
        if let Some(problem) = problem {
            issues.push(
                at.issue(
                    "invalid_animation",
                    &at_field,
                    format!("mask {field} {problem}"),
                )
                .hint(r#"use a value, or keyframes like [{"t": 0, "v": 0}, {"t": 1, "v": 1}]"#),
            );
        } else if !in_range {
            issues.push(at.issue(
                "invalid_value",
                &at_field,
                format!("mask {field} must be {range}"),
            ));
        }
    }
    match (&mask.path, mask.kind == MaskKind::Path) {
        (Some(data), true) => {
            if let Some(problem) = crate::path::problem(data, mask.view) {
                issues.push(at.issue(
                    "invalid_value",
                    "mask/path",
                    format!("the mask's path {problem}"),
                ));
            }
        }
        (None, true) => issues.push(
            at.issue("invalid_value", "mask/path", "a path mask needs a path")
                .hint(r#"SVG path data: "path": "M 0 0 L 10 0 L 5 8 Z""#),
        ),
        (Some(_), false) => issues.push(
            at.issue(
                "invalid_value",
                "mask/path",
                "a path applies only to a path mask",
            )
            .hint(r#"set "kind": "path""#),
        ),
        (None, false) => {}
    }
    issues
}

/// Settings the clip has that do not apply to what it plays.
pub(in crate::timeline) fn inapplicable_issues(clip: &project::Clip, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    let adjusting = clip.adjustment.is_some();
    if clip.asset.is_none() && !adjusting {
        // A composition is a picture too, with a pace of its own.
        let drawn = clip.composition.is_none();
        for (name, set) in [
            ("crop", drawn && clip.crop.is_some()),
            ("radius", drawn && clip.radius != Animated::Fixed(0.0)),
            ("speed", clip.speed != Animated::Fixed(1.0)),
            ("frames", clip.frames != Frames::Nearest),
        ] {
            if set {
                issues.push(
                    at.issue(
                        "invalid_value",
                        name,
                        format!("{name} applies only to clips that play an asset"),
                    )
                    .hint(match name {
                        "speed" if !drawn => {
                            "a composition plays at its own pace; change the speed of the clips inside it"
                        }
                        "speed" => "text and shapes have no source to play faster or slower",
                        "frames" if !drawn => {
                            "a composition plays at its own pace; set frames on the clips inside it"
                        }
                        "frames" => "text and shapes have no source frames to blend",
                        _ => "a shape has its own shape.radius",
                    }),
                );
            }
        }
    }

    if clip.audio.denoise.is_some() && clip.asset.is_none() {
        issues.push(
            at.issue(
                "invalid_value",
                "audio/denoise",
                "audio.denoise applies only to clips that play an asset",
            )
            .hint(match clip.composition.is_some() {
                true => "set denoise on the clips inside the composition, whose sources the noise is measured on",
                false => "text, shapes and adjustments make no sound to clean",
            }),
        );
    }
    if clip.asset.is_none() {
        let picked = clip.audio.channels.picked().is_some();
        for (set, field) in [
            (clip.audio.stream.is_some(), "stream"),
            (picked, "channels"),
        ] {
            if set {
                issues.push(
                    at.issue(
                        "invalid_value",
                        &format!("audio/{field}"),
                        format!(
                            "audio.{field} picks the sound of an asset, and the clip plays none"
                        ),
                    )
                    .hint(match clip.composition.is_some() {
                        true => "set it on the clips inside the composition, which play the assets",
                        false => "text, shapes and adjustments make no sound",
                    }),
                );
            }
        }
    }
    if clip.looped && clip.asset.is_none() && clip.composition.is_none() {
        issues.push(
            at.issue(
                "invalid_value",
                "loop",
                "loop applies only to clips that play an asset or a composition",
            )
            .hint("text, shapes and adjustments last as long as the clip already"),
        );
    }
    if clip.composition.is_none() && !clip.params.is_empty() {
        issues.push(
            at.issue(
                "invalid_value",
                "params",
                "params applies only to clips that play a composition",
            )
            .hint("remove params, or set composition to the id of a composition"),
        );
    }
    if adjusting {
        // It changes the canvas where it is: there is no picture of its
        // own to crop, round or key. Scale, position and rotation move
        // the whole picture beneath it.
        for (name, set) in [
            ("crop", clip.crop.is_some()),
            ("radius", clip.radius != Animated::Fixed(0.0)),
            ("speed", clip.speed != Animated::Fixed(1.0)),
            ("frames", clip.frames != Frames::Nearest),
            ("shadow", clip.shadow.is_some()),
            ("chroma_key", clip.chroma_key.is_some()),
            ("luma_key", clip.luma_key.is_some()),
            ("matte", clip.matte.is_some()),
            ("blend", clip.blend != BlendMode::Normal),
        ] {
            if set {
                issues.push(
                    at.issue(
                        "invalid_value",
                        name,
                        format!("{name} does not apply to an adjustment clip"),
                    )
                    .hint("an adjustment clip changes the whole canvas in place: move it with scale, position and rotation, limit it with mask, mix it with opacity"),
                );
            }
        }
    } else if clip.chroma_key.is_some()
        && (clip.text.is_some()
            || clip.shape.is_some()
            || clip.scene.is_some()
            || clip.visualizer.is_some())
    {
        issues.push(
            at.issue(
                "invalid_value",
                "chroma_key",
                "chroma_key applies only to clips that play an asset or a composition",
            )
            .hint("text and shapes have no screen to key out; use mask to cut them"),
        );
    }
    if !adjusting
        && clip.luma_key.is_some()
        && (clip.text.is_some()
            || clip.shape.is_some()
            || clip.scene.is_some()
            || clip.visualizer.is_some())
    {
        issues.push(
            at.issue(
                "invalid_value",
                "luma_key",
                "luma_key applies only to clips that play an asset or a composition",
            )
            .hint("text and shapes have no background to key out; use mask to cut them"),
        );
    }
    issues
}

/// The problem with `clip` playing asset `asset_id` (whose probe gave
/// `info`) on a track of `kind` over and over, if there is one: only moving
/// pictures loop, from an `in` inside the asset.
pub(in crate::timeline) fn loop_issue(
    clip: &project::Clip,
    asset_id: &str,
    info: &MediaInfo,
    kind: crate::TrackKind,
    at: ClipAt,
) -> Option<Issue> {
    let available = info.duration.as_secs_f64();
    let (message, hint) = if kind == crate::TrackKind::Audio || info.video.is_none() {
        (
            format!(
                "loops asset {asset_id}, but a looping clip plays no sound and this one shows no picture"
            ),
            "remove loop; to repeat a sound, place clips of it one after the other".to_string(),
        )
    } else if info.still {
        (
            format!(
                "loops asset {asset_id}, a still image, which shows the same picture for the whole clip anyway"
            ),
            "remove loop".to_string(),
        )
    } else if clip.source_in >= available {
        (
            format!(
                "starts its loop at {:.3}s, past the end of asset {asset_id} ({available:.3}s)",
                clip.source_in
            ),
            format!("set in below {available:.3}"),
        )
    } else {
        return None;
    };
    Some(at.issue("invalid_value", "loop", message).hint(hint))
}

/// The problem when `clip` reads past the end of asset `asset_id`, whose
/// probe gave `info`, if it does.
pub(in crate::timeline) fn overrun_issue(
    clip: &project::Clip,
    asset_id: &str,
    info: &MediaInfo,
    one_frame: f64,
    at: ClipAt,
) -> Option<Issue> {
    // A still image lasts as long as the clip wants it to.
    let available = info.duration.as_secs_f64();
    let reads_to = clip.source_in + clip.source_seconds(clip.duration);
    let slack = clip.source_seconds(clip.duration + one_frame) - clip.source_seconds(clip.duration);
    if info.still || reads_to <= available + slack {
        return None;
    }
    let left = available - clip.source_in;
    let fix = match clip.speed.fixed() {
        _ if left <= 0.0 => format!("set in below {available:.3}"),
        Some(1.0) => format!("set duration to at most {left:.3}"),
        Some(speed) if speed < 0.0 => format!(
            "set duration to at most {:.3}, or speed to at least {:.3}",
            left / -speed,
            -left / clip.duration
        ),
        Some(speed) => format!(
            "set duration to at most {:.3}, or speed to at most {:.3}",
            left / speed,
            left / clip.duration
        ),
        None => format!(
            "set duration to at most {:.3}, or {} the speeds",
            clip.speed.magnitude().seconds_for(left),
            match clip.reversed() {
                true => "slow",
                false => "lower",
            }
        ),
    };
    let pace = match clip.speed.fixed() {
        Some(1.0) => String::new(),
        Some(speed) => format!(" at speed {speed}"),
        None => " along its speed ramp".to_string(),
    };
    // Backwards, the clip starts from the far end of what it reads.
    let reads = match clip.reversed() {
        true => format!("plays asset {asset_id} backwards from {reads_to:.3}s"),
        false => format!("reads asset {asset_id} up to {reads_to:.3}s"),
    };
    Some(
        Issue::new(
            "source_overrun",
            format!("{}/duration", at.path),
            format!(
                "clip {} {reads}{pace} but it lasts {available:.3}s",
                clip.id,
            ),
        )
        .hint(fix),
    )
}

/// Clips of `track`, sorted by start, that start before the one before
/// them ends.
pub(in crate::timeline) fn overlap_issues(
    track_path: &str,
    track: &project::Track,
    clips: &[(usize, Clip)],
    fps: FrameRate,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    for pair in clips.windows(2) {
        let ((_, earlier), (c, later)) = (&pair[0], &pair[1]);
        if later.start_frame < earlier.end_frame {
            let free_at = fps.frame_time(earlier.end_frame).as_secs_f64();
            issues.push(
                Issue::new(
                    "overlap",
                    format!("{track_path}/clips/{c}/start"),
                    format!(
                        "clip {} starts before clip {} ends on track {}",
                        later.id, earlier.id, track.id
                    ),
                )
                .hint(format!(
                    "start it at {free_at:.3} or later, or move it to another track"
                )),
            );
        }
    }
    issues
}
