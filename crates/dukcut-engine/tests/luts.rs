//! `grade.curves` and `grade.lut`: what they do to the picture on shapes,
//! media and compositions, that a bad `.cube` file is a validation issue,
//! and that they keep the copy plan and the piece cache honest.

mod common;

use std::path::Path;

use common::{make_clip, options, workspace};
use dukcut_core::{FrameRate, Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader};

/// Writes a 3D `.cube` LUT of `size` entries per axis made by `f`.
fn write_cube(path: &Path, size: usize, f: impl Fn([f64; 3]) -> [f64; 3]) {
    let mut text = String::from("TITLE \"test\"\n# made by the tests\nLUT_3D_SIZE ");
    text.push_str(&format!("{size}\n"));
    let step = 1.0 / (size - 1) as f64;
    for b in 0..size {
        for g in 0..size {
            for r in 0..size {
                let [x, y, z] = f([r as f64 * step, g as f64 * step, b as f64 * step]);
                text.push_str(&format!("{x:.6} {y:.6} {z:.6}\n"));
            }
        }
    }
    std::fs::write(path, text).unwrap();
}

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

/// The R'G'B' at the middle of output frame `frame`.
fn colour(timeline: &Timeline, frame: i64) -> [i32; 3] {
    stills::frame(timeline, frame, None)
        .unwrap()
        .pixel(160, 90)
        .map(i32::from)
}

#[track_caller]
fn assert_near(found: [i32; 3], expected: [i32; 3], what: &str) {
    assert!(
        found.iter().zip(expected).all(|(f, e)| (f - e).abs() <= 4),
        "{what}: {found:?}, expected {expected:?}"
    );
}

#[test]
fn luts_change_colours_by_their_table_and_intensity() {
    let dir = workspace("lut_colours");
    write_cube(&dir.join("identity.cube"), 17, |rgb| rgb);
    write_cube(&dir.join("swap.cube"), 2, |[r, g, b]| [b, g, r]);
    write_cube(&dir.join("invert.cube"), 33, |rgb| rgb.map(|c| 1.0 - c));
    let shape = |id: &str, start: u32, color: &str, grade: &str| {
        format!(
            r##"{{"id": "{id}", "shape": {{"size": [1, 1], "color": "{color}"}}, "start": {start}, "duration": 1, "grade": {grade}}}"##
        )
    };
    let clips = [
        shape("plain", 0, "#c86432", "{}"),
        shape("same", 1, "#c86432", r#"{"lut": {"path": "identity.cube"}}"#),
        shape("swapped", 2, "#ff0000", r#"{"lut": {"path": "swap.cube"}}"#),
        shape("inverted", 3, "#ffffff", r#"{"lut": {"path": "invert.cube"}}"#),
        shape("half", 4, "#ffffff", r#"{"lut": {"path": "invert.cube", "intensity": 0.5}}"#),
        shape("none", 5, "#ff0000", r#"{"lut": {"path": "swap.cube", "intensity": 0}}"#),
        shape(
            "ramp",
            6,
            "#ffffff",
            r#"{"lut": {"path": "invert.cube", "intensity": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}}"#,
        ),
        // The LUT applies after the basic corrections: black and white
        // first, so the swap has nothing left to swap.
        shape(
            "after",
            7,
            "#ff0000",
            r#"{"saturation": 0, "lut": {"path": "swap.cube"}}"#,
        ),
    ]
    .join(",");
    let timeline = load(
        &dir,
        "",
        &format!(r#"{{"id": "v", "kind": "video", "clips": [{clips}]}}"#),
    );
    let plain = colour(&timeline, 15);
    assert_near(plain, [200, 100, 50], "no grade");
    let same = colour(&timeline, 45);
    assert!(
        same.iter().zip(plain).all(|(a, b)| (a - b).abs() <= 1),
        "an identity LUT keeps colours within rounding: {same:?} {plain:?}"
    );
    assert_near(colour(&timeline, 75), [0, 0, 255], "red and blue swapped");
    assert_near(colour(&timeline, 105), [0, 0, 0], "white inverted");
    assert_near(colour(&timeline, 135), [128, 128, 128], "halfway");
    assert_near(colour(&timeline, 165), [255, 0, 0], "intensity 0");
    assert_near(
        colour(&timeline, 180),
        [255, 255, 255],
        "the ramp's first key",
    );
    // Half a second in, the ramp is halfway.
    assert_near(colour(&timeline, 195), [128, 128, 128], "the ramp's middle");
    assert_near(colour(&timeline, 225), [54, 54, 54], "grade, then LUT");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("lut swap.cube") && overview.contains("lut invert.cube at 0.5"),
        "{overview}"
    );
}

#[test]
fn curves_map_levels_and_luts_work_inside_compositions() {
    let dir = workspace("lut_curves");
    write_cube(&dir.join("swap.cube"), 2, |[r, g, b]| [b, g, r]);
    let timeline = load(
        &dir,
        r##""red": {"tracks": [{"id": "inside", "kind": "video", "clips": [
            {"id": "red_box", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 2}]}]}"##,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "darker", "shape": {"size": [1, 1], "color": "#808080"}, "start": 0, "duration": 1,
             "grade": {"curves": {"master": [[0, 0], [0.5, 0.25], [1, 1]]}}},
            {"id": "less_red", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 1, "duration": 1,
             "grade": {"curves": {"r": [[0, 0], [1, 0.5]]}}},
            {"id": "both", "shape": {"size": [1, 1], "color": "#808080"}, "start": 2, "duration": 1,
             "grade": {"curves": {"master": [[0, 0], [0.5, 0.25], [1, 1]], "b": [[0, 0], [0.25, 0.5], [1, 1]]}}},
            {"id": "level", "shape": {"size": [1, 1], "color": "#808080"}, "start": 3, "duration": 1,
             "grade": {"curves": {"master": [[0, 0], [0.5, 0.5], [1, 1]]}}},
            {"id": "nested", "composition": "red", "start": 4, "duration": 1,
             "grade": {"lut": {"path": "swap.cube"}}},
            {"id": "nested_half", "composition": "red", "start": 5, "duration": 1, "scale": 0.5,
             "grade": {"lut": {"path": "swap.cube"}}}]}"##,
    );
    // 0.502 through the master curve is just over a quarter.
    assert_near(colour(&timeline, 15), [64, 64, 64], "master curve");
    assert_near(colour(&timeline, 45), [128, 255, 255], "red curve");
    // The master curve first, then blue's: a quarter becomes a half.
    assert_near(colour(&timeline, 75), [64, 64, 128], "master, then blue");
    assert_near(colour(&timeline, 105), [128, 128, 128], "identity curve");
    assert_near(
        colour(&timeline, 135),
        [0, 0, 255],
        "composition shown as it is",
    );
    assert_near(
        colour(&timeline, 165),
        [0, 0, 255],
        "composition drawn apart",
    );
    assert!(timeline.tracks[0].clips[3].grade.is_neutral());

    let overview = describe::overview(&timeline, None);
    assert!(overview.contains("curves master/b"), "{overview}");
}

