//! Compact summaries of a timeline, so an agent can look at just the part it
//! is working on.

use std::fmt::Write;
use std::ops::Range;

use crate::marker::Placed;
use crate::project::{
    Animated, Blend, Ease, Gradient, GradientKind, GradientStop, Shape, ShapeKind,
};
use crate::timeline::{Clip, Entering, Playing, Source, Timeline, Track};
use crate::{Time, TrackKind};

fn seconds(timeline: &Timeline, frame: i64) -> f64 {
    timeline.fps.frame_time(frame).as_secs_f64()
}

fn kind(track: &Track) -> &'static str {
    match track.kind {
        TrackKind::Video => "video",
        TrackKind::Audio => "audio",
    }
}

/// A property's value, or `animated` when it has keyframes.
fn shown<T: Blend>(value: &Animated<T>) -> String {
    match value.fixed() {
        Some(value) => value
            .components()
            .iter()
            .map(f64::to_string)
            .collect::<Vec<_>>()
            .join(","),
        None => "animated".into(),
    }
}

/// `#rrggbb`, or `animated` when it has keyframes.
fn color(value: &Animated<crate::project::Color>) -> String {
    value.fixed().map_or("animated".into(), String::from)
}

/// `bars 32 bottom 0.8x0.25 #ffffff of track voice`, `waveform 64
/// center 0.8x0.25 #ffffff whole clip of the mix`, `level radial ...`.
pub fn visualizer_summary(visualizer: &crate::project::Visualizer) -> String {
    use crate::project::VisualizerKind;
    let fill = match &visualizer.gradient {
        None => color(&visualizer.color),
        Some(gradient) => gradient_summary(gradient),
    };
    let count = match visualizer.kind {
        VisualizerKind::Level => String::new(),
        _ => format!(" {}", visualizer.count()),
    };
    let mut out = format!(
        "{}{count} {} {}x{} {fill}",
        visualizer.kind.name(),
        visualizer.layout().name(),
        visualizer.size[0],
        visualizer.size[1],
    );
    match visualizer.kind {
        VisualizerKind::Bars => write!(out, " {}-{} Hz", visualizer.low, visualizer.high).unwrap(),
        VisualizerKind::Waveform => match visualizer.seconds {
            Some(seconds) => write!(out, " last {seconds}s").unwrap(),
            None => out.push_str(" whole clip"),
        },
        VisualizerKind::Level => {}
    }
    let source = visualizer.source.as_ref();
    match (
        source.and_then(|s| s.track.as_deref()),
        source.and_then(|s| s.clip.as_deref()),
    ) {
        (Some(track), _) => write!(out, " of track {track}").unwrap(),
        (None, Some(clip)) => write!(out, " of clip {clip}").unwrap(),
        (None, None) => out.push_str(" of the mix"),
    }
    out
}

/// `rect 1x0.2 #000000`, `star 0.2x0.2 5 points linear gradient
/// #ff512f..#dd2476`, or `arrow 2 points width 0.01 #000000`.
fn shape_summary(shape: &Shape) -> String {
    let kind = format!("{:?}", shape.kind).to_lowercase();
    let fill = match &shape.gradient {
        None => color(&shape.color),
        Some(gradient) => gradient_summary(gradient),
    };
    let size = match shape.size.fixed() {
        Some([w, h]) => format!("{w}x{h}"),
        None => "animated".into(),
    };
    let mut out = match shape.kind {
        ShapeKind::Line | ShapeKind::Arrow => format!(
            "{kind} {} points width {} {fill}",
            shape.points.len(),
            shown(&shape.width),
        ),
        ShapeKind::Polygon => format!("{kind} {size} {} sides {fill}", shape.corners()),
        ShapeKind::Star => format!(
            "{kind} {size} {} points inner {} {fill}",
            shape.corners(),
            shape.inner_ratio()
        ),
        _ => format!("{kind} {size} {fill}"),
    };
    if shape.outline.fixed() != Some(0.0) {
        write!(
            out,
            " outline {} {}",
            shown(&shape.outline),
            String::from(shape.outline_color)
        )
        .unwrap();
    }
    if shape.has_trim() {
        write!(
            out,
            " trim {}..{}",
            shown(&shape.trim_start),
            shown(&shape.trim_end)
        )
        .unwrap();
    }
    out
}

/// `linear 90deg gradient #ff512f..#dd2476`, with `animated` for what moves
/// and the opacity of a stop that is not opaque after it.
pub fn gradient_summary(gradient: &Gradient) -> String {
    let stops: Vec<String> = gradient
        .stops
        .iter()
        .map(|stop| match stop {
            GradientStop::Color(color) => String::from(*color),
            GradientStop::At(stop) => {
                let mut out = color(&stop.color);
                match stop.opacity.fixed() {
                    Some(1.0) => {}
                    Some(opacity) => write!(out, "@{opacity}").unwrap(),
                    None => out.push_str("@animated"),
                }
                out
            }
        })
        .collect();
    let how = match gradient.kind {
        GradientKind::Linear => match gradient.angle.fixed() {
            Some(_) => format!("linear {}deg", shown(&gradient.angle)),
            None => "linear animated".into(),
        },
        GradientKind::Radial
            if gradient.center.fixed().is_none()
                || gradient
                    .radius
                    .as_ref()
                    .is_some_and(|r| r.fixed().is_none()) =>
        {
            "radial animated".into()
        }
        GradientKind::Radial => "radial".into(),
    };
    let moving = gradient.stops.iter().any(|stop| match stop {
        GradientStop::At(stop) => stop.at.as_ref().is_some_and(|at| at.fixed().is_none()),
        GradientStop::Color(_) => false,
    });
    let stops = stops.join("..");
    match moving {
        true => format!("{how} gradient {stops} moving stops"),
        false => format!("{how} gradient {stops}"),
    }
}

/// `text "Hello"`, with what [`words_summary`] says after it; a caption
/// with only `words` shows them one after the other.
pub(crate) fn text_summary(text: &crate::project::Text) -> String {
    let line: String = text
        .shown()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let shown = match line.chars().count() > 40 {
        true => format!(
            "text {:?}",
            line.chars().take(37).collect::<String>() + "..."
        ),
        false => format!("text {line:?}"),
    };
    let style = match &text.style {
        Some(style) => format!(" style {style}"),
        None => String::new(),
    };
    format!(
        "{shown}{style}{}{}{}",
        words_summary(text),
        number_summary(text),
        animate_summary(text)
    )
}

/// ` animate in rise, out fade` after a text that animates; empty otherwise.
fn animate_summary(text: &crate::project::Text) -> String {
    let Some(animate) = text.animation() else {
        return String::new();
    };
    let mut parts: Vec<String> = [("in", &animate.enter), ("out", &animate.out)]
        .into_iter()
        .filter_map(|(name, reveal)| reveal.as_ref().map(|r| format!("{name} {}", r.summary())))
        .collect();
    if let Some(w) = &animate.wave {
        parts.push(format!("wave every {}s", w.period));
    }
    format!(
        " animate {}{}",
        parts.join(", "),
        if animate.cursor { " cursor" } else { "" }
    )
}

