//! Checks of what text and shape clips draw.

use super::ClipAt;
use crate::project::{self, Animated, Shape, ShapeKind, Text};
use crate::timeline::Issue;

/// Problems with a shape clip's shape.
pub(in crate::timeline) fn shape_issues(shape: &Shape, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut push = |code: &'static str, field: &str, message: &str, hint: Option<&str>| {
        let issue = at.issue(code, &format!("shape/{field}"), message);
        issues.push(match hint {
            None => issue,
            Some(hint) => issue.hint(hint),
        });
    };
    let stroked = matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow);
    if stroked {
        let inside = |point: &[f64; 2]| point.iter().all(|v| v.is_finite() && v.abs() <= 2.0);
        if !(2..=1000).contains(&shape.points.len()) || !shape.points.iter().all(inside) {
            push(
                "invalid_value",
                "points",
                "a line or an arrow needs 2 to 1000 points, each coordinate between -2 and 2",
                Some(r#""points": [[-0.5, 0], [0.5, 0]] crosses the middle half of the canvas"#),
            );
        }
        if let Some(problem) = shape.width.problem() {
            push(
                "invalid_animation",
                "width",
                &format!("shape width {problem}"),
                None,
            );
        } else {
            let ok = match &shape.width {
                Animated::Fixed(w) => *w > 0.0 && *w <= 1.0,
                Animated::Keys(_) => {
                    let vals = shape.width.values();
                    vals.iter().all(|w| (0.0..=1.0).contains(w)) && vals.iter().any(|w| *w > 0.0)
                }
            };
            if !ok {
                push(
                    "invalid_value",
                    "width",
                    "shape width must be above 0 and at most 1",
                    None,
                );
            }
        }
        if shape.size != Animated::Fixed([0.0, 0.0]) {
            push(
                "invalid_value",
                "size",
                "a line or an arrow has no size",
                Some("it goes through its points, and shape.width sets its thickness"),
            );
        }
    } else {
        if let Some(problem) = shape.size.problem() {
            push(
                "invalid_animation",
                "size",
                &format!("shape size {problem}"),
                None,
            );
        } else {
            let ok = match &shape.size {
                Animated::Fixed(size) => size.iter().all(|side| *side > 0.0 && *side <= 4.0),
                Animated::Keys(_) => {
                    let vals = shape.size.values();
                    vals.iter()
                        .all(|s| s.iter().all(|side| (0.0..=4.0).contains(side)))
                        && vals.iter().any(|s| s[0] > 0.0 && s[1] > 0.0)
                }
            };
            if !ok {
                push(
                    "invalid_value",
                    "size",
                    &format!(
                        "shape size is {:?}, each side must be above 0 and at most 4",
                        shape.size
                    ),
                    None,
                );
            }
        }
        if !shape.points.is_empty() {
            push(
                "invalid_value",
                "points",
                "points apply only to a line or an arrow",
                Some(r#"set "kind": "line" or "arrow""#),
            );
        }
    }
    if shape.marker_radius != 0.0
        && (shape.kind != ShapeKind::Line || !(0.0..=0.25).contains(&shape.marker_radius))
    {
        push(
            "invalid_value",
            "marker_radius",
            "use a line and a radius from 0 to 0.25",
            None,
        );
    }
    if let Some(target) = &shape.morph_to {
        if let Some(from) = shape.path.as_deref() {
            if let Some(problem) = crate::path::problem(target, shape.view).or_else(|| {
                if shape.morph_auto {
                    let mut a = crate::path::parse(from).ok()?;
                    let mut b = crate::path::parse(target).ok()?;
                    crate::path::match_contours(&mut a, &mut b).err()
                } else {
                    crate::path::compatible(from, target).err()
                }
            }) {
                push("invalid_value", "morph_to", &problem, None);
            }
        } else {
            push("invalid_value", "morph_to", "requires a path", None);
        }
    } else if shape.morph_auto || shape.morph.fixed() != Some(0.0) {
        push("invalid_value", "morph", "requires morph_to", None);
    }
    if let Some(problem) = shape.morph.problem() {
        push("invalid_animation", "morph", problem, None);
    } else if !shape.morph.values().iter().all(|x| (0.0..=1.0).contains(x)) {
        push("invalid_value", "morph", "use a fraction from 0 to 1", None);
    }
    match (&shape.path, shape.kind == ShapeKind::Path) {
        (Some(data), true) => {
            if let Some(problem) = crate::path::problem(data, shape.view) {
                push(
                    "invalid_value",
                    "path",
                    &format!("the path {problem}"),
                    None,
                );
            }
        }
        (None, true) => push(
            "invalid_value",
            "path",
            "a path shape needs a path",
            Some(r#"SVG path data: "path": "M 0 0 L 10 0 L 5 8 Z""#),
        ),
        (Some(_), false) => push(
            "invalid_value",
            "path",
            "a path applies only to a path shape",
            Some(r#"set "kind": "path""#),
        ),
        (None, false) => {}
    }
    if let Some(problem) = shape.radius.problem() {
        push(
            "invalid_animation",
            "radius",
            &format!("shape radius {problem}"),
            None,
        );
    } else if !shape
        .radius
        .values()
        .iter()
        .all(|v| (0.0..=4.0).contains(v))
    {
        push(
            "invalid_value",
            "radius",
            "shape radius must be between 0 and 4",
            None,
        );
    }
    if let Some(problem) = shape.outline.problem() {
        push(
            "invalid_animation",
            "outline",
            &format!("shape outline {problem}"),
            None,
        );
    } else if !shape
        .outline
        .values()
        .iter()
        .all(|v| (0.0..=1.0).contains(v))
    {
        push(
            "invalid_value",
            "outline",
            "shape outline must be between 0 and 1",
            None,
        );
    }
    if let Some(problem) = shape.fill_opacity.problem() {
        push(
            "invalid_animation",
            "fill_opacity",
            &format!("shape fill_opacity {problem}"),
            None,
        );
    } else if !shape
        .fill_opacity
        .values()
        .iter()
        .all(|v| (0.0..=1.0).contains(v))
    {
        push(
            "invalid_value",
            "fill_opacity",
            "shape fill_opacity must be between 0 and 1",
            None,
        );
    }
    for (field, value) in [
        ("trim_start", &shape.trim_start),
        ("trim_end", &shape.trim_end),
    ] {
        if let Some(problem) = value.problem() {
            push(
                "invalid_animation",
                field,
                &format!("shape {field} {problem}"),
                None,
            );
        } else if !value.values().iter().all(|v| (0.0..=1.0).contains(v)) {
            push(
                "invalid_value",
                field,
                &format!("shape {field} must be between 0 and 1"),
                None,
            );
        }
    }
    if let Some(problem) = shape.trim_offset.problem() {
        push(
            "invalid_animation",
            "trim_offset",
            &format!("shape trim_offset {problem}"),
            None,
        );
    } else if !shape.trim_offset.values().iter().all(|v| v.is_finite()) {
        push(
            "invalid_value",
            "trim_offset",
            "shape trim_offset must be a finite number",
            None,
        );
    }
    if !stroked && shape.has_trim() && shape.outline.fixed() == Some(0.0) {
        let field = if shape.trim_end != Animated::Fixed(1.0) {
            "trim_end"
        } else if shape.trim_start != Animated::Fixed(0.0) {
            "trim_start"
        } else {
            "trim_offset"
        };
        push(
            "invalid_value",
            field,
            "trim on a closed shape requires an outline",
            Some(r#"set "outline": 0.01 (and "fill_opacity": 0 for an outline-only shape)"#),
        );
    }
    let pointed = matches!(shape.kind, ShapeKind::Polygon | ShapeKind::Star);
    match shape.sides {
        Some(sides) if pointed && !(3..=100).contains(&sides) => push(
            "invalid_value",
            "sides",
            &format!("shape sides is {sides}, must be between 3 and 100"),
            None,
        ),
        Some(_) if !pointed => push(
            "invalid_value",
            "sides",
            "sides apply only to a polygon or a star",
            Some(r#"set "kind": "polygon" or "star""#),
        ),
        _ => {}
    }
    match shape.inner {
        Some(inner) if shape.kind == ShapeKind::Star && !(inner > 0.0 && inner < 1.0) => push(
            "invalid_value",
            "inner",
            &format!("shape inner is {inner}, must be above 0 and below 1"),
            Some("0.4 is a classic star; smaller is spikier"),
        ),
        Some(_) if shape.kind != ShapeKind::Star => push(
            "invalid_value",
            "inner",
            "inner applies only to a star",
            Some(r#"set "kind": "star""#),
        ),
        _ => {}
    }
    if let Some(gradient) = &shape.gradient {
        if shape.has_color() {
            issues.push(
                at.issue(
                    "color_and_gradient",
                    "shape/gradient",
                    "a shape has a color or a gradient, not both",
                )
                .hint("remove shape.color, or put the color in the gradient's stops"),
            );
        }
        issues.extend(gradient_issues(
            gradient,
            &format!("{}/shape/gradient", at.path),
            &format!("clip {}", at.id),
        ));
    }
    issues
}

/// Problems with a text clip's text, once its params are filled in.
pub(in crate::timeline) fn text_issues(
    text: &Text,
    clip: &project::Clip,
    at: ClipAt,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    if text.number.is_none() && text.shown().trim().is_empty() {
        issues.push(at.issue("invalid_value", "text/content", "text is empty"));
    }
    words_issues(text, clip, at.path, &mut issues);
    if let Some(number) = &text.number {
        number_issues(text, number, at, &mut issues);
    }
    let (path, who) = (format!("{}/text", at.path), format!("clip {}", at.id));
    issues.extend(look_issues(text, &path, &who));
    if let Some(animate) = text.animation() {
        animate_issues(text, animate, clip, at, &mut issues);
    }
    if let Some(part) = text
        .highlight
        .as_ref()
        .filter(|part| !text.content.contains(part.as_str()))
    {
        issues.push(
            at.issue(
                "invalid_value",
                "text/highlight",
                format!("highlight {part:?} is not part of the text"),
            )
            .hint("it must match the content exactly, including case and accents"),
        );
    }
    issues
}

/// What is wrong with the `animate` of a text clip.
fn animate_issues(
    text: &Text,
    animate: &project::TextAnimate,
    clip: &project::Clip,
    at: ClipAt,
    issues: &mut Vec<Issue>,
) {
    if !text.words.is_empty() {
        issues.push(
            at.issue(
                "animate_with_words",
                "text/animate",
                "animate and words cannot be used together",
            )
            .hint(r#"a caption's words come in with karaoke, as in "karaoke": {"entrance": "pop"}; or remove words"#),
        );
    }
    if text.number.is_some() {
        issues.push(
            at.issue(
                "animate_with_number",
                "text/animate",
                "animate and number cannot be used together",
            )
            .hint("bring the number in with the clip's own keyframes (opacity, position, scale), or show the text around it in a clip of its own"),
        );
    }
    let (enter, out) = animate.durations();
    if enter + out > clip.duration + 1e-9 {
        issues.push(
            at.issue(
                "animate_too_long",
                "text/animate",
                format!(
                    "its entrance ({enter}s) and exit ({out}s) take longer than the clip ({}s)",
                    clip.duration
                ),
            )
            .hint("shorten animate.in.duration or animate.out.duration, or lengthen the clip"),
        );
    }
}

/// What is wrong with the numbers of an `animate`, of the text or style at
/// JSON pointer `path`, said of `who`.
fn animate_value_issues(animate: &project::TextAnimate, path: &str, who: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    if let Some(w) = &animate.wave {
        for (key, valid) in [
            ("period", (0.001..=3600.).contains(&w.period)),
            ("delay", (-60.0..=60.).contains(&w.delay)),
            ("offset", w.offset.iter().all(|x| x.abs() <= 4.)),
            ("rotation", w.rotation.abs() <= 360.),
            ("scale", (0.0..=1.).contains(&w.scale)),
        ] {
            if !valid {
                issues.push(Issue::new(
                    "invalid_value",
                    format!("{path}/animate/wave/{key}"),
                    format!("{who}: invalid wave {key}"),
                ));
            }
        }
    }
    if animate.cursor
        && !animate.enter.as_ref().is_some_and(|r| {
            let m = r.moves();
            m.by == project::Unit::Letter
                && m.stagger == 1.0
                && m.opacity == 0.0
                && m.order.unwrap_or(project::Order::Forward) == project::Order::Forward
        })
    {
        issues.push(Issue::new(
            "invalid_value",
            format!("{path}/animate/cursor"),
            format!("{who}: cursor requires a forward typewriter entrance"),
        ));
    }
    for (name, reveal) in [("in", &animate.enter), ("out", &animate.out)] {
        if let Some((field, message)) = reveal.as_ref().and_then(|r| r.problem()) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/animate/{name}/{field}"),
                    format!("{who}: {name} {message}"),
                )
                .hint(r#"see "Animating text" in docs/text-and-captions.md"#),
            );
        }
    }
    issues
}

/// What is wrong with the `number` of a text clip.
fn number_issues(text: &Text, number: &project::Number, at: ClipAt, issues: &mut Vec<Issue>) {
    if let Some((field, message)) = number.problem() {
        issues.push(at.issue("invalid_value", &format!("text/number/{field}"), message));
    }
    if text.is_timed() {
        issues.push(
            at.issue(
                "number_with_words",
                "text/number",
                "a number and words said at times (a caption) cannot be used together",
            )
            .hint("show the number in a text clip of its own, next to the caption; words without times, to style the number, are fine"),
        );
    } else if let Some(index) = text.word_cutting_number() {
        issues.push(
            at.issue(
                "invalid_value",
                &format!("text/words/{index}/text"),
                format!(
                    "word {index} {:?} holds part of {{#}} but not all of it",
                    text.words[index].text
                ),
            )
            .hint(
                r#"a word styles the number when it holds the whole {#}, as in {"text": "{#}%"}"#,
            ),
        );
    } else if !text.shown().is_empty() && !text.shown().contains(project::PLACEHOLDER) {
        issues.push(
            at.issue(
                "invalid_value",
                "text/content",
                format!("content {:?} has no {{#}} for its number", text.shown()),
            )
            .hint(r#"write {#} where the number goes, as in "{#} users", or leave content out to show the number alone"#),
        );
    }
}

/// What is wrong with the `words` and `karaoke` of a text clip.
fn words_issues(text: &Text, clip: &project::Clip, path: &str, issues: &mut Vec<Issue>) {
    let id = &clip.id;
    let at = |index: usize, field: &str| match field {
        "" => format!("{path}/text/words/{index}"),
        field => format!("{path}/text/words/{index}/{field}"),
    };
    if text.highlight.is_some() && !text.words.is_empty() {
        issues.push(
            Issue::new(
                "highlight_with_words",
                format!("{path}/text/highlight"),
                format!("clip {id}: highlight and words cannot be used together"),
            )
            .hint(r##"give that word its own color in words instead: {"text": "...", "color": "#ffd400"}"##),
        );
    }
    for (index, word) in text.words.iter().enumerate() {
        if word.text.trim().is_empty() {
            issues.push(Issue::new(
                "invalid_value",
                at(index, "text"),
                format!("clip {id}: word {index} has no text"),
            ));
        }
        if !(0.25..=4.0).contains(&word.size) {
            issues.push(Issue::new(
                "invalid_value",
                at(index, "size"),
                format!(
                    "clip {id}: word {index} size is {}, must be from 0.25 to 4 (a multiple of the text's size)",
                    word.size
                ),
            ));
        }
    }
    if text.words.iter().all(|word| !word.text.trim().is_empty())
        && let Err(index) = text.word_ranges()
    {
        issues.push(
            Issue::new(
                "words_mismatch",
                at(index, "text"),
                format!(
                    "clip {id}: word {index} {:?} is not in the text after the words before it",
                    text.words[index].text.trim()
                ),
            )
            .hint("words must appear in content in order, matched exactly (case, accents and punctuation); or leave content out to show the words themselves"),
        );
    }

    let timed = text.is_timed();
    if timed {
        let mut previous: Option<(usize, f64)> = None;
        for (index, word) in text.words.iter().enumerate() {
            let (Some(start), Some(end)) = (word.start, word.end) else {
                issues.push(
                    Issue::new(
                        "word_times_missing",
                        at(index, ""),
                        format!("clip {id}: word {index} has no start and end, unlike other words of the clip"),
                    )
                    .hint("give every word both start and end, or none of them"),
                );
                previous = None;
                continue;
            };
            if !(start.is_finite() && end.is_finite()) || end < start {
                issues.push(Issue::new(
                    "invalid_value",
                    at(index, "end"),
                    format!(
                        "clip {id}: word {index} must end at or after it starts ({start} to {end})"
                    ),
                ));
                continue;
            }
            if let Some((before, before_end)) = previous
                && start < before_end - 1e-6
            {
                issues.push(
                    Issue::new(
                        "words_out_of_order",
                        at(index, "start"),
                        format!("clip {id}: word {index} starts at {start}, before word {before} ends at {before_end}"),
                    )
                    .hint("words are said one after the other, in the order of the text: sort them and end each one at or before the next starts"),
                );
            }
            // A word that ends a little after the clip (as after a trim) is
            // fine; one that is not in it at all is a mistake.
            if start >= clip.duration || (end <= 0.0 && start < 0.0) {
                issues.push(
                    Issue::new(
                        "word_outside_clip",
                        at(index, ""),
                        format!(
                            "clip {id}: word {index} is said at {start}-{end}s, outside the clip (0-{}s)",
                            clip.duration
                        ),
                    )
                    .hint("word times are seconds from the start of the clip; remove the word or lengthen the clip"),
                );
            }
            previous = Some((index, end));
        }
    } else if text.words.iter().any(|word| word.end.is_some()) {
        let index = text
            .words
            .iter()
            .position(|word| word.end.is_some())
            .unwrap();
        issues.push(
            Issue::new(
                "word_times_missing",
                at(index, "start"),
                format!("clip {id}: word {index} has an end but no start"),
            )
            .hint("give every word both start and end, or none of them"),
        );
    }

    let Some(karaoke) = &text.karaoke else {
        return;
    };
    if !timed {
        issues.push(
            Issue::new(
                "missing_word_times",
                format!("{path}/text/karaoke"),
                format!("clip {id}: karaoke needs words with start and end times"),
            )
            .hint(r#"list the words with when they are said: "words": [{"text": "Hello", "start": 0, "end": 0.4}, ...], as `dukcut subtitles --words` writes them"#),
        );
    }
    issues.extend(karaoke_issues(
        karaoke,
        &format!("{path}/text"),
        &format!("clip {id}"),
    ));
}

/// What is wrong with the project's style `id`, its font file relative to
/// `base`.
pub(in crate::timeline) fn style_issues(
    id: &str,
    style: &project::TextStyle,
    base: &std::path::Path,
) -> Vec<Issue> {
    let path = format!("/styles/{}", crate::timeline::pointer(id));
    let who = format!("style {id}");
    let mut issues = Vec::new();
    if id.trim().is_empty() {
        issues.push(
            Issue::new("invalid_value", path.as_str(), "a style's id is empty")
                .hint(r#"give it a name, such as "caption""#),
        );
    }
    // Its fields on a text that has no others, so only they can be wrong.
    let mut probe = Text::default();
    probe.apply_style(style);
    issues.extend(look_issues(&probe, &path, &who));
    if let Some(karaoke) = &style.karaoke {
        issues.extend(karaoke_issues(karaoke, &path, &who));
    }

    if let Some(problem) = style.color.as_ref().and_then(|color| color.problem()) {
        issues.push(
            Issue::new(
                "invalid_animation",
                format!("{path}/color"),
                format!("{who}: color {problem}"),
            )
            .hint(r#"use a number, or keyframes like [{"t": 0, "v": 0}, {"t": 1, "v": 1}]"#),
        );
    }
    if let Some(font) = style
        .font
        .as_deref()
        .filter(|font| crate::timeline::font_is_path(font, base))
    {
        let file = base.join(font);
        if !file.is_file() {
            issues.push(
                Issue::new(
                    "font_unreadable",
                    format!("{path}/font"),
                    format!("{who}: no font file at {}", file.display()),
                )
                .hint(FONT_HINT),
            );
        }
    }
    issues
}

/// What to do about a font file that is not there.
pub(in crate::timeline) const FONT_HINT: &str = "paths are relative to the project file; name a font by family instead (\"DejaVu Sans Bold\", see `dukcut fonts`), or omit font to use a system font";

/// What is wrong with the numbers of `text`'s look, found at JSON pointer
/// `path` (that of the text, or of a style) and said of `who`.
pub(in crate::timeline) fn look_issues(text: &Text, path: &str, who: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut wrong = |field: &str, message: String| {
        issues.push(Issue::new(
            "invalid_value",
            format!("{path}/{field}"),
            format!("{who}: {message}"),
        ));
    };
    for (name, value, limit) in [("size", text.size, 1.0), ("max_width", text.max_width, 4.0)] {
        if !(value > 0.0 && value <= limit) {
            wrong(
                name,
                format!("text {name} is {value}, must be above 0 and at most {limit}"),
            );
        }
    }
    if let Some(height) = text.line_height.filter(|h| !(*h > 0.0 && *h <= 4.0)) {
        wrong(
            "line_height",
            format!("line_height is {height}, must be above 0 and at most 4"),
        );
    }
    if !(0.0..=0.5).contains(&text.outline) {
        wrong("outline", "text outline must be between 0 and 0.5".into());
    }
    if !(0.0..=1.0).contains(&text.background_opacity) {
        wrong(
            "background_opacity",
            "background_opacity must be between 0 and 1".into(),
        );
    }
    if !(-0.5..=1.0).contains(&text.letter_spacing) {
        wrong(
            "letter_spacing",
            format!(
                "letter_spacing is {}, must be from -0.5 to 1 (a fraction of the size)",
                text.letter_spacing
            ),
        );
    }
    if let Some(shadow) = &text.shadow {
        if !(0.0..=1.0).contains(&shadow.opacity) {
            wrong(
                "shadow/opacity",
                "shadow opacity must be between 0 and 1".into(),
            );
        }
        if !shadow.offset.iter().all(|v| (-1.0..=1.0).contains(v)) {
            wrong(
                "shadow/offset",
                format!(
                    "shadow offset is {:?}, each must be from -1 to 1 (fractions of the size)",
                    shadow.offset
                ),
            );
        }
        if !(0.0..=1.0).contains(&shadow.blur) {
            wrong(
                "shadow/blur",
                format!(
                    "shadow blur is {}, must be from 0 to 1 (a fraction of the size)",
                    shadow.blur
                ),
            );
        }
    }
    if let Some(animate) = &text.animate {
        issues.extend(animate_value_issues(animate, path, who));
    }
    issues
}

/// What is wrong with the numbers of a `karaoke`, of the text or style at
/// JSON pointer `path`, said of `who`.
pub(in crate::timeline) fn karaoke_issues(
    karaoke: &project::Karaoke,
    path: &str,
    who: &str,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (name, value, range) in [
        ("active_scale", karaoke.active_scale, 0.5..=2.0),
        ("unspoken_opacity", karaoke.unspoken_opacity, 0.0..=1.0),
        ("entrance_duration", karaoke.entrance_duration, 0.001..=2.0),
    ] {
        if !range.contains(&value) {
            issues.push(Issue::new(
                "invalid_value",
                format!("{path}/karaoke/{name}"),
                format!(
                    "{who}: karaoke {name} is {value}, must be from {} to {}",
                    match name {
                        "entrance_duration" => 0.0,
                        _ => *range.start(),
                    },
                    range.end()
                ),
            ));
        }
    }
    issues
}

/// Problems with the limiter, loudness and ducking settings.
/// What is wrong with a gradient found at JSON pointer `path`, said of
/// `who`.
pub(in crate::timeline) fn gradient_issues(
    gradient: &project::Gradient,
    path: &str,
    who: &str,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut wrong = |code: &'static str, at: String, message: String, hint: &str| {
        let issue = Issue::new(code, at, format!("{who}: {message}"));
        issues.push(match hint {
            "" => issue,
            hint => issue.hint(hint),
        });
    };
    let animation = |name: &str, problem: Option<&'static str>| {
        problem.map(|problem| format!("gradient {name} {problem}"))
    };
    if gradient.stops.len() < 2 {
        wrong(
            "invalid_gradient",
            format!("{path}/stops"),
            format!(
                "a gradient needs at least two stops, it has {}",
                gradient.stops.len()
            ),
            r##"two colors: "stops": ["#ff512f", "#dd2476"]"##,
        );
    }
    let mut last = 0.0;
    for (index, stop) in gradient.stops.iter().enumerate() {
        let at = format!("{path}/stops/{index}");
        let place = match stop {
            project::GradientStop::At(stop) => stop.at.as_ref(),
            project::GradientStop::Color(_) => None,
        };
        if let Some(place) = place {
            // Every place it goes through, overshoots included.
            let places = place.swept();
            if let Some(message) = animation("stop at", place.problem()) {
                wrong("invalid_animation", format!("{at}/at"), message, "");
            } else if let Some(position) = places.iter().find(|p| !(0.0..=1.0).contains(*p)) {
                wrong(
                    "invalid_gradient",
                    format!("{at}/at"),
                    format!("stop {index} is at {position}, must be between 0 and 1"),
                    match place.fixed() {
                        Some(_) => "0 is the start of the gradient and 1 its end",
                        None => "keep every keyframe, and an ease that overshoots, between 0 and 1",
                    },
                );
            } else if let Some(position) = place.fixed() {
                // Fixed stops must be in order; one that moves is held
                // at the place of the one ahead of it while it is behind.
                if position < last {
                    wrong(
                        "invalid_gradient",
                        format!("{at}/at"),
                        format!(
                            "stop {index} is at {position}, before the stop ahead of it at {last}"
                        ),
                        "list the stops in order from the start of the gradient to its end",
                    );
                } else {
                    last = position;
                }
            }
        }
        if let project::GradientStop::At(stop) = stop {
            if let Some(message) = animation("color", stop.color.problem()) {
                wrong("invalid_animation", format!("{at}/color"), message, "");
            }
            if let Some(message) = animation("opacity", stop.opacity.problem()) {
                wrong("invalid_animation", format!("{at}/opacity"), message, "");
            } else if !stop
                .opacity
                .values()
                .iter()
                .all(|value| (0.0..=1.0).contains(value))
            {
                wrong(
                    "invalid_value",
                    format!("{at}/opacity"),
                    "stop opacity must be between 0 and 1".into(),
                    "",
                );
            }
        }
    }
    let radial = gradient.kind == project::GradientKind::Radial;
    if let Some(message) = animation("angle", gradient.angle.problem()) {
        wrong("invalid_animation", format!("{path}/angle"), message, "");
    } else if !gradient
        .angle
        .values()
        .iter()
        .all(|angle| angle.is_finite())
    {
        wrong(
            "invalid_value",
            format!("{path}/angle"),
            "gradient angle must be finite".into(),
            "",
        );
    } else if radial && gradient.angle != Animated::Fixed(180.0) {
        wrong(
            "invalid_value",
            format!("{path}/angle"),
            "angle applies only to a linear gradient".into(),
            "a radial gradient goes out from its center",
        );
    }
    if let Some(message) = animation("center", gradient.center.problem()) {
        wrong("invalid_animation", format!("{path}/center"), message, "");
    } else if !gradient
        .center
        .values()
        .iter()
        .flatten()
        .all(|v| v.is_finite() && v.abs() <= 4.0)
    {
        wrong(
            "invalid_value",
            format!("{path}/center"),
            "gradient center must be between -4 and 4".into(),
            "",
        );
    } else if !radial && gradient.center != Animated::Fixed([0.5, 0.5]) {
        wrong(
            "invalid_value",
            format!("{path}/center"),
            "center applies only to a radial gradient".into(),
            r#"set "kind": "radial""#,
        );
    }
    if let Some(radius) = &gradient.radius {
        if let Some(message) = animation("radius", radius.problem()) {
            wrong("invalid_animation", format!("{path}/radius"), message, "");
        } else if !radius.values().iter().all(|r| *r > 0.0 && *r <= 16.0) {
            wrong(
                "invalid_value",
                format!("{path}/radius"),
                "gradient radius must be above 0 and at most 16".into(),
                "",
            );
        } else if !radial {
            wrong(
                "invalid_value",
                format!("{path}/radius"),
                "radius applies only to a radial gradient".into(),
                r#"set "kind": "radial""#,
            );
        }
    }
    issues
}
