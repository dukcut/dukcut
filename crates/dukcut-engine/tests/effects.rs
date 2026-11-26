//! Color correction and effects on clips: what each does to the picture,
//! on media, text and shapes, and that they keep the copy plan and the
//! piece cache honest.

mod common;

use std::path::Path;

use common::{RATE, make_clip, options, workspace};
use dukcut_core::{FrameRate, Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader, Writer};

fn load(dir: &Path, assets: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "assets": {{{assets}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// The R'G'B' at `(x, y)` of output frame `frame`.
fn colour(timeline: &Timeline, frame: i64, (x, y): (u32, u32)) -> [i32; 3] {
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

/// A 320×180 source, black on the left half and white on the right.
fn make_halves(path: &Path, frames: u32) {
    let mut writer = Writer::create(
        path,
        320,
        180,
        FrameRate::new(30, 1),
        Some(RATE),
        &options(),
    )
    .unwrap();
    for _ in 0..frames {
        writer
            .write_video(|[y, u, v], strides| {
                for row in y.chunks_mut(strides[0]).take(180) {
                    row[..160].fill(16);
                    row[160..320].fill(235);
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
        writer
            .write_audio(&vec![0.0; (RATE / 30 * 2) as usize])
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn grade_changes_colours_and_can_be_animated() {
    let dir = workspace("grade");
    let timeline = load(
        &dir,
        "",
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "mono", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 1,
             "grade": {"saturation": 0}},
            {"id": "lift", "shape": {"size": [1, 1], "color": "#404040"}, "start": 1, "duration": 1,
             "grade": {"brightness": 0.25}},
            {"id": "warm", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 2, "duration": 1,
             "grade": {"temperature": 0.5}},
            {"id": "fading", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 3, "duration": 2,
             "grade": {"saturation": [{"t": 0, "v": 1}, {"t": 1, "v": 0}]}},
            {"id": "turned", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 5, "duration": 1,
             "grade": {"hue": 180}}]}"##,
    );
    let middle = (160, 90);
    // Red's luma is 0.2126 of white.
    assert_near(
        colour(&timeline, 15, middle),
        [55, 55, 55],
        "black and white",
    );
    assert_near(colour(&timeline, 45, middle), [128, 128, 128], "brightness");
    let [r, g, b] = colour(&timeline, 75, middle);
    assert!(
        r >= 250 && g > b + 15 && b < 235,
        "warmer white: {r} {g} {b}"
    );
    assert_near(colour(&timeline, 90, middle), [255, 0, 0], "the first key");
    assert_near(
        colour(&timeline, 135, middle),
        [55, 55, 55],
        "after the last",
    );
    // Half a turn keeps luma and points chroma the other way: cyan-ish.
    let [r, g, b] = colour(&timeline, 165, middle);
    assert!(r < 10 && g > 60 && b > 60, "opposite of red: {r} {g} {b}");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("saturation 0") && overview.contains("saturation animated"),
        "{overview}"
    );
}

#[test]
fn blur_keeps_the_edges_of_opaque_pictures_and_softens_outlines() {
    let dir = workspace("blur");
    make_halves(&dir.join("halves.mp4"), 30);
    make_clip(&dir.join("white.mp4"), 30, 30, &options(), |_| 235, |_| 0.0);
    let timeline = load(
        &dir,
        r#""halves": {"path": "halves.mp4"}, "white": {"path": "white.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "soft", "asset": "halves", "start": 0, "duration": 1, "effects": {"blur": 0.05}},
            {"id": "small", "asset": "white", "start": 1, "duration": 1, "scale": 0.5, "effects": {"blur": 0.05}},
            {"id": "box", "shape": {"size": [0.5, 0.5]}, "start": 2, "duration": 1, "effects": {"blur": 0.05}}]}"##,
    );
    let luma = |frame: i64, x: u32| colour(&timeline, frame, (x, 90))[0];

    // The edge between the halves turns into a ramp; the picture's own
    // edges keep their colour.
    assert!(luma(15, 0) <= 2 && luma(15, 319) >= 253);
    let ramp: Vec<i32> = (148..172).map(|x| luma(15, x)).collect();
    assert!(ramp.windows(2).all(|pair| pair[0] <= pair[1]), "{ramp:?}");
    assert!(luma(15, 152) > 2 && luma(15, 167) < 253, "{ramp:?}");

    // A smaller opaque picture stays a sharp rectangle (80 to 240).
    assert!(luma(45, 81) >= 250, "inside the edge: {}", luma(45, 81));
    assert!(luma(45, 78) <= 2, "outside it: {}", luma(45, 78));

    // A shape's outline softens and spreads past it.
    assert!(luma(75, 160) >= 250);
    assert!(
        (100..156).contains(&luma(75, 80)),
        "on the edge: {}",
        luma(75, 80)
    );
    assert!(luma(75, 76) > 10, "past it: {}", luma(75, 76));
    assert!(luma(75, 40) <= 2);
}

#[test]
fn sharpen_and_vignette() {
    let dir = workspace("vignette");
    make_halves(&dir.join("halves.mp4"), 60);
    let timeline = load(
        &dir,
        r#""halves": {"path": "halves.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "crisp", "asset": "halves", "start": 0, "duration": 1, "grade": {"brightness": 0.2, "contrast": 0.5},
             "effects": {"sharpen": 1}},
            {"id": "dark", "shape": {"size": [1, 1]}, "start": 1, "duration": 1, "effects": {"vignette": 1}}]}"##,
    );
    let luma = |frame: i64, (x, y): (u32, u32)| colour(&timeline, frame, (x, y))[0];
    // Sharpening overshoots on each side of the edge.
    let (dark, light) = (luma(15, (100, 90)), luma(15, (220, 90)));
    assert!(
        luma(15, (159, 90)) < dark - 5,
        "{dark} {}",
        luma(15, (159, 90))
    );
    assert!(
        luma(15, (160, 90)) > light + 5,
        "{light} {}",
        luma(15, (160, 90))
    );

    assert!(luma(45, (160, 90)) >= 250, "the middle stays");
    assert!(luma(45, (1, 1)) < 30, "the corners go dark");
    assert!(luma(45, (160, 1)) > luma(45, (1, 1)));
}

