//! Letter spacing, a shadow under text and tabular digits: text without
//! them is drawn as it always was, a style can carry them and a clip
//! override one, a counting number keeps the rest of its text still, and a
//! shadow does not count toward the text's distance from the edge. Text
//! scaled up is as sharp as text written that large.

use crate::common;

use std::path::{Path, PathBuf};

use common::picture::beside;
use common::project::load_with_compositions;
use common::{has_font, workspace};
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_engine::image::Image;
use dukcut_engine::stills;

/// A 96×54 project at 10 fps on grey, with `styles` and one track of
/// one-second text clips, each the inside of its `text` object.
fn write(dir: &Path, styles: &str, texts: &[&str]) -> PathBuf {
    let tracks: Vec<String> = texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            format!(
                r#"{{"id": "v{index}", "kind": "video", "clips": [{{"id": "t{index}", "start": 0, "duration": 1,
                    "text": {{"size": 0.25, {text}}}}}]}}"#
            )
        })
        .collect();
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 96, "height": 54, "fps": 10, "background": "#808080"}},
            "styles": {{{styles}}}, "tracks": [{}]}}"##,
        tracks.join(", ")
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

fn frame(path: &Path, frame: i64) -> Image {
    stills::frame(&dukcut_engine::load(path).unwrap(), frame, None).unwrap()
}

