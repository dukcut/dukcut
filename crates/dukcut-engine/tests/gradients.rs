//! Gradient fills of shapes and of the background, and the polygon and
//! star shapes: where their colors fall, how a gradient that fades to
//! clear mixes with what is beneath it, and that a moving gradient reaches
//! the piece cache while a fixed one is reused.

mod common;

use std::path::Path;

use common::{make_clip, options, workspace};
use dukcut_core::{FrameRate, Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::VideoReader;

fn load(dir: &Path, output: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{output}}},
            "assets": {{"a": {{"path": "a.mp4"}}}},
            "compositions": {{"badge": {{"tracks": [{{"id": "b_v", "kind": "video", "clips": [
                {{"id": "b_hex", "shape": {{"kind": "polygon", "size": [0.5, 0.5],
                  "gradient": {{"angle": 90, "stops": ["#ff0000", "#0000ff"]}}}}, "start": 0, "duration": 1}}]}}]}}}},
            "tracks": [{tracks}]}}"##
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
fn assert_near(found: [i32; 3], expected: [i32; 3], tolerance: i32, what: &str) {
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(f, e)| (f - e).abs() <= tolerance),
        "{what}: {found:?}, expected {expected:?}"
    );
}

/// The color a linear mix of two R'G'B' colors has `t` of the way.
fn mix(a: [i32; 3], b: [i32; 3], t: f64) -> [i32; 3] {
    std::array::from_fn(|i| (a[i] as f64 + (b[i] - a[i]) as f64 * t).round() as i32)
}

const RED: [i32; 3] = [255, 0, 0];
const BLUE: [i32; 3] = [0, 0, 255];

#[test]
fn gradients_fill_shapes_and_the_background_the_way_they_say() {
    let dir = workspace("gradient_fill");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 128, |_| 0.0);
    let timeline = load(
        &dir,
        r##", "background": {"angle": 90, "stops": ["#ff0000", "#0000ff"]}"##,
        r##"{"id": "v", "kind": "video", "clips": [
                {"id": "dot", "start": 1, "duration": 1, "shape": {"kind": "ellipse", "size": [0.5, 0.5],
                 "gradient": {"kind": "radial", "radius": 0.5, "stops": ["#ffffff", "#000000"]}}},
                {"id": "down", "start": 2, "duration": 1, "shape": {"size": [1, 1],
                 "gradient": {"stops": ["#00ff00", {"at": 0.25, "color": "#00ff00"}, "#0000ff"]}}}]}"##,
    );
    // The background, left to right: red, then a mix, then blue.
    assert_near(colour_at(&timeline, 0, 1, 90), RED, 6, "left edge");
    assert_near(colour_at(&timeline, 0, 318, 90), BLUE, 6, "right edge");
    assert_near(
        colour_at(&timeline, 0, 80, 10),
        mix(RED, BLUE, 80.5 / 320.0),
        4,
        "a quarter",
    );
    // Every row the same.
    assert_near(
        colour_at(&timeline, 0, 80, 170),
        colour_at(&timeline, 0, 80, 10),
        3,
        "rows",
    );
    // A radial gradient: white in the middle, darker to its edge.
    assert_near(colour_at(&timeline, 45, 160, 90), [255; 3], 6, "middle");
    let halfway = colour_at(&timeline, 45, 200, 90);
    assert_near(halfway, [128; 3], 8, "halfway to the side");
    // Around the ellipse, the background.
    assert_near(
        colour_at(&timeline, 45, 160, 10),
        mix(RED, BLUE, 160.5 / 320.0),
        6,
        "around",
    );
    // The default direction is top to bottom; a stop at 0.25 holds the
    // first color down to a quarter of the height.
    assert_near(colour_at(&timeline, 75, 160, 20), [0, 255, 0], 6, "top");
    assert_near(colour_at(&timeline, 75, 160, 178), BLUE, 8, "bottom");
    let t = (135.5 / 180.0 - 0.25) / 0.75;
    assert_near(
        colour_at(&timeline, 75, 160, 135),
        mix([0, 255, 0], BLUE, t),
        5,
        "between",
    );

    // Rendered and decoded: the same within the codec's tolerance.
    let output = dir.join("out.mp4");
    let render = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    dukcut_engine::render(&timeline, &output, &render).unwrap();
    let mut reader = VideoReader::open(&output).unwrap();
    let mut luma = |frame: i64, x: usize, y: usize| {
        let picture = reader
            .frame_at(FrameRate::new(30, 1).frame_time(frame))
            .unwrap();
        picture.data(0)[y * picture.stride(0) + x] as i32
    };
    // Red's luma is 63, blue's 32; white is 235.
    assert!((luma(10, 2, 90) - 63).abs() <= 4, "{}", luma(10, 2, 90));
    assert!((luma(10, 317, 90) - 32).abs() <= 4, "{}", luma(10, 317, 90));
    assert!(
        (luma(45, 160, 90) - 235).abs() <= 4,
        "{}",
        luma(45, 160, 90)
    );

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("ellipse 0.5x0.5 radial gradient #ffffff..#000000"),
        "{overview}"
    );
}