#[test]
fn graded_clips_are_not_copied_and_changes_reach_the_cache() {
    let dir = workspace("grade_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |grade: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3{grade}}}]}}]}}"#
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
    let middle = |output: &Path| {
        let mut reader = VideoReader::open(output).unwrap();
        let picture = reader
            .frame_at(FrameRate::new(30, 1).frame_time(45))
            .unwrap();
        picture.data(0)[90 * picture.stride(0) + 160] as i32
    };

    let plain = dukcut_engine::render(&write(""), &output, &options).unwrap();
    assert!(plain.copied > 0, "an untouched clip is copied");
    assert!((middle(&output) - 100).abs() <= 2);

    // A neutral grade changes nothing, so it is still copied.
    let neutral = write(r#", "grade": {"saturation": 1}, "effects": {}"#);
    let again = dukcut_engine::render(&neutral, &output, &options).unwrap();
    assert_eq!(again.copied, plain.copied);

    let brighter = dukcut_engine::render(
        &write(r#", "grade": {"brightness": 0.1}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!((brighter.copied, brighter.cached), (0, 0));
    // 21.9 code values brighter.
    assert!((middle(&output) - 122).abs() <= 2, "{}", middle(&output));

    let more = dukcut_engine::render(
        &write(r#", "grade": {"brightness": 0.2}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!(more.cached, 0, "another grade is another picture");
    assert!((middle(&output) - 144).abs() <= 2, "{}", middle(&output));
    let same = dukcut_engine::render(
        &write(r#", "grade": {"brightness": 0.2}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!(same.cached, same.frames);
}
