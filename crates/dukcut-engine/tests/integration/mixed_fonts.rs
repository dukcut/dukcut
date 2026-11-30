//! Parts of a text in their own font, colour and size: a number inside one
//! draws as the same text written out, a composition's params fill one,
//! and `check` reports a part's font and size by the part.

use crate::common;

use std::path::{Path, PathBuf};

use common::{has_font, workspace};
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, check};
use dukcut_engine::image::Image;
use dukcut_engine::stills;

/// A 96×36 project at 10 fps on black: `compositions` and one track of a
/// one-second clip with `clip` (its fields but id, start and duration).
fn write(dir: &Path, compositions: &str, clip: &str) -> PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 96, "height": 36, "fps": 10, "background": "#000000"}},
            "compositions": {{{compositions}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
              {{"id": "t", "start": 0, "duration": 1, {clip}}}]}}]}}"##
    );
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

fn frame(path: &Path, frame: i64) -> Image {
    stills::frame(&dukcut_engine::load(path).unwrap(), frame, None).unwrap()
}

/// Whether DejaVu Sans Bold, which CI installs, is there.
fn has_bold() -> bool {
    let found = matches!(
        dukcut_engine::fonts::find("DejaVu Sans Bold", &[]),
        dukcut_engine::fonts::Lookup::Found(found) if found.missing.is_empty()
    );
    if !found {
        eprintln!("skipped: DejaVu Sans Bold is not installed");
    }
    found
}

/// Pixels of `image` in `columns` that are clearly red, and clearly white.
fn reds_and_whites(image: &Image, columns: std::ops::Range<u32>) -> (usize, usize) {
    let (mut red, mut white) = (0, 0);
    for y in 0..image.height {
        for x in columns.clone() {
            let [r, g, b] = image.pixel(x, y);
            red += usize::from(r > 150 && g < 80 && b < 80);
            white += usize::from(r > 150 && g > 150 && b > 150);
        }
    }
    (red, white)
}

#[test]
fn a_number_in_a_bold_red_word_draws_as_the_text_written_out() {
    if !has_font() || !has_bold() {
        return;
    }
    let dir = workspace("mixed-number");
    let text = |name: &str, compositions: &str, clip: &str| {
        frame(&write(&dir.join(name), compositions, clip), 9)
    };
    let bold = r##""font": "DejaVu Sans Bold", "color": "#ff0000""##;
    let written = text(
        "written",
        "",
        // A number's digits are tabular.
        &format!(
            r#""text": {{"content": "50% off", "size": 0.3, "digits": "tabular", "words": [{{"text": "50%", {bold}}}]}}"#
        ),
    );
    // The number counts up to 50 and holds it on the last frame.
    let counted = text(
        "counted",
        "",
        &format!(
            r#""text": {{"content": "{{#}}% off", "size": 0.3, "words": [{{"text": "{{#}}%", {bold}}}],
                "number": {{"value": [{{"t": 0, "v": 10}}, {{"t": 0.5, "v": 50}}]}}}}"#
        ),
    );
    assert!(counted == written);
    // While it counts with two digits, the word after it stays still.
    let path = write(
        &dir.join("still"),
        "",
        &format!(
            r#""text": {{"content": "{{#}} km", "size": 0.3, "words": [{{"text": "{{#}}", {bold}}}],
                "number": {{"value": [{{"t": 0, "v": 10}}, {{"t": 1, "v": 99}}]}}}}"#
        ),
    );
    let word = |image: &Image| -> Vec<[u8; 3]> {
        (0..image.height)
            .flat_map(|y| (image.width / 2 + 4..image.width).map(move |x| (x, y)))
            .map(|(x, y)| image.pixel(x, y))
            .collect()
    };
    let first = frame(&path, 0);
    for at in 1..10 {
        assert!(word(&frame(&path, at)) == word(&first), "frame {at}");
    }
    // The word is red and the rest white: red on the left, none on the
    // right.
    let half = written.width / 2;
    let (left, right) = (
        reds_and_whites(&written, 0..half),
        reds_and_whites(&written, half + 8..written.width),
    );
    assert!(
        left.0 > 30 && right.0 == 0 && right.1 > 30,
        "{left:?} {right:?}"
    );
    // Not the same as the word in the text's own font.
    let regular = text(
        "regular",
        "",
        r##""text": {"content": "50% off", "size": 0.3, "digits": "tabular", "words": [{"text": "50%", "color": "#ff0000"}]}"##,
    );
    assert!(regular != written);

    // A composition's params fill the word, which keeps its font.
    let card = format!(
        r#""card": {{"params": {{"deal": "0%"}}, "tracks": [{{"id": "ct", "kind": "video", "clips": [
            {{"id": "line", "start": 0, "duration": 1,
              "text": {{"content": "${{deal}} off", "size": 0.3, "digits": "tabular", "words": [{{"text": "${{deal}}", {bold}}}]}}}}]}}]}}"#
    );
    let played = text(
        "played",
        &card,
        r#""composition": "card", "params": {"deal": "50%"}"#,
    );
    assert!(played == written);

    // A caption's word in its own font, as it is said.
    let caption = |font: &str| {
        text(
            &format!("caption{}", font.len()),
            "",
            &format!(
                r#""text": {{"size": 0.3, "karaoke": {{}}, "words": [{{"text": "50%", "start": 0, "end": 0.5{font}}},
                    {{"text": "off", "start": 0.5, "end": 1}}]}}"#
            ),
        )
    };
    assert!(caption(r#", "font": "DejaVu Sans Bold""#) != caption(""));
}

#[test]
fn check_reports_a_word_by_its_own_font_and_size() {
    if !has_font() {
        return;
    }
    let dir = workspace("mixed-check");
    let options = CheckOptions {
        pictures: false,
        audio: false,
        only: Some(vec![
            CheckRule::FontNotFound,
            CheckRule::FontSubstituted,
            CheckRule::TextTooSmall,
        ]),
        ..Default::default()
    };
    let findings = |clip: &str| -> Vec<(&'static str, String, String)> {
        let path = write(&dir, "", clip);
        check(&dukcut_engine::load(&path).unwrap(), &options)
            .unwrap()
            .into_iter()
            .map(|finding| (finding.code, finding.message, finding.hint))
            .collect()
    };
    assert!(findings(r#""text": {"content": "Save 50%", "size": 0.2, "words": [{"text": "50%", "size": 1.5}]}"#).is_empty());
    // A name no font has: drawn with the text's font, and said of the word.
    let found = findings(
        r#""text": {"content": "Save 50%", "size": 0.2, "words": [{"text": "50%", "font": "DejaVu Sanz Bold"}]}"#,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "font_not_found");
    assert!(
        found[0]
            .1
            .contains(r#"text t word 0 "50%": no font named "DejaVu Sanz Bold""#)
            && found[0].1.contains("drawn with the text's font"),
        "{}",
        found[0].1
    );
    // A tiny word is small text, by its own size.
    let found = findings(
        r#""text": {"content": "Save 50% today", "size": 0.06, "words": [{"text": "today", "size": 0.25}]}"#,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "text_too_small");
    assert!(found[0].1.contains(r#"word 0 "today""#), "{}", found[0].1);
    assert!(found[0].2.contains("text.words.0.size"), "{}", found[0].2);
}
