//! Gradients and curves that move through keyframes: the colors they give
//! on the frames between keys, that a stretch where they hold is the same
//! picture frame after frame, and that the piece cache follows them.

use crate::common;

use std::path::Path;

use common::{picture::colour_at, workspace};
use dukcut_core::{Timeline, describe};
use dukcut_engine::{RenderOptions, stills};

/// A 64×36 project at 10 fps with `output` fields and `clips` on one track.
fn load(dir: &Path, output: &str, clips: &str) -> Timeline {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 10{output}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [{clips}]}}]}}"#
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

#[track_caller]
fn assert_near(found: [i32; 3], expected: [f64; 3], tolerance: f64, what: &str) {
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(f, e)| (*f as f64 - e).abs() <= tolerance),
        "{what}: {found:?}, expected {expected:?}"
    );
}

/// `a` mixed with `b`, `t` of the way, in R'G'B' as written.
fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[test]
fn a_background_gradient_moves_its_stops_and_holds_after_its_last_key() {
    let dir = workspace("moving_background");
    // Left to right, red held up to a stop that slides from a quarter to
    // three quarters in 2 s, then blue; the red fades to black meanwhile.
    // A small square in a corner fades in through a scrim's stop opacity.
    let timeline = load(
        &dir,
        r##", "background": {"angle": 90, "stops": [
              {"color": [{"t": 0, "v": "#ff0000"}, {"t": 2, "v": "#000000"}]},
              {"at": [{"t": 0, "v": 0.25}, {"t": 2, "v": 0.75}], "color": [{"t": 0, "v": "#ff0000"}, {"t": 2, "v": "#000000"}]},
              "#0000ff"]}"##,
        r##"{"id": "scrim", "start": 0, "duration": 4, "position": [-0.75, -0.75],
             "shape": {"size": [0.25, 0.25], "gradient": {"stops": [
               {"color": "#ffffff", "opacity": [{"t": 0, "v": 0}, {"t": 2, "v": 1}]},
               {"color": "#ffffff", "opacity": [{"t": 0, "v": 0}, {"t": 2, "v": 1}]}]}}}"##,
    );
    let blue = [0.0, 0.0, 255.0];
    // Pixels 56 and 57 share their chroma: together they show the color
    // 57 / 64 of the way.
    let t: f64 = 57.0 / 64.0;
    for (frame, at, red) in [(0, 0.25, 255.0), (10, 0.5, 127.5), (20, 0.75, 0.0)] {
        let expected = mix([red, 0.0, 0.0], blue, ((t - at) / (1.0 - at)).max(0.0));
        let (a, b) = (
            colour_at(&timeline, frame, 56, 18),
            colour_at(&timeline, frame, 57, 18),
        );
        assert_near(
            std::array::from_fn(|i| (a[i] + b[i]) / 2),
            expected,
            4.0,
            &format!("frame {frame}"),
        );
    }
    // The scrim, over the background's red end as it darkens, from clear
    // to white.
    let scrim = |frame: i64| colour_at(&timeline, frame, 4, 4);
    assert_near(scrim(0), [255.0, 0.0, 0.0], 5.0, "clear scrim");
    assert_near(scrim(10), [191.5, 127.5, 127.5], 5.0, "half scrim");
    assert_near(scrim(20), [255.0; 3], 5.0, "white scrim");
    // After the last key it holds: the same picture on every frame.
    let held = stills::frame(&timeline, 21, None).unwrap();
    for frame in [25, 39] {
        assert_eq!(stills::frame(&timeline, frame, None).unwrap(), held);
    }

    // Rendered with the cache: the held second half is the same piece
    // wherever it falls, and changing a key draws again.
    let output = dir.join("out.mp4");
    let options = RenderOptions {
        encode: common::options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let first = dukcut_engine::render(&timeline, &output, &options).unwrap();
    assert_eq!(first.cached, 0);
    assert_eq!(
        dukcut_engine::render(&timeline, &output, &options)
            .unwrap()
            .cached,
        first.frames
    );
    let moved = load(
        &dir,
        r##", "background": {"angle": 90, "stops": [
              {"color": [{"t": 0, "v": "#ff0000"}, {"t": 2, "v": "#000000"}]},
              {"at": [{"t": 0, "v": 0.3}, {"t": 2, "v": 0.75}], "color": [{"t": 0, "v": "#ff0000"}, {"t": 2, "v": "#000000"}]},
              "#0000ff"]}"##,
        r##"{"id": "scrim", "start": 0, "duration": 4, "position": [-0.75, -0.75],
             "shape": {"size": [0.25, 0.25], "gradient": {"stops": [
               {"color": "#ffffff", "opacity": [{"t": 0, "v": 0}, {"t": 2, "v": 1}]},
               {"color": "#ffffff", "opacity": [{"t": 0, "v": 0}, {"t": 2, "v": 1}]}]}}}"##,
    );
    let again = dukcut_engine::render(&moved, &output, &options).unwrap();
    assert_eq!(again.cached, 20, "only the first two seconds moved");
}

#[test]
fn an_animated_curve_matches_a_fixed_one_of_the_same_points() {
    let dir = workspace("moving_curves");
    let grey = r##""shape": {"size": [1, 1], "color": "#808080"}"##;
    let timeline = load(
        &dir,
        "",
        &format!(
            r#"{{"id": "graded", "start": 0, "duration": 3, {grey},
                 "grade": {{"curves": {{"master": [
                   {{"t": 0, "v": [[0, 0], [0.5, 0.5], [1, 1]]}},
                   {{"t": 2, "v": [[0, 0], [0.5, 0.8], [1, 1]]}}]}}}}}}"#
        ),
    );
    // Mid grey follows its point up: 0.5, 0.65, 0.8 of the way to white.
    for (frame, level) in [(0, 0.5), (10, 0.65), (20, 0.8)] {
        assert_near(
            colour_at(&timeline, frame, 32, 18),
            [level * 255.0; 3],
            3.0,
            &format!("frame {frame}"),
        );
    }
    // Halfway, exactly what the curve through those points gives.
    let fixed = load(
        &dir,
        "",
        &format!(
            r#"{{"id": "graded", "start": 0, "duration": 3, {grey},
                 "grade": {{"curves": {{"master": [[0, 0], [0.5, 0.65], [1, 1]]}}}}}}"#
        ),
    );
    assert_eq!(
        stills::frame(&timeline, 10, None).unwrap(),
        stills::frame(&fixed, 10, None).unwrap()
    );
    let overview = describe::overview(&timeline, None);
    assert!(overview.contains("curves master animated"), "{overview}");
}
