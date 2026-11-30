//! A number in a text clip: each frame shows the text with its number as
//! it is then, drawn exactly like that text written out, grown from the
//! edge it is aligned to, and checked at its widest.

use crate::common;

use std::path::{Path, PathBuf};

use common::{has_font, workspace};
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_engine::image::Image;
use dukcut_engine::stills;

/// A 160×90 project at 10 fps on black, with `compositions` and one track
/// of `clips`.
fn write(dir: &Path, compositions: &str, clips: &str) -> PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 160, "height": 90, "fps": 10, "background": "#000000"}},
            "compositions": {{{compositions}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [{clips}]}}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

/// A one-second text clip with `text` (the inside of its `text` object).
fn text_clip(text: &str) -> String {
    format!(r#"{{"id": "t", "start": 0, "duration": 1, "text": {{"size": 0.3, {text}}}}}"#)
}

fn frame(path: &Path, frame: i64) -> Image {
    stills::frame(&dukcut_engine::load(path).unwrap(), frame, None).unwrap()
}

/// The first and last columns with letters in them.
fn ink(image: &Image) -> (u32, u32) {
    let lit: Vec<u32> = (0..image.width)
        .filter(|&x| (0..image.height).any(|y| image.pixel(x, y)[0] > 128))
        .collect();
    (lit[0], *lit.last().unwrap())
}

#[test]
fn a_count_draws_each_value_as_its_text_written_out() {
    if !has_font() {
        return;
    }
    let dir = workspace("numbers-count");
    // 0 to 100 over half a second, out of a cubic ease, then held.
    let counter = write(
        &dir,
        "",
        &text_clip(
            r#""content": "{#}%", "number": {"value": [{"t": 0, "v": 0, "ease": "out"}, {"t": 0.5, "v": 100}]}"#,
        ),
    );
    let written = workspace("numbers-written");
    let as_written = |shown: &str| {
        let path = write(
            &written,
            "",
            &text_clip(&format!(r#""content": "{shown}", "digits": "tabular""#)),
        );
        frame(&path, 0)
    };
    // At 0.2 s an out_cubic ease from 0 to 100 has got 1 - 0.6³ of the way.
    for (at, shown) in [(0, "0%"), (2, "78%"), (5, "100%"), (9, "100%")] {
        assert!(
            frame(&counter, at) == as_written(shown),
            "frame {at}: {shown}"
        );
    }
    assert!(frame(&counter, 1) != frame(&counter, 2));

    // In a composition, with a param in the same text.
    let nested = workspace("numbers-nested");
    let stat = r#""stat": {"params": {"label": "Fans"}, "tracks": [{"id": "t", "kind": "video", "clips": [
        {"id": "n", "start": 0, "duration": 1, "text": {"size": 0.3, "content": "${label} {#}",
         "number": {"value": [{"t": 0, "v": 0}, {"t": 0.5, "v": 12}]}}}]}]}"#;
    let path = write(
        &nested,
        stat,
        r#"{"id": "s", "composition": "stat", "start": 0, "duration": 1, "params": {"label": "Users"}}"#,
    );
    assert!(frame(&path, 9) == as_written("Users 12"));
    assert!(frame(&path, 0) == as_written("Users 0"));
}

#[test]
fn a_number_grows_from_the_edge_it_is_aligned_to() {
    if !has_font() {
        return;
    }
    let dir = workspace("numbers-aligned");
    let count =
        r#""content": "{#}", "number": {"value": [{"t": 0, "v": 1}, {"t": 0.5, "v": 1000}]}"#;
    for (align, edge) in [("left", 0), ("right", 1)] {
        let path = write(
            &dir,
            "",
            &text_clip(&format!(r#"{count}, "align": "{align}""#)),
        );
        let (first, last) = (ink(&frame(&path, 0)), ink(&frame(&path, 9)));
        let side = |ink: (u32, u32)| [ink.0, ink.1][edge];
        // The digit 1 has room on both sides of its stroke: a pixel or two.
        assert!(
            side(first).abs_diff(side(last)) <= 2,
            "{align}: {first:?} then {last:?}"
        );
        assert!(last.1 - last.0 > 3 * (first.1 - first.0), "{align} grew");
    }
    // Centered, it grows both ways.
    let path = write(&dir, "", &text_clip(count));
    let (first, last) = (ink(&frame(&path, 0)), ink(&frame(&path, 9)));
    assert!(
        last.0 + 5 < first.0 && first.1 + 5 < last.1,
        "{first:?} {last:?}"
    );
}

#[test]
fn a_number_is_checked_at_its_widest() {
    if !has_font() {
        return;
    }
    let dir = workspace("numbers-check");
    let options = CheckOptions {
        only: Some(vec![CheckRule::TextClipped]),
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let findings = |number: &str| {
        let path = write(
            &dir,
            "",
            // Let wide enough not to wrap.
            &text_clip(&format!(
                r#""content": "{{#}}", "max_width": 2, "number": {number}"#
            )),
        );
        inspect(&dukcut_engine::load(&path).unwrap(), &options)
            .unwrap()
            .findings
    };
    // Starts at 0, which fits; ends as 1,000,000,000, which does not.
    let clipped =
        findings(r#"{"value": [{"t": 0, "v": 0}, {"t": 1, "v": 1e9}], "separator": ","}"#);
    assert_eq!(clipped.len(), 1, "{clipped:?}");
    assert!(findings(r#"{"value": 0}"#).is_empty());

    // A content without {#} is refused, with what to write.
    let path = write(
        &dir,
        "",
        &text_clip(r#""content": "users", "number": {"value": 1}"#),
    );
    let issues = dukcut_engine::load(&path).unwrap_err();
    assert_eq!(issues[0].path, "/tracks/0/clips/0/text/content");
    assert!(issues[0].hint.as_deref().unwrap().contains("{#}"));
}