#[test]
fn a_gradient_that_fades_to_clear_mixes_with_what_is_beneath_along_its_axis() {
    let dir = workspace("gradient_scrim");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 128, |_| 0.0);
    let timeline = load(
        &dir,
        "",
        r##"{"id": "v", "kind": "video", "clips": [
                {"id": "flat", "shape": {"size": [1, 1], "color": "#c8c8c8"}, "start": 0, "duration": 1}]},
            {"id": "over", "kind": "video", "clips": [
                {"id": "scrim", "start": 0, "duration": 1, "shape": {"size": [1, 1],
                 "gradient": {"stops": [{"color": "#000000", "opacity": 0}, {"color": "#000000", "opacity": 1}]}}}]}"##,
    );
    for row in [5, 45, 90, 135, 175] {
        let t = (row as f64 + 0.5) / 180.0;
        let expected = (200.0 * (1.0 - t)).round() as i32;
        assert_near(
            colour_at(&timeline, 0, 100, row),
            [expected; 3],
            4,
            &format!("row {row}"),
        );
    }
    // A red stop fading to a clear one stays red as it fades
    // (premultiplied), over white it turns pink, never dark.
    let timeline = load(
        &dir,
        r##", "background": "#ffffff""##,
        r##"{"id": "v", "kind": "video", "clips": [
                {"id": "fade", "start": 0, "duration": 1, "shape": {"size": [1, 1],
                 "gradient": {"angle": 90, "stops": ["#ff0000", {"color": "#0000ff", "opacity": 0}]}}}]}"##,
    );
    let middle = colour_at(&timeline, 0, 160, 90);
    assert_near(middle, [255, 128, 128], 6, "red half clear over white");
}