/// `letter_spacing 0.05, shadow #000000 0.6 offset 0.05,0.05 blur 0.1,
/// digits tabular`: those of a text's spacing, shadow and digits that are
/// set.
fn typography(text: &crate::project::Text) -> Option<String> {
    let mut parts = Vec::new();
    if text.letter_spacing != 0.0 {
        parts.push(format!("letter_spacing {}", text.letter_spacing));
    }
    if let Some(shadow) = &text.shadow {
        parts.push(format!(
            "shadow {} {} offset {},{} blur {}",
            String::from(shadow.color),
            shadow.opacity,
            shadow.offset[0],
            shadow.offset[1],
            shadow.blur
        ));
    }
    if let Some(digits) = text.digits {
        parts.push(format!("digits {}", format!("{digits:?}").to_lowercase()));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// ` number "0 users".."12,500 users" 0.000-2.000` after a text with a
/// number that moves, ` number "73%"` after one that holds; empty without one.
fn number_summary(text: &crate::project::Text) -> String {
    number_shown(text).map_or(String::new(), |shown| format!(" number {shown}"))
}

/// `"0 users".."12,500 users" 0.000-2.000`: what a text with a number shows
/// at its first and last keys, and when; `"73%"` when it holds.
pub(crate) fn number_shown(text: &crate::project::Text) -> Option<String> {
    let number = text.number.as_ref()?;
    Some(match &number.value {
        crate::project::Animated::Keys(keys) if keys.len() > 1 => {
            let (first, last) = (keys[0].t, keys[keys.len() - 1].t);
            format!(
                "{:?}..{:?} {first:.3}-{last:.3}",
                text.shown_at(first),
                text.shown_at(last)
            )
        }
        _ => format!("{:?}", text.shown_at(0.0)),
    })
}

/// ` 5 words 0.000-1.600 karaoke pop` after a caption's text, ` styled
/// "50%" font "Inter Black" color #ffd400; "today" size 1.2` after one
/// with parts in their own style (the first three, then how many more);
/// empty otherwise.
fn words_summary(text: &crate::project::Text) -> String {
    let count = text.words.len();
    if count == 0 {
        return String::new();
    }
    let plural = if count == 1 { "" } else { "s" };
    if !text.is_timed() {
        let mut parts: Vec<String> = text.words.iter().take(3).map(word_look).collect();
        if count > 3 {
            parts.push(format!("{} more", count - 3));
        }
        return format!(" styled {}", parts.join("; "));
    }
    let first = text
        .words
        .iter()
        .filter_map(|w| w.start)
        .fold(f64::INFINITY, f64::min);
    let last = text
        .words
        .iter()
        .filter_map(|w| w.end)
        .fold(f64::NEG_INFINITY, f64::max);
    let style = match &text.karaoke {
        Some(karaoke) => match karaoke.entrance {
            crate::project::Entrance::None => " karaoke".to_string(),
            entrance => format!(" karaoke {}", format!("{entrance:?}").to_lowercase()),
        },
        None => String::new(),
    };
    format!(" {count} word{plural} {first:.3}-{last:.3}{style}")
}

/// `"50%" font "Inter Black" color #ffd400 size 1.2 background #000000`:
/// a word of a text and those of its looks that it sets.
fn word_look(word: &crate::project::Word) -> String {
    let mut line = format!("{:?}", word.text);
    if let Some(font) = &word.font {
        line.push_str(&format!(" font {font:?}"));
    }
    if let Some(color) = word.color {
        line.push_str(&format!(" color {}", String::from(color)));
    }
    if word.size != 1.0 {
        line.push_str(&format!(" size {}", word.size));
    }
    if let Some(color) = word.background {
        line.push_str(&format!(" background {}", String::from(color)));
    }
    line
}

/// The karaoke settings that differ from the defaults.
fn karaoke_summary(karaoke: &crate::project::Karaoke) -> String {
    let defaults = crate::project::Karaoke::default();
    let mut parts = vec![format!("active {}", String::from(karaoke.active_color))];
    if let Some(color) = karaoke.active_background {
        parts.push(format!("pill {}", String::from(color)));
    }
    if karaoke.active_scale != 1.0 {
        parts.push(format!("scale {}", karaoke.active_scale));
    }
    if let Some(color) = karaoke.spoken_color {
        parts.push(format!("spoken {}", String::from(color)));
    }
    if let Some(color) = karaoke.unspoken_color {
        parts.push(format!("unspoken {}", String::from(color)));
    }
    if karaoke.unspoken_opacity != 1.0 {
        parts.push(format!("unspoken opacity {}", karaoke.unspoken_opacity));
    }
    if karaoke.entrance != defaults.entrance {
        parts.push(format!(
            "entrance {} {}s",
            format!("{:?}", karaoke.entrance).to_lowercase(),
            karaoke.entrance_duration
        ));
    }
    parts.join(", ")
}

/// What a clip plays: `long 3.700-15.700`, `logo (still)` or `text "Hello"`.
fn source(timeline: &Timeline, clip: &Clip) -> String {
    match &clip.source {
        Source::Media(media) if media.still => format!("{} (still)", media.asset),
        Source::Media(media) if clip.is_frozen() => format!(
            "{} frozen at {:.3}",
            media.asset,
            media.source_in.as_secs_f64()
        ),
        Source::Media(media) => {
            let length =
                timeline.fps.frame_time(clip.end_frame) - timeline.fps.frame_time(clip.start_frame);
            let (from, to) = (
                media.source_in.as_secs_f64(),
                (media.source_in + clip.source_span(length)).as_secs_f64(),
            );
            // In the order it plays them.
            let shown = match clip.reversed() {
                true => format!("{} {to:.3}-{from:.3} reversed", media.asset),
                false => format!("{} {from:.3}-{to:.3}", media.asset),
            };
            match media.looped {
                true => format!(
                    "{shown} looped (every {:.3}s)",
                    media.source_duration.as_secs_f64()
                ),
                false => shown,
            }
        }
        Source::Text { text, .. } => text_summary(text),
        Source::Scene(s) => format!("scene ({} objects)", s.scene.objects.len()),
        Source::Shape(shape) => shape_summary(shape),
        Source::Visualizer(visualizer) => visualizer_summary(&visualizer.look),
        Source::Composition(nested) => {
            let shown = format!(
                "composition {} {:.3}-{:.3}",
                nested.id,
                seconds(timeline, nested.first),
                seconds(timeline, nested.first + clip.end_frame - clip.start_frame)
            );
            match nested.looped {
                true => format!(
                    "{shown} looped (every {:.3}s)",
                    seconds(timeline, nested.timeline.frames)
                ),
                false => shown,
            }
        }
        Source::Adjustment => "adjustment".into(),
    }
}

/// The keys of an animated property, e.g. `0s 0.5 out_back, 0.8s 1`:
/// each key's time, value and the ease to the next (none when linear).
/// `None` for a fixed value.
fn keys<T: Blend>(value: &Animated<T>, show: impl Fn(&T) -> String) -> Option<String> {
    let Animated::Keys(keys) = value else {
        return None;
    };
    let shown: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            let mut line = format!("{}s {}", key.t, show(&key.v));
            if index + 1 < keys.len() && key.ease != Ease::default() {
                write!(line, " {}", key.ease.name()).unwrap();
            }
            line
        })
        .collect();
    Some(shown.join(", "))
}

