//! `blend`: every mode against R'G'B' worked out by hand on flat colors,
//! with partial opacity, inside compositions and transitions, and what it
//! does to the copy plan and the piece cache.

mod common;

use std::path::Path;

use common::{make_clip, options, workspace};
use dukcut_core::{Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::EncodeOptions;

fn project(dir: &Path, compositions: &str, tracks: &str) -> std::path::PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

fn load(dir: &Path, compositions: &str, tracks: &str) -> Timeline {
    dukcut_engine::load(&project(dir, compositions, tracks)).unwrap()
}

/// The R'G'B' at `(x, y)` of output frame `frame`.
fn colour_at(timeline: &Timeline, frame: i64, x: u32, y: u32) -> [i32; 3] {
    stills::frame(timeline, frame, None)
        .unwrap()
        .pixel(x, y)
        .map(i32::from)
}

fn colour(timeline: &Timeline, frame: i64) -> [i32; 3] {
    colour_at(timeline, frame, 160, 90)
}

#[track_caller]
fn assert_near(found: [i32; 3], expected: [i32; 3], what: &str) {
    assert!(
        found.iter().zip(expected).all(|(f, e)| (f - e).abs() <= 4),
        "{what}: {found:?}, expected {expected:?}"
    );
}

const BACKDROP: [u8; 3] = [60, 140, 200];
const SOURCE: [u8; 3] = [200, 100, 50];

/// Each mode by its formula on R'G'B' from 0 to 1, as the W3C compositing
/// spec writes it: `b` the backdrop, `s` the source.
fn by_hand(mode: &str, b: f64, s: f64) -> f64 {
    match mode {
        "normal" => s,
        "multiply" => b * s,
        "screen" => b + s - b * s,
        "overlay" if b <= 0.5 => 2.0 * b * s,
        "overlay" => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
        "soft_light" if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
        "soft_light" => {
            let d = if b <= 0.25 {
                ((16.0 * b - 12.0) * b + 4.0) * b
            } else {
                b.sqrt()
            };
            b + (2.0 * s - 1.0) * (d - b)
        }
        "darken" => b.min(s),
        "lighten" => b.max(s),
        "add" => (b + s).min(1.0),
        "difference" => (b - s).abs(),
        _ => unreachable!(),
    }
}

fn expected(mode: &str, opacity: f64) -> [i32; 3] {
    std::array::from_fn(|i| {
        let (b, s) = (BACKDROP[i] as f64 / 255.0, SOURCE[i] as f64 / 255.0);
        let blended = b + opacity * (by_hand(mode, b, s) - b);
        (blended * 255.0).round() as i32
    })
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

const MODES: [&str; 9] = [
    "normal",
    "multiply",
    "screen",
    "overlay",
    "soft_light",
    "darken",
    "lighten",
    "add",
    "difference",
];

#[test]
fn every_mode_blends_as_its_formula_says() {
    let dir = workspace("blend_modes");
    let count = MODES.len() + 2;
    let mut clips: Vec<String> = MODES
        .iter()
        .enumerate()
        .map(|(n, mode)| {
            format!(
                r#"{{"id": "{mode}", "shape": {{"size": [1, 1], "color": "{}"}}, "start": {n}, "duration": 1, "blend": "{mode}"}}"#,
                hex(SOURCE)
            )
        })
        .collect();
    // Partly opaque, and smaller than the canvas.
    clips.push(format!(
        r#"{{"id": "half", "shape": {{"size": [1, 1], "color": "{}"}}, "start": {}, "duration": 1, "blend": "screen", "opacity": 0.5}}"#,
        hex(SOURCE),
        MODES.len()
    ));
    clips.push(format!(
        r#"{{"id": "small", "shape": {{"size": [0.5, 0.5], "color": "{}"}}, "start": {}, "duration": 1, "blend": "multiply"}}"#,
        hex(SOURCE),
        MODES.len() + 1
    ));
    let timeline = load(
        &dir,
        "",
        &format!(
            r#"{{"id": "under", "kind": "video", "clips": [
                {{"id": "backdrop", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 0, "duration": {count}}}]}},
               {{"id": "over", "kind": "video", "clips": [{}]}}"#,
            hex(BACKDROP),
            clips.join(",")
        ),
    );
    for (n, mode) in MODES.iter().enumerate() {
        let frame = 30 * n as i64 + 15;
        assert_near(colour(&timeline, frame), expected(mode, 1.0), mode);
    }
    let half = 30 * MODES.len() as i64 + 15;
    assert_near(
        colour(&timeline, half),
        expected("screen", 0.5),
        "screen at half opacity",
    );
    let small = half + 30;
    assert_near(
        colour(&timeline, small),
        expected("multiply", 1.0),
        "inside a small shape",
    );
    assert_near(
        colour_at(&timeline, small, 10, 10),
        BACKDROP.map(i32::from),
        "outside it the backdrop is untouched",
    );
    // `describe` names the mode.
    let overview = describe::overview(&timeline, None);
    assert!(overview.contains("blend soft_light"), "{overview}");
}

