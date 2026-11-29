//! Camera shake: it moves a clip's picture, or on an adjustment clip all
//! that is beneath it, by the core's noise, frame by frame as a function
//! of time alone, so that ranges, pieces, the cache and split clips agree.

use crate::common;

use common::{
    media::make_clip,
    options,
    picture::{assert_near, colour_at},
    project::load_with_compositions,
    workspace,
};
use dukcut_core::{FrameRate, Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader};

/// A green square 40 pixels wide in the middle of the 320×180 canvas, for
/// `seconds`, with `fields`.
fn square(seconds: u32, fields: &str) -> String {
    format!(
        r##"{{"id": "squares", "kind": "video", "clips": [
                {{"id": "green", "shape": {{"size": [0.125, 0.2222], "color": "#00ff00"}}, "start": 0, "duration": {seconds}{fields}}}]}}"##
    )
}

/// Where the brightness of `frame` right of x = 100 is centered: the
/// green square's middle, edges between pixels counted.
fn green_center(timeline: &Timeline, frame: i64) -> [f64; 2] {
    let image = stills::frame(timeline, frame, None).unwrap();
    let (mut sum, mut x, mut y) = (0.0, 0.0, 0.0);
    for row in 0..image.height {
        for column in 100..image.width {
            let [r, g, b] = image.pixel(column, row).map(f64::from);
            let weight = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum += weight;
            x += weight * (column as f64 + 0.5);
            y += weight * (row as f64 + 0.5);
        }
    }
    [x / sum, y / sum]
}

/// The pixels the shake of `clip` moves its picture by at `frame`.
fn jolt_pixels(timeline: &Timeline, track: usize, frame: i64) -> [f64; 2] {
    let clip = &timeline.tracks[track].clips[0];
    let jolt = clip
        .shake
        .as_ref()
        .unwrap()
        .at(clip.local_seconds(frame, timeline.fps));
    jolt.offset.map(|v| v * timeline.height as f64)
}

#[test]
fn a_shaking_clip_moves_by_its_noise_and_no_farther_than_its_amount() {
    let dir = workspace("shake_moves");
    let timeline = load_with_compositions(
        &dir,
        "",
        &square(2, r#", "shake": {"amount": 0.05, "seed": 2}"#),
    );
    let mut moved = 0;
    let mut farthest: f64 = 0.0;
    let mut last = [160.0, 90.0];
    for frame in 0..60 {
        let center = green_center(&timeline, frame);
        let expected = jolt_pixels(&timeline, 0, frame);
        let off = [center[0] - 160.0, center[1] - 90.0];
        for axis in 0..2 {
            assert!(
                (off[axis] - expected[axis]).abs() < 0.5,
                "frame {frame}: at {center:?}, moved by {expected:?}"
            );
            farthest = farthest.max(off[axis].abs());
        }
        moved += (center != last) as usize;
        last = center;
    }
    assert_eq!(moved, 60, "it moves on every frame");
    // 0.05 of 180 pixels at most, and a fair part of that.
    assert!((3.0..=9.0 + 0.5).contains(&farthest), "{farthest}");

    let overview = describe::overview(&timeline, None);
    assert!(overview.contains("shake 0.05 at 12Hz seed 2"), "{overview}");
}

#[test]
fn once_its_amount_is_down_to_zero_the_clip_is_as_if_it_never_shook() {
    let dir = workspace("shake_dies_away");
    let still = load_with_compositions(&dir, "", &square(1, r#", "rotation": 5"#));
    let hit = load_with_compositions(
        &dir,
        "",
        &square(
            1,
            r#", "rotation": 5, "shake": {"amount": [{"t": 0, "v": 0.03}, {"t": 0.25, "v": 0, "ease": "out"}],
                 "rotation": [{"t": 0, "v": 3}, {"t": 0.25, "v": 0}], "scale": [{"t": 0, "v": 0.1}, {"t": 0.25, "v": 0}]}"#,
        ),
    );
    let frame = |timeline: &Timeline, n: i64| stills::frame(timeline, n, None).unwrap();
    for n in [0, 3, 6] {
        assert!(frame(&hit, n) != frame(&still, n), "frame {n} shakes");
    }
    for n in 8..30 {
        assert!(frame(&hit, n) == frame(&still, n), "frame {n} is still");
    }
    assert_eq!(
        dukcut_core::diff::changed_frames(&still, &hit),
        [0..30],
        "the whole clip is another picture"
    );
    let calm = load_with_compositions(
        &dir,
        "",
        &square(1, r#", "rotation": 5, "shake": {"amount": 0}"#),
    );
    assert!(dukcut_core::diff::changed_frames(&still, &calm).is_empty());
}

#[test]
fn a_shaking_adjustment_moves_everything_beneath_it_together() {
    let dir = workspace("shake_adjustment");
    let timeline = load_with_compositions(
        &dir,
        "",
        &format!(
            r##"{{"id": "left", "kind": "video", "clips": [
                    {{"id": "red", "shape": {{"size": [0.25, 1], "color": "#ff0000"}}, "position": [-0.75, 0], "start": 0, "duration": 1}}]}},
                {}, {{"id": "fx", "kind": "video", "clips": [
                    {{"id": "hit", "adjustment": {{}}, "start": 0, "duration": 1, "shake": {{"amount": 0.04}}}}]}}"##,
            square(1, "")
        ),
    );
    let mut moved = 0;
    for frame in 0..30 {
        let expected = jolt_pixels(&timeline, 2, frame);
        let center = green_center(&timeline, frame);
        for axis in 0..2 {
            let off = center[axis] - [160.0, 90.0][axis];
            assert!(
                (off - expected[axis]).abs() < 0.5,
                "frame {frame}: at {center:?}, moved by {expected:?}"
            );
        }
        moved += (expected[0].abs() > 0.5) as usize;
        // The red band beneath moves the same way: its right edge is at 80
        // pixels, the background beyond it.
        let edge = 80.0 + expected[0];
        assert_near(
            colour_at(&timeline, frame, (edge - 2.0) as u32, 90),
            [255, 0, 0],
            &format!("red at frame {frame}"),
        );
        assert_near(
            colour_at(&timeline, frame, (edge + 2.0) as u32, 90),
            [0, 0, 0],
            &format!("beyond red at frame {frame}"),
        );
    }
    assert!(moved > 10, "{moved}");
}