fn numbers<T: Blend>(value: &T) -> String {
    value
        .components()
        .iter()
        .map(f64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// One `keys` line for each animated property of `clip`.
fn animations(clip: &Clip) -> Vec<String> {
    let mut found: Vec<(String, Option<String>)> = vec![
        ("speed".into(), keys(&clip.speed, numbers)),
        ("scale".into(), keys(&clip.scale, numbers)),
        ("position".into(), keys(&clip.position, numbers)),
        ("anchor".into(), keys(&clip.anchor, numbers)),
        ("opacity".into(), keys(&clip.opacity, numbers)),
        ("rotation".into(), keys(&clip.rotation, numbers)),
        ("radius".into(), keys(&clip.radius, numbers)),
        ("gain_db".into(), keys(&clip.gain_db, numbers)),
        ("pan".into(), keys(&clip.audio.pan, numbers)),
    ];
    if let Some(crop) = &clip.crop {
        found.push(("crop".into(), keys(crop, numbers)));
    }
    if let Some(plane) = &clip.plane {
        found.extend([
            ("plane depth".into(), keys(&plane.depth, numbers)),
            ("plane tilt".into(), keys(&plane.tilt, numbers)),
            (
                "camera position".into(),
                keys(&plane.camera.position, numbers),
            ),
            ("camera depth".into(), keys(&plane.camera.depth, numbers)),
            ("camera tilt".into(), keys(&plane.camera.tilt, numbers)),
            ("camera fov".into(), keys(&plane.camera.fov, numbers)),
        ]);
        if let Some(f) = &plane.camera.focal_mm {
            found.push(("focal mm".into(), keys(f, numbers)));
        }
        if let Some(p) = &plane.camera.path {
            found.push(("path progress".into(), keys(&p.progress, numbers)));
        }
        if let Some(o) = &plane.camera.orbit {
            for (name, v) in [
                ("orbit radius", &o.radius),
                ("orbit azimuth", &o.azimuth),
                ("orbit elevation", &o.elevation),
            ] {
                found.push((name.into(), keys(v, numbers)));
            }
        }
    }
    for (name, value) in clip.shake.iter().flat_map(|shake| shake.values()) {
        found.push((format!("shake {name}"), keys(value, numbers)));
    }
    if let Some(blur) = &clip.motion_blur {
        found.push(("motion_blur shutter".into(), keys(&blur.shutter, numbers)));
    }
    let color = match &clip.source {
        Source::Text { text, .. } => Some(&text.color),
        Source::Shape(shape) => Some(&shape.color),
        Source::Visualizer(visualizer) => Some(&visualizer.look.color),
        _ => None,
    };
    if let Some(color) = color {
        found.push(("color".into(), keys(color, |c| String::from(*c))));
    }
    if let Source::Shape(shape) = &clip.source {
        found.push(("shape size".into(), keys(&shape.size, numbers)));
        found.push((
            "shape fill_opacity".into(),
            keys(&shape.fill_opacity, numbers),
        ));
        found.push(("shape radius".into(), keys(&shape.radius, numbers)));
        found.push(("shape outline".into(), keys(&shape.outline, numbers)));
        found.push(("shape morph".into(), keys(&shape.morph, numbers)));
        found.push(("shape width".into(), keys(&shape.width, numbers)));
        found.push(("shape trim_start".into(), keys(&shape.trim_start, numbers)));
        found.push(("shape trim_end".into(), keys(&shape.trim_end, numbers)));
        found.push((
            "shape trim_offset".into(),
            keys(&shape.trim_offset, numbers),
        ));
    }
    for (name, value, _) in clip.grade.values() {
        found.push((format!("grade {name}"), keys(value, numbers)));
    }
    for (name, value, _) in clip.effects.values() {
        let name = name.replace('/', " ");
        found.push((format!("effects {name}"), keys(value, numbers)));
    }
    for (name, center) in clip.effects.centers() {
        let name = name.replace('/', " ");
        found.push((format!("effects {name}"), keys(center, numbers)));
    }
    found
        .into_iter()
        .filter_map(|(name, keys)| Some(format!("{name} {}", keys?)))
        .collect()
}

/// The effects that change the picture, e.g. ` blur 0.02 glow radius 0.05`:
/// a number's value, or an object's name and those of its settings that
/// are not their defaults.
fn effects(effects: &crate::project::Effects) -> String {
    let mut out = String::new();
    let values = effects.values();
    let centers = effects.centers();
    for (effect, strength) in effects.active() {
        if values.iter().any(|(name, _, _)| *name == effect) {
            write!(out, " {effect} {}", shown(strength)).unwrap();
            continue;
        }
        out.push_str(&format!(" {effect}"));
        let own = |name: &'static str| {
            name.split_once('/')
                .filter(|(of, _)| *of == effect)
                .map(|(_, own)| own)
        };
        for (name, value, default) in &values {
            if let Some(own) = own(name)
                && value.values().iter().any(|v| v != default)
            {
                write!(out, " {own} {}", shown(*value)).unwrap();
            }
        }
        for (name, center) in &centers {
            if let Some(own) = own(name)
                && **center != Animated::Fixed([0.0, 0.0])
            {
                write!(out, " {own} {}", shown(*center)).unwrap();
            }
        }
    }
    out
}

/// Settings that differ from the defaults, e.g. ` scale 0.3 opacity 0.9`.
fn settings(clip: &Clip) -> String {
    let mut out = String::new();
    if clip.is_sped() && !clip.is_frozen() {
        write!(out, " speed {}", shown(&clip.speed)).unwrap();
        if clip.plays_audio() && clip.pitch == crate::project::Pitch::Shift {
            out.push_str(" pitch shift");
        }
    }
    if clip.frames != crate::project::Frames::Nearest {
        write!(out, " frames {}", clip.frames.name()).unwrap();
    }
    if clip.changes_picture() {
        if let Some(key) = &clip.chroma_key {
            write!(out, " chroma_key {}", String::from(key.color)).unwrap();
        }
        if let Some(key) = &clip.luma_key {
            let keep = match key.keep {
                crate::project::LumaKeep::Bright => "bright",
                crate::project::LumaKeep::Dark => "dark",
            };
            write!(out, " luma_key keep {keep}").unwrap();
        }
        if let Some(matte) = &clip.matte {
            write!(out, " matte {} {}", matte.track_id, matte.from.name()).unwrap();
            if matte.invert {
                out.push_str(" inverted");
            }
        }
        if let Some(crop) = &clip.crop {
            write!(out, " crop {}", shown(crop)).unwrap();
        }
        if clip.fit != crate::Fit::Contain {
            write!(out, " fit {}", format!("{:?}", clip.fit).to_lowercase()).unwrap();
        }
        if !clip
            .scale
            .fixed()
            .is_some_and(crate::project::Scale::is_one)
        {
            write!(out, " scale {}", shown(&clip.scale)).unwrap();
        }
        if clip.position != Animated::Fixed([0.0, 0.0]) {
            write!(out, " position {}", shown(&clip.position)).unwrap();
        }
        if clip.anchor != Animated::Fixed([0.0, 0.0]) {
            write!(out, " anchor {}", shown(&clip.anchor)).unwrap();
        }
        if clip.opacity != Animated::Fixed(1.0) {
            write!(out, " opacity {}", shown(&clip.opacity)).unwrap();
        }
        if clip.radius != Animated::Fixed(0.0) {
            write!(out, " radius {}", shown(&clip.radius)).unwrap();
        }
        if clip.rotation != Animated::Fixed(0.0) {
            write!(out, " rotation {}", shown(&clip.rotation)).unwrap();
        }
        if let Some(shake) = &clip.shake {
            write!(out, " shake {}", shown(&shake.amount)).unwrap();
            for (name, value) in &shake.values()[1..] {
                if **value != Animated::Fixed(0.0) {
                    write!(out, " {name} {}", shown(*value)).unwrap();
                }
            }
            write!(out, " at {}Hz", shake.frequency).unwrap();
            if shake.seed != 0 {
                write!(out, " seed {}", shake.seed).unwrap();
            }
        }
        if let Some(blur) = &clip.motion_blur {
            write!(out, " motion_blur {}", shown(&blur.shutter)).unwrap();
            if clip.blurs_footage() {
                out.push_str(" footage");
            }
        }
        if let Some(mask) = &clip.mask {
            let kind = format!("{:?}", mask.kind).to_lowercase();
            let cut = if mask.invert { " inverted" } else { "" };
            write!(out, " mask {kind}{cut}").unwrap();
        }
        if clip.shadow.is_some() {
            out.push_str(" shadow");
        }
        for (name, value, neutral) in clip.grade.values() {
            if value.values().iter().any(|v| *v != neutral) {
                write!(out, " {name} {}", shown(value)).unwrap();
            }
        }
        let curves: Vec<String> = clip
            .grade
            .curves
            .all()
            .into_iter()
            .filter(|(_, curve)| {
                !curve
                    .values()
                    .iter()
                    .all(|points| crate::project::is_identity_curve(points))
            })
            .map(|(name, curve)| match curve.fixed() {
                Some(_) => name.to_string(),
                None => format!("{name} animated"),
            })
            .collect();
        if !curves.is_empty() {
            write!(out, " curves {}", curves.join("/")).unwrap();
        }
        if let Some(lut) = &clip.grade.lut {
            write!(out, " lut {}", lut.path).unwrap();
            if lut.intensity != Animated::Fixed(1.0) {
                write!(out, " at {}", shown(&lut.intensity)).unwrap();
            }
        }
        out.push_str(&effects(&clip.effects));
        if clip.blend != crate::project::BlendMode::Normal {
            write!(out, " blend {}", clip.blend.name()).unwrap();
        }
    }
    if clip.plays_audio() && clip.gain_db != Animated::Fixed(0.0) {
        match clip.gain_db.fixed() {
            Some(gain) => write!(out, " gain {gain:+.1}dB").unwrap(),
            None => out.push_str(" gain animated"),
        }
    }
    if clip.plays_audio() {
        let audio = &clip.audio;
        if let Some(stream) = audio.stream {
            write!(out, " stream {stream}").unwrap();
        }
        if audio.channels != crate::project::Channels::Stereo {
            write!(out, " channels {}", audio.channels.name()).unwrap();
        }
        out.push_str(&sound(audio.chain()));
        if audio.pan != Animated::Fixed(0.0) {
            write!(out, " pan {}", shown(&audio.pan)).unwrap();
        }
    }
    if clip.fade_in > 0 || clip.fade_out > 0 {
        write!(out, " fade {}/{} frames", clip.fade_in, clip.fade_out).unwrap();
    }
    out.push_str(&crossing(&clip.audio));
    if let Some(entering) = &clip.transition {
        write!(out, " {}", transition(entering)).unwrap();
    }
    if clip
        .media()
        .is_some_and(|media| media.picture.is_some() && !media.audio && !media.still)
    {
        out.push_str(" silent");
    }
    out
}

/// How the clip's sound crosses in apart from the picture, and the curve of
/// its fades: ` sound crossfade 0.020s`, ` sound leads 0.500s`, ` sound
/// trails 0.800s`, ` curve exp`.
fn crossing(audio: &crate::project::ClipAudio) -> String {
    let mut out = String::new();
    if audio.crossfade != 0.0 {
        write!(out, " sound crossfade {:.3}s", audio.crossfade).unwrap();
    }
    match audio.split {
        0.0 => {}
        lead if lead > 0.0 => write!(out, " sound leads {lead:.3}s").unwrap(),
        trail => write!(out, " sound trails {:.3}s", -trail).unwrap(),
    }
    if let Some(curve) = audio.curve {
        write!(out, " curve {}", curve.name()).unwrap();
    }
    out
}

/// `dissolve 0.500s in`, `wipe left 0.300s in`, `dip #000000 1.000s in`,
/// `spin -180° shutter 0.5 0.300s in`.
fn transition(entering: &Entering) -> String {
    use crate::project::Transition;
    let style = match &entering.style {
        Transition::Dissolve { .. } => "dissolve".to_string(),
        Transition::Dip { color, .. } => format!("dip {}", String::from(*color)),
        Transition::Wipe {
            direction,
            softness,
            ..
        } if *softness > 0.0 => format!(
            "wipe {} softness {softness}",
            format!("{direction:?}").to_lowercase()
        ),
        Transition::Wipe { direction, .. }
        | Transition::Slide { direction, .. }
        | Transition::Push { direction, .. }
        | Transition::Whip { direction, .. } => format!(
            "{} {}",
            entering.style.name(),
            format!("{direction:?}").to_lowercase()
        ),
        Transition::Zoom { zoom, .. } => format!("zoom {}", format!("{zoom:?}").to_lowercase()),
        Transition::Spin { angle, .. } => format!("spin {angle}°"),
    };
    let style = match entering.style.shutter() {
        Some(shutter) if shutter != crate::project::TRANSITION_SHUTTER => {
            format!("{style} shutter {shutter}")
        }
        _ => style,
    };
    format!("{style} {:.3}s in", entering.style.duration())
}

/// The channels, limiter and loudness target, e.g. ` mono, loudness -14
/// LUFS, limiter -1dB`.
fn mix(timeline: &Timeline) -> Option<String> {
    let mut parts = Vec::new();
    if timeline.channels != crate::project::AudioLayout::Stereo {
        parts.push(format!(" {}", timeline.channels.name()));
    }
    if let Some(target) = timeline.loudness {
        parts.push(format!(" loudness {target} LUFS"));
    }
    if let Some(limiter) = &timeline.limiter {
        parts.push(format!(" limiter {}dB", limiter.ceiling_db));
    }
    (!parts.is_empty()).then(|| parts.join(","))
}

/// The sound processing of a clip or track, e.g. ` denoise 0.5 highpass
/// 80Hz eq 2 bands gate -50dB compressor -20dB 3:1 reverb 0.6s mix 0.15`.
fn sound(chain: crate::project::Chain) -> String {
    let mut out = String::new();
    if let Some(denoise) = chain.denoise {
        write!(out, " denoise {}", denoise.amount).unwrap();
    }
    if let Some(cutoff) = chain.highpass {
        write!(out, " highpass {cutoff}Hz").unwrap();
    }
    if let Some(cutoff) = chain.lowpass {
        write!(out, " lowpass {cutoff}Hz").unwrap();
    }
    match chain.eq.len() {
        0 => {}
        1 => out.push_str(" eq 1 band"),
        n => write!(out, " eq {n} bands").unwrap(),
    }
    if let Some(gate) = chain.gate {
        write!(out, " gate {}dB", gate.threshold_db).unwrap();
    }
    if let Some(compressor) = chain.compressor {
        write!(
            out,
            " compressor {}dB {}:1",
            compressor.threshold_db, compressor.ratio
        )
        .unwrap();
    }
    if let Some(delay) = chain.delay {
        write!(out, " delay {}s mix {}", delay.time, delay.mix).unwrap();
        if delay.ping_pong {
            out.push_str(" ping-pong");
        }
    }
    if let Some(reverb) = chain.reverb {
        write!(out, " reverb {}s mix {}", reverb.decay, reverb.mix).unwrap();
    }
    out
}

/// ` duck under voice -12dB`, when the track ducks.
fn ducking(timeline: &Timeline, track: &Track) -> String {
    let Some(duck) = &track.duck else {
        return String::new();
    };
    let under: Vec<&str> = duck
        .under
        .iter()
        .map(|&index| timeline.tracks[index].id.as_str())
        .collect();
    format!(" duck under {} {}dB", under.join(","), duck.amount_db)
}

/// ` note "..."` when there is a note.
fn note(note: &Option<String>) -> String {
    note.as_ref()
        .map_or(String::new(), |note| format!(" note {note:?}"))
}

/// The output frame on screen at `seconds`.
fn frame_of(timeline: &Timeline, seconds: f64) -> i64 {
    Time::from_secs_f64(seconds).frame_index(timeline.fps)
}

/// `hook_end  4.200 note "hook ends"`, `b_roll  10.000-16.000`, `laugh
/// 2.500 on clip a (source 12.500)`, `gone  - on clip a (source 30.000),
/// not on the timeline: trimmed away from clip a`.
pub fn marker_line(placed: &Placed) -> String {
    marker_line_with(placed, "")
}

/// [`marker_line`] with `extra` right after its time.
pub fn marker_line_with(placed: &Placed, extra: &str) -> String {
    let when = match placed.times() {
        Some((start, end)) if placed.span => format!("{start:.3}-{end:.3}"),
        Some((start, _)) => format!("{start:.3}"),
        None => "-".into(),
    };
    let mut out = format!("{}  {when}{extra}", placed.id);
    let path = |last: &str| {
        placed
            .via
            .iter()
            .map(String::as_str)
            .chain([last])
            .collect::<Vec<_>>()
            .join("/")
    };
    match (&placed.clip, &placed.composition) {
        (Some(clip), _) => write!(
            out,
            " on clip {} (source {:.3})",
            path(clip),
            placed.source.unwrap_or_default()
        )
        .unwrap(),
        (None, Some(composition)) if !placed.via.is_empty() => write!(
            out,
            " in composition {composition} via {}",
            placed.via.join("/")
        )
        .unwrap(),
        (None, Some(composition)) => write!(out, " in composition {composition}").unwrap(),
        (None, None) => {}
    }
    if let Some(title) = &placed.chapter {
        write!(out, " chapter {title:?}").unwrap();
    }
    if let Some(why) = &placed.hidden {
        write!(out, ", not on the timeline: {why}").unwrap();
    }
    out + &note(&placed.note)
}

/// A `markers` block: those touching `within`, or all of them, hidden
/// ones included, when it is the whole timeline.
fn markers(out: &mut String, timeline: &Timeline, within: &Range<i64>, indent: &str) {
    let whole = *within == (0..timeline.frames);
    let shown: Vec<&Placed> = timeline
        .markers
        .iter()
        .filter(|placed| match placed.times() {
            None => whole,
            Some((start, end)) => {
                let (first, last) = (frame_of(timeline, start), frame_of(timeline, end));
                whole || (first < within.end && last.max(first + 1) > within.start)
            }
        })
        .collect();
    if shown.is_empty() {
        return;
    }
    writeln!(out, "{indent}markers").unwrap();
    for line in marker_lines(&shown) {
        writeln!(out, "{indent}  {line}").unwrap();
    }
}

/// How many markers in a row of one series (`bar_1`, `bar_2` …) are
/// written as one line.
const SERIES: usize = 4;

/// One line per marker, except that a series of [`SERIES`] or more that
/// only differ by number (`bar_2` … `bar_45`, as `mark_beats` makes them:
/// same prefix, same clip, no note) is one line where its first one would
/// be: `bar_2..bar_45  44 markers 3.000-89.000 on clip song`.
pub fn marker_lines(placed: &[&Placed]) -> Vec<String> {
    // What the markers of a series share.
    let series = |placed: &Placed| {
        let (prefix, number) = placed.id.rsplit_once('_')?;
        let plain = placed.note.is_none() && !placed.span && !number.is_empty();
        (plain && number.chars().all(|c| c.is_ascii_digit())).then(|| {
            (
                prefix.to_string(),
                placed.clip.clone(),
                placed.via.clone(),
                placed.hidden.is_some(),
            )
        })
    };
    let keys: Vec<_> = placed.iter().map(|p| series(p)).collect();
    let mut lines = Vec::new();
    let mut done = vec![false; placed.len()];
    for at in 0..placed.len() {
        if done[at] {
            continue;
        }
        let members: Vec<usize> = match &keys[at] {
            Some(key) => (at..placed.len())
                .filter(|&i| keys[i].as_ref() == Some(key))
                .collect(),
            None => vec![at],
        };
        if members.len() < SERIES {
            done[at] = true;
            lines.push(marker_line(placed[at]));
            continue;
        }
        members.iter().for_each(|&i| done[i] = true);
        let (first, last) = (placed[members[0]], placed[*members.last().unwrap()]);
        let when = match (first.times(), last.times()) {
            (Some((start, _)), Some((end, _))) => format!("{start:.3}-{end:.3}"),
            _ => "-".into(),
        };
        let mut line = format!(
            "{}..{}  {} markers {when}",
            first.id,
            last.id,
            members.len()
        );
        if let Some(clip) = &first.clip {
            let path: Vec<&str> = first
                .via
                .iter()
                .map(String::as_str)
                .chain([clip.as_str()])
                .collect();
            write!(line, " on clip {}", path.join("/")).unwrap();
        } else if let Some(composition) = &first.composition {
            write!(line, " in composition {composition}").unwrap();
        }
        if first.hidden.is_some() {
            line.push_str(", not on the timeline");
        }
        lines.push(line);
    }
    lines
}

/// Stretches of `frames` where no video clip shows a picture.
pub fn gaps(timeline: &Timeline, frames: Range<i64>) -> Vec<Range<i64>> {
    let mut covered: Vec<Range<i64>> = timeline
        .tracks
        .iter()
        // A matte's clips show only through the clips they are the matte of.
        .filter(|track| !track.matte)
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.shows_picture())
        .map(|clip| clip.start_frame..clip.end_frame)
        .collect();
    covered.sort_by_key(|range| range.start);
    let mut gaps = Vec::new();
    let mut at = frames.start;
    for range in covered {
        if range.start > at {
            gaps.push(at..range.start.min(frames.end));
        }
        at = at.max(range.end);
        if at >= frames.end {
            break;
        }
    }
    if at < frames.end {
        gaps.push(at..frames.end);
    }
    gaps.retain(|gap| gap.start < gap.end);
    gaps
}