#[test]
fn polygons_and_stars_cover_what_they_should() {
    let dir = workspace("gradient_polygons");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 128, |_| 0.0);
    // 320×180: a size of [0.5, 0.9] is a box of 160×162 px, which a
    // regular shape fills as far as it can while keeping its proportions.
    let timeline = load(
        &dir,
        r##", "background": "#ffffff""##,
        r##"{"id": "v", "kind": "video", "clips": [
                {"id": "hex", "start": 0, "duration": 1, "shape": {"kind": "polygon", "size": [0.5, 0.9], "color": "#ff0000"}},
                {"id": "tri", "start": 1, "duration": 1, "shape": {"kind": "polygon", "sides": 3, "size": [0.5, 0.9], "color": "#ff0000", "outline": 0.03, "outline_color": "#0000ff"}},
                {"id": "star", "start": 2, "duration": 1, "rotation": 180, "shape": {"kind": "star", "size": [0.5, 0.9], "inner": 0.4,
                 "gradient": {"stops": ["#ff0000", "#0000ff"]}}},
                {"id": "masked", "start": 3, "duration": 1, "mask": {"size": [0.5, 1], "position": [-0.5, 0]},
                 "shadow": {"opacity": 1, "offset": [0.05, 0], "blur": 0},
                 "shape": {"kind": "star", "sides": 6, "size": [0.5, 0.9], "radius": 0.03, "color": "#ff0000"}},
                {"id": "inside", "composition": "badge", "start": 4, "duration": 1, "scale": 0.5, "position": [0.5, 0]}]}"##,
    );
    let white = [255; 3];
    // A hexagon 162 px high with a corner at the top: its middle and just
    // below its top corner are inside, the top corners of its box are not.
    assert_near(colour_at(&timeline, 0, 160, 90), RED, 4, "hexagon middle");
    assert_near(
        colour_at(&timeline, 0, 160, 15),
        RED,
        4,
        "near its top corner",
    );
    assert_near(colour_at(&timeline, 0, 100, 15), white, 4, "beside it");
    // Its flat sides are 81 · √3/2 ≈ 70 px from the middle.
    assert_near(
        colour_at(&timeline, 0, 160 + 66, 90),
        RED,
        4,
        "inside its side",
    );
    assert_near(
        colour_at(&timeline, 0, 160 + 75, 90),
        white,
        4,
        "past its side",
    );
    // A triangle with a corner at the top, 139 px high from y = 21, its
    // border drawn inside its edge.
    assert_near(
        colour_at(&timeline, 45, 160, 110),
        RED,
        4,
        "triangle middle",
    );
    assert_near(
        colour_at(&timeline, 45, 100, 30),
        white,
        4,
        "beside its top",
    );
    assert_near(colour_at(&timeline, 45, 160, 156), BLUE, 6, "its border");
    assert_near(colour_at(&timeline, 45, 160, 165), white, 4, "below it");
    // A star turned upside down: a point at the bottom, the gradient
    // turned with it, red at the bottom.
    let tip = colour_at(&timeline, 60, 160, 155);
    assert!(tip[0] > 200 && tip[2] < 50, "its bottom point {tip:?}");
    assert_near(
        colour_at(&timeline, 60, 160, 15),
        white,
        4,
        "between its top points",
    );
    assert_near(
        colour_at(&timeline, 60, 160, 90),
        mix(RED, BLUE, 0.5),
        10,
        "its middle",
    );
    // Cut by a mask to its left half; its shadow follows what is left.
    assert_near(
        colour_at(&timeline, 100, 150, 90),
        RED,
        4,
        "masked star, left",
    );
    assert_near(colour_at(&timeline, 100, 165, 90), [0; 3], 4, "its shadow");
    assert_near(
        colour_at(&timeline, 100, 175, 90),
        white,
        4,
        "past the shadow",
    );
    // Inside a composition, shown at half size and moved right: left red,
    // right blue.
    let (left, right) = (
        colour_at(&timeline, 130, 240 - 10, 90),
        colour_at(&timeline, 130, 240 + 10, 90),
    );
    assert!(
        left[0] > left[2] + 40 && right[2] > right[0] + 40,
        "{left:?} {right:?}"
    );
    assert_near(colour_at(&timeline, 130, 240, 60), white, 4, "above it");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("polygon 0.5x0.9 6 sides #ff0000")
            && overview.contains(
                "star 0.5x0.9 5 points inner 0.4 linear 180deg gradient #ff0000..#0000ff"
            ),
        "{overview}"
    );
}

#[test]
fn a_moving_gradient_is_drawn_again_and_a_fixed_one_comes_from_the_cache() {
    let dir = workspace("gradient_cache");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 128, |_| 0.0);
    let path = dir.join("project.json");
    let write = |gradient: &str, background: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{background}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "card", "shape": {{"size": [0.5, 0.5], "gradient": {gradient}}}, "start": 0, "duration": 4}}]}}]}}"#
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

    let fixed = r##"{"angle": 90, "stops": ["#ff0000", "#0000ff"]}"##;
    let first = render(&write(fixed, ""));
    assert_eq!(first.cached, 0);
    let again = render(&write(fixed, ""));
    assert_eq!(again.cached, again.frames, "nothing changed");
    // Another stop, another angle, another background: drawn again.
    let other = render(&write(
        r##"{"angle": 90, "stops": ["#ff0000", "#00ff00"]}"##,
        "",
    ));
    assert_eq!(other.cached, 0, "another stop");
    let turned = render(&write(
        r##"{"angle": 270, "stops": ["#ff0000", "#0000ff"]}"##,
        "",
    ));
    assert_eq!(turned.cached, 0, "another angle");
    let behind = render(&write(
        fixed,
        r##", "background": {"stops": ["#000000", "#ffffff"]}"##,
    ));
    assert_eq!(behind.cached, 0, "a gradient behind it");
    let still = render(&write(
        fixed,
        r##", "background": {"stops": ["#000000", "#ffffff"]}"##,
    ));
    assert_eq!(still.cached, still.frames);

    // A stop whose color moves: the picture changes over time.
    let moving = write(
        r##"{"angle": 90, "stops": [{"color": [{"t": 0, "v": "#000000"}, {"t": 4, "v": "#ffffff"}]}, "#0000ff"]}"##,
        "",
    );
    let left = |frame: i64| colour_at(&moving, frame, 100, 90)[1];
    assert!(
        left(0) < 30 && left(60) > left(0) + 40 && left(119) > left(60) + 40,
        "{} {} {}",
        left(0),
        left(60),
        left(119)
    );
    let first = render(&moving);
    assert_eq!(first.cached, 0);
    assert_eq!(render(&moving).cached, first.frames);
}