#[test]
fn text_looks_the_same_without_them_and_styles_carry_them() {
    if !has_font() {
        return;
    }
    let dir = workspace("typography-same");
    let looks = |name: &str, styles: &str, text: &str| {
        let dir = dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        frame(&write(&dir, styles, &[text]), 5)
    };
    // Plain text and a caption, and the same with each setting at its
    // value that changes nothing.
    let caption = r#""words": [{"text": "Hi", "start": 0, "end": 0.5}, {"text": "45", "start": 0.5, "end": 1}],
        "karaoke": {"active_scale": 1.2}, "outline": 0.1"#;
    let neutral = r#""letter_spacing": 0, "shadow": false, "digits": "proportional""#;
    for (index, text) in [r#""content": "Ab 12", "outline": 0.1"#, caption]
        .into_iter()
        .enumerate()
    {
        assert!(
            looks(&format!("a{index}"), "", text)
                == looks(&format!("b{index}"), "", &format!("{text}, {neutral}")),
            "text {index}"
        );
    }

    // A style with all three, and a clip that turns its shadow off.
    let style = r##""big": {"letter_spacing": 0.1, "digits": "tabular",
        "shadow": {"color": "#ff0000", "offset": [0.1, 0.1], "blur": 0}}"##;
    let written = r##""content": "A1", "letter_spacing": 0.1, "digits": "tabular",
        "shadow": {"color": "#ff0000", "offset": [0.1, 0.1], "blur": 0}"##;
    let styled = looks("styled", style, r#""content": "A1", "style": "big""#);
    assert!(styled == looks("written", "", written));
    assert!(styled != looks("plain", "", r#""content": "A1""#));
    assert!(
        looks(
            "unshadowed",
            style,
            r#""content": "A1", "style": "big", "shadow": false"#
        ) == looks(
            "spaced",
            "",
            r#""content": "A1", "letter_spacing": 0.1, "digits": "tabular""#
        )
    );
}

#[test]
fn a_counter_keeps_its_word_still_and_a_shadow_is_not_an_edge() {
    if !has_font() {
        return;
    }
    let dir = workspace("typography-counter");
    // 10 to 99 over the clip, centered: two digits all along.
    let path = write(
        &dir,
        "",
        &[r#""content": "{#} km", "number": {"value": [{"t": 0, "v": 10}, {"t": 1, "v": 99}]}"#],
    );
    // The right half (the word) of each frame, where the number changes.
    let word = |image: &Image| -> Vec<[u8; 3]> {
        (0..image.height)
            .flat_map(|y| (image.width / 2 + 4..image.width).map(move |x| (x, y)))
            .map(|(x, y)| image.pixel(x, y))
            .collect()
    };
    let first = frame(&path, 0);
    let mut changed = 0;
    for at in 1..10 {
        let image = frame(&path, at);
        assert!(word(&image) == word(&first), "frame {at}");
        changed += usize::from(image != first);
    }
    assert!(changed >= 8, "{changed}");

    // A wide soft shadow reaching past the edge does not make text that
    // fits clipped or near the edge.
    let options = CheckOptions {
        only: Some(vec![CheckRule::TextClipped, CheckRule::TextNearEdge]),
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let findings = |shadow: &str| {
        let path = write(&dir, "", &[&format!(r#""content": "ok"{shadow}"#)]);
        inspect(&dukcut_engine::load(&path).unwrap(), &options)
            .unwrap()
            .findings
            .len()
    };
    assert_eq!(findings(""), 0);
    assert_eq!(findings(r#", "shadow": {"offset": [1, 1], "blur": 1}"#), 0);
}

#[test]
fn text_scaled_up_is_as_sharp_as_text_written_that_large() {
    if !has_font() {
        return;
    }
    // On the left at their size, on the right a third of it scaled 3:
    // plain text, and a counting number grown from its left edge with an
    // outline, which is placed by how wide it gets.
    let dir = workspace("typography-scaled-up");
    let clip = |id: &str, text: &str, size: f64, position: [f64; 2], scale: f64| {
        format!(
            r##"{{"id": "{id}", "kind": "video", "clips": [{{"id": "{id}_c", "start": 0, "duration": 1,
                "text": {{"size": {size}, {text}}}, "position": [{}, {}], "scale": {scale}}}]}}"##,
            position[0], position[1]
        )
    };
    let plain = r#""content": "Ag""#;
    let number = r##""content": "{#}", "align": "left", "outline": 0.1, "outline_color": "#ff0000",
        "number": {"value": [{"t": 0, "v": 0}, {"t": 1, "v": 100}]}"##;
    let tracks = [
        clip("plain", plain, 0.3, [-0.5, -0.5], 1.0),
        clip("plain_up", plain, 0.1, [0.5, -0.5], 3.0),
        clip("number", number, 0.3, [-0.5, 0.5], 1.0),
        clip("number_up", number, 0.1, [0.5, 0.5], 3.0),
    ];
    let timeline = load_with_compositions(&dir, "", &tracks.join(","));
    // Halfway, at 50: as wide as two of the three digits it gets to.
    let image = stills::frame(&timeline, 15, None).unwrap();
    for (name, rows) in [("plain", 0..90), ("number", 90..180)] {
        let (written, scaled, apart) = beside(&image, 0..160, rows, 160);
        // Enlarged 3 times, its edges were 4 to 5 times as wide. Laid out
        // at another size, its letters may fall half a pixel apart.
        assert!(
            scaled * 10 < written * 16 && apart < 4.0,
            "{name}: {scaled} partly covered pixels scaled, {written} written that large, {apart} apart"
        );
    }
}

#[test]
fn text_animate_and_karaoke_active_scale_are_drawn_sharp() {
    if !has_font() {
        return;
    }
    // Top row: plain "Ag" at size 0.25 vs "Ag" at size 0.1 with text.animate
    // starting at scale 2.5 (sampled at frame 0, where the unit is near 2.5×).
    // Bottom row: plain "Ag" at size 0.2 vs timed karaoke "Ag" at size 0.1
    // with active_scale 2.0.
    let dir = workspace("typography-inner-scale");
    let clip = |id: &str, text: &str, position: [f64; 2]| {
        format!(
            r#"{{"id": "{id}", "kind": "video", "clips": [{{"id": "{id}_c", "start": 0, "duration": 2,
                "text": {{{text}}}, "position": [{}, {}]}}]}}"#,
            position[0], position[1]
        )
    };
    let tracks = [
        clip(
            "anim_ref",
            r#""content": "Ag", "size": 0.25, "font": "DejaVu Sans Bold""#,
            [-0.5, -0.5],
        ),
        clip(
            "anim_up",
            r#""content": "Ag", "size": 0.1, "font": "DejaVu Sans Bold",
               "animate": {"in": {"by": "word", "duration": 1.0, "scale": 2.5, "opacity": 1, "ease": "in_cubic"}}"#,
            [0.5, -0.5],
        ),
        clip(
            "kar_ref",
            r#""content": "Ag", "size": 0.2, "font": "DejaVu Sans Bold""#,
            [-0.5, 0.5],
        ),
        clip(
            "kar_up",
            r##""size": 0.1, "font": "DejaVu Sans Bold",
               "words": [{"text": "Ag", "start": 0, "end": 2}],
               "karaoke": {"active_color": "#ffffff", "active_scale": 2.0}"##,
            [0.5, 0.5],
        ),
    ];
    let timeline = load_with_compositions(&dir, "", &tracks.join(","));
    let image = stills::frame(&timeline, 0, None).unwrap();
    for (name, rows) in [("text.animate", 0..90), ("karaoke.active_scale", 90..180)] {
        let (written, scaled, _) = beside(&image, 0..160, rows, 160);
        // Without scale-aware rasterization, 2×–2.5× unit/active scaling
        // produces ~3–4× as many partly covered edge pixels as text written
        // at that size; drawn at scale it stays well under 1.8×.
        assert!(
            scaled * 10 < written * 18,
            "{name}: {scaled} partly covered pixels scaled, {written} written that large"
        );
    }
}