/// The whole timeline, or only the clips that touch `frames`.
pub fn overview(timeline: &Timeline, frames: Option<Range<i64>>) -> String {
    let within = frames.clone().unwrap_or(0..timeline.frames);
    let mut out = format!(
        "{}x{} @ {} fps, {:.3}s ({} frames), {} tracks, {} clips\n",
        timeline.width,
        timeline.height,
        timeline.fps,
        seconds(timeline, timeline.frames),
        timeline.frames,
        timeline.tracks.len(),
        timeline.clip_count()
    );
    if let Some(text) = &timeline.note {
        writeln!(out, "note {text:?}").unwrap();
    }
    let tags = (timeline.metadata.as_ref()).map_or_else(Vec::new, |metadata| metadata.tags());
    if !tags.is_empty() {
        let tags: Vec<String> = (tags.iter())
            .map(|(name, value)| format!("{name} {value:?}"))
            .collect();
        writeln!(out, "metadata {}", tags.join(", ")).unwrap();
    }
    if let Some(mix) = mix(timeline) {
        writeln!(out, "mix{mix}").unwrap();
    }
    if frames.is_some() {
        writeln!(
            out,
            "showing {:.3}-{:.3}",
            seconds(timeline, within.start),
            seconds(timeline, within.end)
        )
        .unwrap();
    }
    tracks(&mut out, timeline, &within, "");
    markers(&mut out, timeline, &within, "");
    if timeline
        .tracks
        .iter()
        .any(|track| track.kind == TrackKind::Video)
    {
        for gap in gaps(timeline, within) {
            writeln!(
                out,
                "gap  {:.3}-{:.3}  no picture",
                seconds(timeline, gap.start),
                seconds(timeline, gap.end)
            )
            .unwrap();
        }
    }
    // Each composition once, in its own time, however many clips play it.
    for (id, composition) in &timeline.compositions {
        writeln!(
            out,
            "composition {id}  {:.3}s ({} frames){}",
            seconds(composition, composition.frames),
            composition.frames,
            note(&composition.note)
        )
        .unwrap();
        tracks(&mut out, composition, &(0..composition.frames), "  ");
        markers(&mut out, composition, &(0..composition.frames), "  ");
    }
    out
}

