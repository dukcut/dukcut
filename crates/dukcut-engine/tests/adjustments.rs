//! Adjustment clips: they grade what is beneath them, for their time span,
//! inside their mask, mixed by their opacity, and nothing above them or
//! after them; inside a composition, only its own picture. They keep the
//! copy plan and the piece cache honest.

mod common;

use std::path::Path;

use common::{make_clip, options, workspace};
use dukcut_core::{Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::EncodeOptions;

fn load(dir: &Path, compositions: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn colour_at(timeline: &Timeline, frame: i64, x: u32, y: u32) -> [i32; 3] {
    stills::frame(timeline, frame, None)
        .unwrap()
        .pixel(x, y)
        .map(i32::from)
}

#[track_caller]
fn assert_near(found: [i32; 3], expected: [i32; 3], what: &str) {
    assert!(
        found.iter().zip(expected).all(|(f, e)| (f - e).abs() <= 4),
        "{what}: {found:?}, expected {expected:?}"
    );
}

/// `#c86432` in black and white: its BT.709 luma, 200·0.2126 + 100·0.7152 + 50·0.0722.
const ORANGE: [i32; 3] = [200, 100, 50];
const GRAY: [i32; 3] = [117, 117, 117];

#[test]
fn an_adjustment_grades_what_is_beneath_it_while_it_lasts_and_inside_its_mask() {
    let dir = workspace("adjust_span");
    let timeline = load(
        &dir,
        "",
        r##"{"id": "picture", "kind": "video", "clips": [
                {"id": "orange", "shape": {"size": [1, 1], "color": "#c86432"}, "start": 0, "duration": 5}]},
            {"id": "looks", "kind": "video", "clips": [
                {"id": "mono", "adjustment": {}, "start": 1, "duration": 1, "grade": {"saturation": 0}},
                {"id": "left", "adjustment": {}, "start": 2, "duration": 1, "grade": {"saturation": 0},
                 "mask": {"size": [0.5, 1], "position": [-0.5, 0]}},
                {"id": "half", "adjustment": {}, "start": 3, "duration": 1, "grade": {"saturation": 0}, "opacity": 0.5},
                {"id": "lifted", "adjustment": {}, "start": 4, "duration": 1,
                 "grade": {"curves": {"master": [[0, 0.5], [1, 1]]}}}]},
            {"id": "above", "kind": "video", "clips": [
                {"id": "badge", "shape": {"size": [0.1, 0.1], "color": "#0000ff"}, "start": 1, "duration": 1, "position": [0.8, 0.8]}]}"##,
    );
    assert_near(colour_at(&timeline, 15, 160, 90), ORANGE, "before it");
    assert_near(colour_at(&timeline, 45, 160, 90), GRAY, "while it lasts");
    assert_near(
        colour_at(&timeline, 45, 288, 162),
        [0, 0, 255],
        "a clip above it is left alone",
    );
    assert_near(colour_at(&timeline, 75, 40, 90), GRAY, "inside its mask");
    assert_near(
        colour_at(&timeline, 75, 280, 90),
        ORANGE,
        "outside its mask",
    );
    let halfway: [i32; 3] = std::array::from_fn(|i| (ORANGE[i] + GRAY[i]) / 2);
    assert_near(
        colour_at(&timeline, 105, 160, 90),
        halfway,
        "at half opacity",
    );
    // Every component lifted halfway to white.
    let lifted = ORANGE.map(|c| (c + 255 + 1) / 2);
    assert_near(colour_at(&timeline, 135, 160, 90), lifted, "curves");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("mono  1.000-2.000  adjustment saturation 0")
            && overview.contains("left  2.000-3.000  adjustment mask rect"),
        "{overview}"
    );
    // An adjustment covers nothing, so it does not fill a gap.
    let at = describe::at(&timeline, 45);
    assert!(at.contains("looks  mono  adjustment"), "{at}");
}