#[test]
fn a_missing_or_malformed_cube_is_a_validation_issue() {
    let dir = workspace("lut_issues");
    std::fs::write(dir.join("short.cube"), "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n").unwrap();
    std::fs::write(dir.join("words.cube"), "LUT_3D_SIZE 2\nhello\n").unwrap();
    let path = project(
        &dir,
        "",
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "a", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "grade": {"lut": {"path": "nowhere.cube"}}},
            {"id": "b", "shape": {"size": [1, 1]}, "start": 1, "duration": 1, "grade": {"lut": {"path": "short.cube"}}},
            {"id": "c", "shape": {"size": [1, 1]}, "start": 2, "duration": 1, "grade": {"lut": {"path": "words.cube"}}}]}"#,
    );
    let issues = dukcut_engine::load(&path).unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("lut_unreadable", "/tracks/0/clips/0/grade/lut/path"),
            ("invalid_lut", "/tracks/0/clips/1/grade/lut/path"),
            ("invalid_lut", "/tracks/0/clips/2/grade/lut/path"),
        ]
    );
    assert!(
        issues[1].message.contains("has 2 entries"),
        "{}",
        issues[1].message
    );
    assert!(
        issues[2].message.contains("line 2"),
        "{}",
        issues[2].message
    );
    assert!(issues.iter().all(|issue| issue.hint.is_some()));
}

#[test]
fn lut_clips_are_not_copied_and_new_cube_contents_reach_the_cache() {
    let dir = workspace("lut_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    write_cube(&dir.join("look.cube"), 9, |rgb| rgb.map(|c| 1.0 - c));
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

    // Settings that change nothing keep the copy.
    let neutral = write(
        r#", "grade": {"lut": {"path": "look.cube", "intensity": 0}, "curves": {"master": [[0, 0], [1, 1]]}}"#,
    );
    let again = dukcut_engine::render(&neutral, &output, &options).unwrap();
    assert_eq!(again.copied, plain.copied);

    let graded = r#", "grade": {"lut": {"path": "look.cube"}}"#;
    let inverted = dukcut_engine::render(&write(graded), &output, &options).unwrap();
    assert_eq!((inverted.copied, inverted.cached), (0, 0));
    // Code value 100 inverted inside the limited range: 16 + 235 - 100.
    assert!((middle(&output) - 151).abs() <= 2, "{}", middle(&output));
    let same = dukcut_engine::render(&write(graded), &output, &options).unwrap();
    assert_eq!(same.cached, same.frames);

    // The same path with other contents is another picture.
    write_cube(&dir.join("look.cube"), 9, |rgb| rgb.map(|c| c * 0.5));
    let edited = dukcut_engine::render(&write(graded), &output, &options).unwrap();
    assert_eq!(
        edited.cached, 0,
        "an edited .cube file is not served from the cache"
    );
    // Half of 84 / 219 above black.
    assert!((middle(&output) - 58).abs() <= 2, "{}", middle(&output));

    let curves = dukcut_engine::render(
        &write(r#", "grade": {"curves": {"master": [[0, 0], [1, 0.5]]}}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!(curves.copied, 0, "curves change the picture");
    let half = dukcut_engine::render(
        &write(r#", "grade": {"lut": {"path": "look.cube", "intensity": 0.5}}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!(half.cached, 0, "another intensity is another picture");
}