/// One line per track and per clip that touches `within`.
fn tracks(out: &mut String, timeline: &Timeline, within: &Range<i64>, indent: &str) {
    for track in &timeline.tracks {
        writeln!(
            out,
            "{indent}{} {}{}{}{}{}",
            track.id,
            kind(track),
            match track.matte {
                true => " matte",
                false => "",
            },
            sound(track.audio.chain())
                + &match track.audio.crossfade {
                    0.0 => String::new(),
                    seconds => format!(" crossfade {seconds:.3}s at cuts"),
                },
            ducking(timeline, track),
            note(&track.note)
        )
        .unwrap();
        for clip in track
            .clips
            .iter()
            .filter(|clip| clip.start_frame < within.end && clip.end_frame > within.start)
        {
            let (start, end) = (
                seconds(timeline, clip.start_frame),
                seconds(timeline, clip.end_frame),
            );
            writeln!(
                out,
                "{indent}  {}  {start:.3}-{end:.3}  {}{}{}",
                clip.id,
                source(timeline, clip),
                settings(clip),
                note(&clip.note)
            )
            .unwrap();
        }
    }
}

/// What plays at one instant.
pub fn at(timeline: &Timeline, frame: i64) -> String {
    let mut out = format!(
        "at {:.3}s (frame {frame} of {})\n",
        seconds(timeline, frame),
        timeline.frames
    );
    if !playing(&mut out, timeline, frame, "") {
        out.push_str("nothing plays here\n");
    }
    let here: Vec<String> = timeline
        .markers
        .iter()
        .filter_map(|placed| {
            let (start, end) = placed.times()?;
            let (first, last) = (frame_of(timeline, start), frame_of(timeline, end));
            let inside = match placed.span {
                true => first <= frame && frame < last.max(first + 1),
                false => first == frame,
            };
            inside.then(|| marker_line(placed))
        })
        .collect();
    for line in here {
        writeln!(out, "marker  {line}").unwrap();
    }
    out
}