/// Luma along rows 40 and 90 of each frame of a 30 fps file, every 4
/// pixels.
fn lumas(path: &std::path::Path, frames: std::ops::Range<i64>) -> Vec<Vec<i32>> {
    let mut reader = VideoReader::open(path).unwrap();
    frames
        .map(|frame| {
            let picture = reader
                .frame_at(FrameRate::new(30, 1).frame_time(frame))
                .unwrap();
            let (data, stride) = (picture.data(0), picture.stride(0));
            [40, 90]
                .into_iter()
                .flat_map(|y| {
                    (0..320)
                        .step_by(4)
                        .map(move |x| data[y * stride + x] as i32)
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_range_renders_the_same_shake_as_the_whole() {
    let dir = workspace("shake_range");
    let timeline = load_with_compositions(
        &dir,
        "",
        &square(
            3,
            r#", "shake": {"amount": 0.05, "rotation": 4, "frequency": 8}"#,
        ),
    );
    let plain = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let (full, part) = (dir.join("full.mp4"), dir.join("part.mp4"));
    dukcut_engine::render(&timeline, &full, &plain).unwrap();
    let range = 47..77;
    dukcut_engine::render(
        &timeline,
        &part,
        &RenderOptions {
            frames: Some(range.clone()),
            ..plain.clone()
        },
    )
    .unwrap();
    let (whole, part) = (lumas(&full, range.clone()), lumas(&part, 0..30));
    for (n, (a, b)) in whole.iter().zip(&part).enumerate() {
        let off = a.iter().zip(b).map(|(a, b)| (a - b).abs()).max().unwrap();
        assert!(off <= 3, "frame {}: off by {off}", range.start + n as i64);
    }
}

#[test]
fn shaking_footage_is_never_copied_and_its_seed_is_part_of_the_pieces() {
    let dir = workspace("shake_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |fields: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3{fields}}}]}}]}}"#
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
    assert_eq!(render(&write("")).copied, 90);
    assert_eq!(
        render(&write(r#", "shake": {"amount": 0}"#)).copied,
        90,
        "a shake that never moves changes nothing"
    );
    let shaking = r#", "scale": 1.1, "shake": {"amount": 0.02}"#;
    let first = render(&write(shaking));
    assert_eq!((first.copied, first.cached), (0, 0));
    let again = render(&write(shaking));
    assert_eq!(again.cached, again.frames, "the same shake is found again");
    let other = render(&write(
        r#", "scale": 1.1, "shake": {"amount": 0.02, "seed": 1}"#,
    ));
    assert_eq!(other.cached, 0, "another seed is another picture");
}

#[test]
fn splitting_a_shaking_clip_leaves_every_frame_as_it_was() {
    let dir = workspace("shake_split");
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                "tracks": [{}]}}"#,
            square(
                2,
                r#", "shake": {"amount": [{"t": 0, "v": 0.05}, {"t": 2, "v": 0.01}], "rotation": 2, "scale": 0.05}"#
            )
        ),
    )
    .unwrap();
    let mut project = dukcut_engine::read(&path).unwrap();
    let whole = dukcut_engine::resolve(&project, &path).unwrap();
    for op in [
        r#"{"op": "split", "clip": "green", "at": 0.7}"#,
        r#"{"op": "trim", "clip": "green_2", "head": 0.5}"#,
    ] {
        dukcut_core::edit::apply(&mut project, &serde_json::from_str(op).unwrap()).unwrap();
    }
    let cut = dukcut_engine::resolve(&project, &path).unwrap();
    let frame = |timeline: &Timeline, n: i64| stills::frame(timeline, n, None).unwrap();
    // Frames 0 to 20 are the first half, 21 to 35 trimmed away, the rest
    // the second half.
    for n in (0..21).chain(36..60) {
        assert!(frame(&whole, n) == frame(&cut, n), "frame {n}");
    }
}

#[test]
fn check_judges_shaking_text_where_the_shake_can_take_it() {
    if !common::has_font() {
        return;
    }
    let dir = workspace("shake_check");
    let codes = |shake: &str| {
        let timeline = load_with_compositions(
            &dir,
            "",
            &format!(
                r#"{{"id": "words", "kind": "video", "clips": [
                    {{"id": "title", "text": {{"content": "Hi"}}, "position": [0.6, 0], "start": 0, "duration": 1{shake}}}]}}"#
            ),
        );
        let quick = dukcut_engine::check::CheckOptions {
            pictures: false,
            audio: false,
            ..Default::default()
        };
        let mut codes: Vec<&str> = dukcut_engine::check::check(&timeline, &quick)
            .unwrap()
            .into_iter()
            .map(|finding| finding.code)
            .filter(|code| code.starts_with("text_") || *code == "unsafe_area")
            .collect();
        codes.dedup();
        codes
    };
    assert!(codes("").is_empty(), "{:?}", codes(""));
    assert_eq!(codes(r#", "shake": {"amount": 0.5}"#), ["text_clipped"]);
}