#[test]
fn inside_a_composition_an_adjustment_changes_only_its_picture() {
    let dir = workspace("adjust_nested");
    let compositions = r##""card": {"tracks": [
            {"id": "c_picture", "kind": "video", "clips": [
                {"id": "c_box", "shape": {"size": [0.5, 0.5], "color": "#c86432"}, "start": 0, "duration": 3},
                {"id": "c_faint", "shape": {"size": [0.5, 0.5], "color": "#c86432"}, "start": 3, "duration": 1, "opacity": 0.5}]},
            {"id": "c_look", "kind": "video", "clips": [
                {"id": "c_mono", "adjustment": {}, "start": 0, "duration": 4, "grade": {"saturation": 0}}]}]}"##;
    let timeline = load(
        &dir,
        compositions,
        r##"{"id": "outside", "kind": "video", "clips": [
                {"id": "red", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 4}]},
            {"id": "cards", "kind": "video", "clips": [
                {"id": "in_place", "composition": "card", "start": 0, "duration": 1},
                {"id": "smaller", "composition": "card", "start": 1, "duration": 1, "scale": 0.5},
                {"id": "faint", "composition": "card", "in": 3, "start": 3, "duration": 1}]}"##,
    );
    // Shown in place, its adjustment still sees only the card.
    assert_near(
        colour_at(&timeline, 15, 160, 90),
        GRAY,
        "the card is graded",
    );
    assert_near(
        colour_at(&timeline, 15, 10, 10),
        [255, 0, 0],
        "what is under the composition is not",
    );
    assert_near(colour_at(&timeline, 45, 160, 90), GRAY, "drawn apart");
    assert_near(colour_at(&timeline, 45, 100, 90), [255, 0, 0], "around it");
    // Half covered, the card's own color is graded and goes on at half.
    let faint: [i32; 3] = std::array::from_fn(|i| ([255, 0, 0][i] + GRAY[i]) / 2);
    assert_near(colour_at(&timeline, 105, 160, 90), faint, "half covered");
}

#[test]
fn an_adjustment_can_dissolve_in_and_its_grade_reaches_the_copy_plan_and_the_cache() {
    let dir = workspace("adjust_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |looks: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3}}]}},
                      {{"id": "v2", "kind": "video", "clips": [{looks}]}}]}}"#
            ),
        )
        .unwrap();
        dukcut_engine::load(&path).unwrap()
    };
    let output = dir.join("out.mp4");
    let options = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |timeline: &Timeline| dukcut_engine::render(timeline, &output, &options).unwrap();
    let darker = |brightness: f64| {
        format!(
            r#"{{"id": "look", "adjustment": {{}}, "start": 1, "duration": 1, "grade": {{"brightness": {brightness}}}}}"#
        )
    };
    assert_eq!(render(&write("")).copied, 90);
    // Only the second under it is not copied.
    let graded = render(&write(&darker(-0.2)));
    assert_eq!(graded.copied, 60);
    let again = render(&write(&darker(-0.2)));
    assert_eq!(again.cached, again.frames - again.copied);
    let other = render(&write(&darker(-0.3)));
    assert_eq!(other.cached, 0, "another grade is another picture");

    // A dissolve from a clip into the adjustment mixes the two results.
    let timeline = write(
        r##"{"id": "band", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 0, "duration": 1},
            {"id": "look", "adjustment": {}, "start": 1, "duration": 1, "grade": {"brightness": -1},
             "transition": {"kind": "dissolve", "duration": 1}}"##,
    );
    let middle = |frame: i64| colour_at(&timeline, frame, 160, 90)[1];
    // White at first, then the source pushed to black; at frame 30 it is 15.5/30 through.
    assert!(
        middle(10) > 250 && middle(50) < 5,
        "{} {}",
        middle(10),
        middle(50)
    );
    let expected = (255.0 * (1.0 - 15.5 / 30.0)) as i32;
    assert!(
        (middle(30) - expected).abs() <= 4,
        "{} {expected}",
        middle(30)
    );
}

#[test]
fn check_reports_blends_and_adjustments_over_nothing() {
    let dir = workspace("adjust_check");
    let timeline = load(
        &dir,
        "",
        r##"{"id": "picture", "kind": "video", "clips": [
                {"id": "card", "shape": {"size": [1, 1], "color": "#c86432"}, "start": 1, "duration": 1}]},
            {"id": "over", "kind": "video", "clips": [
                {"id": "look", "adjustment": {}, "start": 0, "duration": 2, "grade": {"saturation": 0}},
                {"id": "glow", "shape": {"size": [1, 1]}, "start": 2, "duration": 1, "blend": "screen"}]}"##,
    );
    let quick = dukcut_engine::check::CheckOptions {
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let found: Vec<(&str, f64, f64)> = dukcut_engine::check::check(&timeline, &quick)
        .unwrap()
        .into_iter()
        .filter(|finding| finding.code == "nothing_beneath")
        .map(|finding| (finding.code, finding.start, finding.end))
        .collect();
    // The adjustment's first second, and the whole of the blended clip.
    assert_eq!(
        found,
        [("nothing_beneath", 0.0, 1.0), ("nothing_beneath", 2.0, 3.0)]
    );
}