/// One line per clip playing at `frame`, and under a clip that plays a
/// composition, what plays inside it. Whether there was any.
fn playing(out: &mut String, timeline: &Timeline, frame: i64, indent: &str) -> bool {
    let fps = timeline.fps;
    let mut any = false;
    for track in &timeline.tracks {
        let Some(now) = track.playing(frame) else {
            continue;
        };
        if let Playing::Transition {
            from,
            to,
            entering,
            step,
        } = now
        {
            writeln!(
                out,
                "{indent}{}  {} -> {}  {} {:.0}% ({} of {} frames)",
                track.id,
                from.1.id,
                to.1.id,
                entering.style.name(),
                entering.progress(step) * 100.0,
                step + 1,
                entering.frames()
            )
            .unwrap();
        }
        for (_, clip) in now.clips() {
            let shown = match &clip.source {
                Source::Media(media) if !media.still => format!(
                    "{} @ {:.3}s",
                    media.asset,
                    clip.source_time(frame, fps).as_secs_f64()
                ),
                Source::Composition(nested) => format!(
                    "composition {} @ {:.3}s",
                    nested.id,
                    seconds(timeline, nested.frame_at(frame, clip.start_frame))
                ),
                _ => source(timeline, clip),
            };
            // Animated settings are also reported as they are at this instant.
            let mut now = String::new();
            let local = clip.local_seconds(frame, fps);
            if let (None, Some(speed)) = (clip.speed.fixed(), clip.speed.at(local)) {
                write!(now, " speed={speed:.3}").unwrap();
            }
            if clip.changes_picture() {
                if let (None, Some(scale)) = (clip.scale.fixed(), clip.scale.at(local)) {
                    match scale {
                        crate::project::Scale::Uniform(s) => write!(now, " scale={s:.3}").unwrap(),
                        crate::project::Scale::Pair([sx, sy]) => {
                            write!(now, " scale={sx:.3},{sy:.3}").unwrap()
                        }
                    }
                }
                if let (None, Some([x, y])) = (clip.position.fixed(), clip.position.at(local)) {
                    write!(now, " position={x:.3},{y:.3}").unwrap();
                }
                if let (None, Some([x, y])) = (clip.anchor.fixed(), clip.anchor.at(local)) {
                    write!(now, " anchor={x:.3},{y:.3}").unwrap();
                }
                if let Some((None, Some(crop))) = clip
                    .crop
                    .as_ref()
                    .map(|crop| (crop.fixed(), crop.at(local)))
                {
                    let crop: Vec<String> = crop.iter().map(|v| format!("{v:.3}")).collect();
                    write!(now, " crop={}", crop.join(",")).unwrap();
                }
                if let (None, Some(radius)) = (clip.radius.fixed(), clip.radius.at(local)) {
                    write!(now, " radius={radius:.3}").unwrap();
                }
                let tint = match &clip.source {
                    Source::Text { text, .. } => Some(&text.color),
                    Source::Shape(shape) => Some(&shape.color),
                    Source::Visualizer(visualizer) => Some(&visualizer.look.color),
                    Source::Scene(_)
                    | Source::Media(_)
                    | Source::Composition(_)
                    | Source::Adjustment => None,
                };
                if let Some((None, Some(tint))) = tint.map(|tint| (tint.fixed(), tint.at(local))) {
                    write!(now, " color={}", String::from(tint)).unwrap();
                }
                if clip.opacity.fixed().is_none() || clip.fade_in > 0 || clip.fade_out > 0 {
                    write!(now, " opacity={:.3}", clip.opacity_at(frame, fps)).unwrap();
                }
            }
            writeln!(
                out,
                "{indent}{}  {}  {shown}{}{now}",
                track.id,
                clip.id,
                settings(clip)
            )
            .unwrap();
            any = true;
            if let Some((nested, inside)) = clip.nested(frame) {
                playing(out, &nested.timeline, inside, &format!("{indent}  "));
            }
        }
    }
    any
}