#[test]
fn blends_inside_compositions_see_only_the_composition() {
    let dir = workspace("blend_nested");
    let outer: [u8; 3] = [0, 0, 255];
    let compositions = format!(
        r#""framed": {{"tracks": [
            {{"id": "f_under", "kind": "video", "clips": [
                {{"id": "f_backdrop", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 0, "duration": 4}}]}},
            {{"id": "f_over", "kind": "video", "clips": [
                {{"id": "f_multiply", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 0, "duration": 4, "blend": "multiply"}}]}}]}},
           "bare": {{"tracks": [
            {{"id": "b_over", "kind": "video", "clips": [
                {{"id": "b_multiply", "shape": {{"size": [0.5, 0.5], "color": "{}"}}, "start": 0, "duration": 4, "blend": "multiply"}}]}}]}}"#,
        hex(BACKDROP),
        hex(SOURCE),
        hex(SOURCE)
    );
    let timeline = load(
        &dir,
        &compositions,
        &format!(
            r#"{{"id": "outside", "kind": "video", "clips": [
                {{"id": "blue", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 0, "duration": 4}}]}},
               {{"id": "groups", "kind": "video", "clips": [
                {{"id": "framed_small", "composition": "framed", "start": 0, "duration": 1, "scale": 0.5}},
                {{"id": "bare_as_is", "composition": "bare", "start": 1, "duration": 1}},
                {{"id": "bare_moved", "composition": "bare", "start": 2, "duration": 1, "position": [0.1, 0]}},
                {{"id": "group_blends", "composition": "bare", "start": 3, "duration": 1, "blend": "multiply"}}]}}"#,
            hex(outer)
        ),
    );
    // The multiply inside works on the composition's own backdrop.
    assert_near(
        colour(&timeline, 15),
        expected("multiply", 1.0),
        "drawn apart",
    );
    assert_near(
        colour_at(&timeline, 15, 10, 10),
        outer.map(i32::from),
        "around it",
    );
    // With nothing beneath it in the composition, the clip shows as it
    // is, whether the composition is shown as it is or moved.
    assert_near(
        colour(&timeline, 45),
        SOURCE.map(i32::from),
        "nothing beneath, in place",
    );
    assert_near(
        colour_at(&timeline, 45, 10, 10),
        outer.map(i32::from),
        "around it, in place",
    );
    assert_near(
        colour(&timeline, 75),
        SOURCE.map(i32::from),
        "nothing beneath, moved",
    );
    // The clip that plays it can blend the whole: source times blue.
    let multiplied: [i32; 3] =
        std::array::from_fn(|i| ((SOURCE[i] as f64 * outer[i] as f64) / 255.0).round() as i32);
    assert_near(colour(&timeline, 105), multiplied, "the group multiplies");
    assert_near(
        colour_at(&timeline, 105, 10, 10),
        outer.map(i32::from),
        "transparent around it",
    );
}

#[test]
fn a_transition_into_a_blended_clip_mixes_the_two_results() {
    let dir = workspace("blend_transition");
    let first = [20, 200, 40];
    let timeline = load(
        &dir,
        "",
        &format!(
            r#"{{"id": "under", "kind": "video", "clips": [
                {{"id": "backdrop", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 0, "duration": 4}}]}},
               {{"id": "over", "kind": "video", "clips": [
                {{"id": "a", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 0, "duration": 2}},
                {{"id": "b", "shape": {{"size": [1, 1], "color": "{}"}}, "start": 2, "duration": 2, "blend": "multiply",
                 "transition": {{"kind": "dissolve", "duration": 1}}}}]}}"#,
            hex(BACKDROP),
            hex(first),
            hex(SOURCE)
        ),
    );
    // 15 frames each side of the cut at 60; at frame 60 it is 15.5/30 through.
    let progress = 15.5 / 30.0;
    let multiplied = expected("multiply", 1.0);
    let mixed: [i32; 3] = std::array::from_fn(|i| {
        (first[i] as f64 + progress * (multiplied[i] as f64 - first[i] as f64)).round() as i32
    });
    assert_near(colour(&timeline, 60), mixed, "halfway through the dissolve");
    assert_near(colour(&timeline, 100), multiplied, "after it");
}

#[test]
fn blended_clips_are_not_copied_and_their_mode_reaches_the_cache() {
    let dir = workspace("blend_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |clip: &str, over: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3{clip}}}]}},
                      {{"id": "v2", "kind": "video", "clips": [{over}]}}]}}"#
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

    let plain = render(&write("", ""));
    assert_eq!(plain.copied, 90, "an untouched clip is copied");
    assert_eq!(render(&write(r#", "blend": "normal""#, "")).copied, 90);
    assert_eq!(render(&write(r#", "blend": "multiply""#, "")).copied, 0);
    // A blended clip over it for the middle second leaves the rest copied.
    let band = |mode: &str| {
        format!(
            r##"{{"id": "band", "shape": {{"size": [1, 1], "color": "#ff8040"}}, "start": 1, "duration": 1, "blend": "{mode}"}}"##
        )
    };
    let screened = render(&write("", &band("screen")));
    assert_eq!(screened.copied, 60);
    let again = render(&write("", &band("screen")));
    assert_eq!(
        again.cached,
        again.frames - again.copied,
        "the same blend is cached"
    );
    let multiplied = render(&write("", &band("multiply")));
    assert_eq!(multiplied.cached, 0, "another mode is another picture");
}