#[test]
fn check_sees_a_gradient_background_and_not_a_black_picture() {
    let dir = workspace("gradient_check");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 128, |_| 0.0);
    let timeline = load(
        &dir,
        r##", "background": {"stops": ["#000000", "#ffffff"]}"##,
        r##"{"id": "v", "kind": "video", "clips": [
                {"id": "dot", "shape": {"size": [0.1, 0.1], "color": "#000000"}, "start": 0, "duration": 2}]}"##,
    );
    let findings = dukcut_engine::check::check(&timeline, &Default::default()).unwrap();
    assert!(
        findings.iter().all(|finding| finding.code != "black"),
        "{:?}",
        findings
            .iter()
            .map(|finding| finding.code)
            .collect::<Vec<_>>()
    );
    // A dark one is black.
    let timeline = load(
        &dir,
        r##", "background": {"stops": ["#000000", "#040404"]}"##,
        r##"{"id": "v", "kind": "video", "clips": [
                {"id": "dot", "shape": {"size": [0.1, 0.1], "color": "#000000"}, "start": 0, "duration": 2}]}"##,
    );
    let findings = dukcut_engine::check::check(&timeline, &Default::default()).unwrap();
    assert!(findings.iter().any(|finding| finding.code == "black"));
}

#[test]
fn a_gradient_takes_blend_modes_grades_and_transitions() {
    let dir = workspace("gradient_looks");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 128, |_| 0.0);
    let across = r##""gradient": {"angle": 90, "stops": ["#ff0000", "#0000ff"]}"##;
    let timeline = load(
        &dir,
        r##", "background": "#808080""##,
        &format!(
            r##"{{"id": "v", "kind": "video", "clips": [
                {{"id": "multiplied", "start": 0, "duration": 1, "blend": "multiply", "shape": {{"size": [1, 1], {across}}}}},
                {{"id": "gray", "start": 1, "duration": 1, "grade": {{"saturation": 0}}, "shape": {{"size": [1, 1], {across}}}}},
                {{"id": "white", "start": 2, "duration": 1, "shape": {{"size": [1, 1], "color": "#ffffff"}}}},
                {{"id": "in", "start": 3, "duration": 1, "transition": {{"kind": "dissolve", "duration": 1}},
                  "shape": {{"size": [1, 1], {across}}}}}]}}"##
        ),
    );
    // Multiplied with mid gray: half of each, left and right.
    assert_near(
        colour_at(&timeline, 15, 1, 90),
        [128, 0, 0],
        6,
        "red multiplied",
    );
    assert_near(
        colour_at(&timeline, 15, 318, 90),
        [0, 0, 128],
        6,
        "blue multiplied",
    );
    // Without saturation, red and blue become their own grays.
    let (left, right) = (
        colour_at(&timeline, 45, 1, 90),
        colour_at(&timeline, 45, 318, 90),
    );
    assert!(
        left[0] == left[1] && left[1] == left[2] && (left[0] - right[0]).abs() > 20,
        "{left:?} {right:?}"
    );
    // Halfway through the dissolve from white, half of each.
    let middle = colour_at(&timeline, 90, 1, 90);
    assert_near(middle, [255, 128, 128], 10, "dissolving in");
}