/// Everything about one clip, including how far it could be extended.
pub fn clip(timeline: &Timeline, id: &str) -> Option<String> {
    fn find<'t>(timeline: &'t Timeline, id: &str) -> Option<(&'t Track, &'t Clip)> {
        timeline.tracks.iter().find_map(|track| {
            track
                .clips
                .iter()
                .find(|clip| clip.id == id)
                .map(|clip| (track, clip))
        })
    }
    // On the project's own tracks, or inside one of its compositions,
    // where times are the composition's.
    let ((track, clip), inside) = find(timeline, id).map(|found| (found, None)).or_else(|| {
        timeline
            .compositions
            .iter()
            .find_map(|(name, composition)| Some((find(composition, id)?, Some(name))))
    })?;
    let fps = timeline.fps;
    let length = fps.frame_time(clip.end_frame) - fps.frame_time(clip.start_frame);
    let neighbours =
        |found: Option<&Clip>| found.map_or("none".to_string(), |clip| clip.id.clone());
    let index = track.clips.iter().position(|other| other.id == id).unwrap();
    let (start, end) = (
        seconds(timeline, clip.start_frame),
        seconds(timeline, clip.end_frame),
    );
    let mut out = String::new();
    match inside {
        Some(composition) => writeln!(
            out,
            "{}  on {} ({}) of composition {composition}",
            clip.id,
            track.id,
            kind(track)
        ),
        None => writeln!(out, "{}  on {} ({})", clip.id, track.id, kind(track)),
    }
    .unwrap();
    writeln!(
        out,
        "timeline  {start:.3}-{end:.3}  ({:.3}s, frames {}-{})",
        length.as_secs_f64(),
        clip.start_frame,
        clip.end_frame
    )
    .unwrap();
    match &clip.source {
        Source::Media(media) if media.still => {
            writeln!(out, "source    {} (still image)", media.asset).unwrap()
        }
        Source::Media(media) if media.looped => {
            let played = clip.source_span(length).as_secs_f64();
            let total = media.source_duration.as_secs_f64();
            writeln!(
                out,
                "source    {} looped from {:.3}{}: {played:.3}s of source, {:.1} passes of its {total:.3}s",
                media.asset,
                media.source_in.as_secs_f64(),
                match clip.reversed() {
                    true => ", backwards",
                    false => "",
                },
                played / total.max(f64::EPSILON)
            )
            .unwrap();
            writeln!(out, "handles   unlimited (it loops); no sound").unwrap();
        }
        Source::Media(media) if clip.reversed() => {
            let source_out = media.source_in + clip.source_span(length);
            let after = Time((media.source_duration - source_out).0.max(0));
            let (from, to, total) = (
                media.source_in.as_secs_f64(),
                source_out.as_secs_f64(),
                media.source_duration.as_secs_f64(),
            );
            writeln!(
                out,
                "source    {} {from:.3}-{to:.3} of {total:.3}s, played backwards from {to:.3} to {from:.3}",
                media.asset
            )
            .unwrap();
            // Its start goes on into the source above that stretch, its end
            // into the source below `in`.
            let (at_start, at_end) = clip.spare(fps);
            let pace = match clip.speed.fixed() {
                Some(speed) => format!("at speed {speed}"),
                None => "along the speed ramp".to_string(),
            };
            writeln!(
                out,
                "handles   {:.3}s after it at the clip's start, {from:.3}s before it at its end; {pace} that is {:.3}s and {:.3}s of timeline",
                after.as_secs_f64(),
                at_start.unwrap_or(0.0),
                at_end.unwrap_or(0.0)
            )
            .unwrap();
        }
        Source::Media(media) => {
            let source_out = media.source_in + clip.source_span(length);
            let after = Time((media.source_duration - source_out).0.max(0));
            let (from, to, total) = (
                media.source_in.as_secs_f64(),
                source_out.as_secs_f64(),
                media.source_duration.as_secs_f64(),
            );
            writeln!(
                out,
                "source    {} {from:.3}-{to:.3} of {total:.3}s",
                media.asset
            )
            .unwrap();
            match clip.speed.fixed() {
                Some(0.0) => writeln!(out, "handles   unlimited (freeze frame of {from:.3}s)").unwrap(),
                Some(1.0) => writeln!(
                    out,
                    "handles   {from:.3}s before, {:.3}s after",
                    after.as_secs_f64()
                )
                .unwrap(),
                // Spare source is played at the clip's speed when it is extended.
                Some(speed) => writeln!(
                    out,
                    "handles   {from:.3}s before, {:.3}s after; at speed {speed} that is {:.3}s and {:.3}s of timeline",
                    after.as_secs_f64(),
                    from / speed,
                    after.as_secs_f64() / speed
                )
                .unwrap(),
                None => {
                    let (before, later) = clip.spare(fps);
                    writeln!(
                        out,
                        "handles   {from:.3}s before, {:.3}s after; along the speed ramp that is {:.3}s and {:.3}s of timeline",
                        after.as_secs_f64(),
                        before.unwrap_or(0.0),
                        later.unwrap_or(0.0)
                    )
                    .unwrap()
                }
            }
        }
        Source::Text { text, .. } => {
            write!(out, "text      {:?} size {}", text.content, text.size).unwrap();
            match &text.style {
                Some(style) => writeln!(out, " style {style}").unwrap(),
                None => writeln!(out).unwrap(),
            }
            if let Some(shown) = number_shown(text) {
                writeln!(out, "number    {shown}").unwrap();
            }
            if let Some(look) = typography(text) {
                writeln!(out, "type      {look}").unwrap();
            }
            for word in &text.words {
                let line = match (word.start, word.end) {
                    (Some(start), Some(end)) => format!("{start:.3}-{end:.3}  {}", word_look(word)),
                    _ => word_look(word),
                };
                writeln!(out, "word      {line}").unwrap();
            }
            if let Some(karaoke) = &text.karaoke {
                writeln!(out, "karaoke   {}", karaoke_summary(karaoke)).unwrap();
            }
        }
        Source::Scene(s) => writeln!(out, "scene     {} objects", s.scene.objects.len()).unwrap(),
        Source::Shape(shape) => writeln!(out, "shape     {}", shape_summary(shape)).unwrap(),
        Source::Visualizer(visualizer) => {
            writeln!(out, "visualizer {}", visualizer_summary(&visualizer.look)).unwrap()
        }
        Source::Composition(nested) => {
            let (before, after) = clip.spare(fps);
            writeln!(
                out,
                "source    {} of {:.3}s",
                source(timeline, clip),
                seconds(timeline, nested.timeline.frames)
            )
            .unwrap();
            writeln!(
                out,
                "handles   {:.3}s before, {:.3}s after",
                before.unwrap_or(0.0),
                after.unwrap_or(0.0)
            )
            .unwrap();
        }
        Source::Adjustment => writeln!(out, "adjusts   what the tracks beneath it show").unwrap(),
    }
    match clip.media().and_then(|media| media.picture) {
        Some((width, height)) => {
            writeln!(out, "picture   {width}x{height}{}", settings(clip)).unwrap()
        }
        None => writeln!(out, "settings {}", settings(clip)).unwrap(),
    }
    for line in animations(clip) {
        writeln!(out, "keys      {line}").unwrap();
    }
    if let Some(entering) = &clip.transition {
        writeln!(
            out,
            "enters    {}, frames {}-{} around its start",
            transition(entering),
            clip.start_frame - entering.before,
            clip.start_frame + entering.after
        )
        .unwrap();
    }
    if let Some(entering) = track
        .clips
        .get(index + 1)
        .and_then(|next| next.transition.as_ref())
    {
        writeln!(
            out,
            "leaves    {}, playing {} frames past its end",
            transition(entering).replace(" in", " out"),
            entering.after
        )
        .unwrap();
    }
    if let Some(text) = &clip.note {
        writeln!(out, "note      {text:?}").unwrap();
    }
    let own = match inside {
        Some(name) => &timeline.compositions[name],
        None => timeline,
    };
    for placed in own
        .markers
        .iter()
        .filter(|placed| placed.clip.as_deref() == Some(id) && placed.via.is_empty())
    {
        writeln!(out, "marker    {}", marker_line(placed)).unwrap();
    }
    let previous = neighbours(index.checked_sub(1).and_then(|i| track.clips.get(i)));
    writeln!(
        out,
        "previous  {previous}, next {}",
        neighbours(track.clips.get(index + 1))
    )
    .unwrap();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn montage_transitions_say_their_way_and_a_shutter_that_is_not_the_default() {
        let line = |style: &str| {
            let json = format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "a", "shape": {{"size": [1, 1]}}, "start": 0, "duration": 2}},
                        {{"id": "b", "shape": {{"size": [1, 1]}}, "start": 2, "duration": 2, "transition": {style}}}]}}]}}"#
            );
            let project = crate::Project::parse(&json).unwrap();
            let timeline =
                crate::resolve(&project, std::path::Path::new("."), &mut |_| unreachable!())
                    .unwrap();
            transition(timeline.tracks[0].clips[1].transition.as_ref().unwrap())
        };
        assert_eq!(
            line(r#"{"kind": "zoom", "duration": 0.3}"#),
            "zoom in 0.300s in"
        );
        assert_eq!(
            line(r#"{"kind": "zoom", "duration": 0.3, "zoom": "out", "shutter": 0.5}"#),
            "zoom out shutter 0.5 0.300s in"
        );
        assert_eq!(
            line(r#"{"kind": "whip", "duration": 0.4, "direction": "up"}"#),
            "whip up 0.400s in"
        );
        assert_eq!(
            line(r#"{"kind": "spin", "duration": 0.4, "angle": -180}"#),
            "spin -180° 0.400s in"
        );
        assert_eq!(
            line(r#"{"kind": "spin", "duration": 0.4}"#),
            "spin 360° 0.400s in"
        );
    }
}
