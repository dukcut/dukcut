//! End-to-end: build source media, render a project, decode the result.
//!
//! Every source frame is a flat picture whose brightness encodes its frame
//! number, so reading a pixel of the output tells exactly which source frame
//! landed there.

use std::path::Path;

use dukcut_core::{FrameRate, Time};
use dukcut_engine::{EncodeOptions, RenderOptions};
use dukcut_media::{CopySource, VideoReader};

use crate::common;

use common::{
    RATE,
    media::{make_clip, make_source},
    options,
    picture::middle_luma,
    sound::loudness,
    workspace,
};

#[test]
fn cuts_land_on_the_exact_source_frames() {
    let dir = workspace("cuts");
    make_source(&dir.join("a.mp4"), 30, 90, 20, 2);
    make_source(&dir.join("b.mp4"), 25, 50, 30, 3);
    std::fs::write(
        dir.join("project.json"),
        r#"{
            "version": 1,
            "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}, "b": {"path": "b.mp4"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [
                {"id": "c1", "asset": "a", "start": 0, "in": 1, "duration": 1},
                {"id": "c2", "asset": "b", "start": 1, "in": 0.4, "duration": 1, "mute": true}
            ]}]
        }"#,
    )
    .unwrap();

    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let output = dir.join("out.mp4");
    let render = |frames| RenderOptions {
        encode: options(),
        frames,
        ..Default::default()
    };
    let stats = dukcut_engine::render(&timeline, &output, &render(None)).unwrap();
    assert_eq!(stats.frames, 60);

    let info = dukcut_media::probe(&output).unwrap();
    assert!(
        (info.duration.as_secs_f64() - 2.0).abs() < 0.03,
        "duration {}",
        info.duration
    );
    assert_eq!(
        info.audio
            .as_ref()
            .map(|audio| (audio.sample_rate, audio.channels)),
        Some((RATE, 2))
    );

    // c1 shows source frame 30 + k; c2 shows the 25 fps frame on screen at 0.4 s + k/30.
    let a = |frame: i64| 20 + 2 * frame as i32;
    let b = |frame: i64| 30 + 3 * frame as i32;
    let expected = [
        (0, a(30)),
        (1, a(31)),
        (29, a(59)),
        (30, b(10)),
        (33, b(12)),
        (59, b(34)),
    ];
    let mut reader = VideoReader::open(&output).unwrap();
    for (frame, luma) in expected {
        let found = middle_luma(&mut reader, frame);
        assert!(
            (found - luma).abs() <= 1,
            "output frame {frame}: luma {found}, expected {luma}"
        );
    }

    // The first clip plays its tone (0.5 peak ≈ 0.35 RMS); the second is muted.
    let playing = loudness(&output, 0.2, 0.6);
    let muted = loudness(&output, 1.2, 0.6);
    assert!((playing - 0.35).abs() < 0.03, "first clip RMS {playing}");
    assert!(muted < 0.01, "muted clip RMS {muted}");

    // Rendering a range starts mid-timeline on the right frame.
    let part = dir.join("part.mp4");
    let stats = dukcut_engine::render(&timeline, &part, &render(Some(33..48))).unwrap();
    assert_eq!(stats.frames, 15);
    let mut reader = VideoReader::open(&part).unwrap();
    assert!((middle_luma(&mut reader, 0) - b(12)).abs() <= 1);
}

/// Asserts that output frame `frame` of `path` shows source frame `source`
/// of a clip made with base 20 and step 1, for every pair given.
fn assert_source_frames(path: &Path, expected: impl IntoIterator<Item = (i64, i64)>) {
    let mut reader = VideoReader::open(path).unwrap();
    for (frame, source) in expected {
        let found = middle_luma(&mut reader, frame);
        assert!(
            (found - (20 + source as i32)).abs() <= 1,
            "output frame {frame}: luma {found}, expected source frame {source}"
        );
    }
}

#[test]
fn whole_groups_of_pictures_are_copied_and_cuts_stay_exact() {
    let dir = workspace("copy");
    // B-frames, so packets are stored out of display order.
    let source = EncodeOptions {
        preset: Some("veryfast".into()),
        crf: Some(8),
        keyframe_interval: Some(30),
        ..Default::default()
    };
    make_clip(
        &dir.join("a.mp4"),
        30,
        150,
        &source,
        |n| (20 + n) as u8,
        |_| 0.5,
    );
    // The expectations below follow from where x264 put the keyframes.
    let (packets, _) = CopySource::open(dir.join("a.mp4"))
        .unwrap()
        .unwrap()
        .scan(Time::ZERO, Time::from_secs_f64(9.0))
        .unwrap();
    let keyframes: Vec<i64> = packets
        .iter()
        .filter(|p| p.key)
        .map(|p| p.time.round_to_frame(FrameRate::new(30, 1)))
        .collect();
    assert_eq!(keyframes, [0, 29, 58, 87, 116, 145]);
    make_source(&dir.join("small.mp4"), 30, 30, 200, 0);

    let project = |overlay: &str| {
        let json = format!(
            r#"{{
                "version": 1,
                "output": {{"width": 320, "height": 180, "fps": 30}},
                "assets": {{"a": {{"path": "a.mp4"}}, "small": {{"path": "small.mp4"}}}},
                "tracks": [
                    {{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c1", "asset": "a", "start": 0, "in": 0.5, "duration": 3}},
                        {{"id": "c2", "asset": "a", "start": 3, "in": 4, "duration": 1}}]}},
                    {{"id": "v2", "kind": "video", "clips": [{overlay}]}}
                ]
            }}"#
        );
        std::fs::write(dir.join("project.json"), json).unwrap();
        dukcut_engine::load(&dir.join("project.json")).unwrap()
    };
    // c1 shows source frames 15..105 and c2 frames 120..150.
    let shown = |frame: i64| if frame < 90 { frame + 15 } else { frame + 30 };
    let output = dir.join("out.mp4");
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };

    // Groups 29..58 and 58..87 lie whole inside c1, and 145..150 inside c2.
    let stats = dukcut_engine::render(&project(""), &output, &options).unwrap();
    assert_eq!((stats.frames, stats.copied), (120, 63));
    assert_source_frames(&output, (0..120).map(|frame| (frame, shown(frame))));
    let info = dukcut_media::probe(&output).unwrap();
    assert!(
        (info.duration.as_secs_f64() - 4.0).abs() < 0.03,
        "duration {}",
        info.duration
    );
    assert!(
        (loudness(&output, 0.2, 3.6) - 0.35).abs() < 0.03,
        "audio plays through copied stretches"
    );

    // Copied and re-encoded output hold the same frames.
    let stats = dukcut_engine::render(
        &project(""),
        &output,
        &RenderOptions {
            reencode_all: true,
            ..options.clone()
        },
    )
    .unwrap();
    assert_eq!(stats.copied, 0);
    assert_source_frames(&output, (0..120).map(|frame| (frame, shown(frame))));

    // A picture drawn over output frames 60..75 (source 75..90) leaves that
    // stretch, and the group it interrupts, to the compositor.
    let overlay = r#"{"id": "pip", "asset": "small", "start": 2, "duration": 0.5, "scale": 0.25, "position": [0.7, 0.7], "mute": true}"#;
    let stats = dukcut_engine::render(&project(overlay), &output, &options).unwrap();
    assert_eq!(stats.copied, 34);
    assert_source_frames(&output, (0..120).map(|frame| (frame, shown(frame))));
    let mut reader = VideoReader::open(&output).unwrap();
    let picture = reader
        .frame_at(FrameRate::new(30, 1).frame_time(65))
        .unwrap();
    assert!(
        picture.data(0)[153 * picture.stride(0) + 272] > 190,
        "the overlay is drawn"
    );

    // A range that starts and ends mid-group copies only what fits inside it.
    let stats = dukcut_engine::render(
        &project(""),
        &output,
        &RenderOptions {
            frames: Some(10..80),
            ..options
        },
    )
    .unwrap();
    assert_eq!((stats.frames, stats.copied), (70, 58));
    assert_source_frames(&output, (0..70).map(|frame| (frame, shown(frame + 10))));
}

#[test]
fn layers_stack_in_track_order() {
    let dir = workspace("layers");
    make_source(&dir.join("dark.mp4"), 30, 30, 40, 0);
    make_source(&dir.join("bright.mp4"), 30, 30, 200, 0);
    std::fs::write(
        dir.join("project.json"),
        r##"{
            "version": 1,
            "output": {"width": 320, "height": 180, "fps": 30, "background": "#ffffff"},
            "assets": {"dark": {"path": "dark.mp4"}, "bright": {"path": "bright.mp4"}},
            "tracks": [
                {"id": "v1", "kind": "video", "clips": [{"id": "base", "asset": "dark", "start": 0, "duration": 0.5, "scale": 0.5}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "top", "asset": "bright", "start": 0, "duration": 0.5, "scale": 0.25, "opacity": 0.5, "position": [0.25, 0]}]}
            ]
        }"##,
    )
    .unwrap();

    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let output = dir.join("out.mp4");
    dukcut_engine::render(
        &timeline,
        &output,
        &RenderOptions {
            encode: options(),
            ..Default::default()
        },
    )
    .unwrap();

    let mut reader = VideoReader::open(&output).unwrap();
    let picture = reader.frame_at(Time::ZERO).unwrap();
    let luma = |x: usize, y: usize| picture.data(0)[y * picture.stride(0) + x] as i32;
    let near = |found: i32, expected: i32| (found - expected).abs() <= 2;
    assert!(
        near(luma(10, 10), 235),
        "background is white, got {}",
        luma(10, 10)
    );
    assert!(
        near(luma(100, 90), 40),
        "base layer alone, got {}",
        luma(100, 90)
    );
    assert!(
        near(luma(200, 90), 120),
        "half-transparent top over base, got {}",
        luma(200, 90)
    );
}

#[test]
fn problems_in_a_project_file_are_reported_as_issues() {
    let dir = workspace("issues");
    let codes = |json: &str| {
        std::fs::write(dir.join("project.json"), json).unwrap();
        let issues = dukcut_engine::load(&dir.join("project.json")).unwrap_err();
        issues
            .into_iter()
            .map(|issue| issue.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(codes("{"), ["invalid_json"]);
    assert_eq!(
        codes(
            r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
                "assets": {"x": {"path": "missing.mp4"}},
                "tracks": [{"id": "v", "kind": "video", "clips": [{"id": "c", "asset": "x", "start": 0, "duration": 1}]}]}"#
        ),
        ["asset_unreadable"]
    );
    assert_eq!(
        dukcut_engine::load(&dir.join("nope.json")).unwrap_err()[0].code,
        "unreadable_project"
    );
}

/// Hundreds of small pictures over footage that fills the canvas, as word
/// by word captions are, leave the stretches between and after them to be
/// copied as one long overlay would; finding them used to take time and
/// memory that doubled with each picture.
#[test]
fn many_pictures_over_the_footage_are_planned_around_quickly() {
    let dir = workspace("many-overlays");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(
        &dir.join("a.mp4"),
        30,
        300,
        &source,
        |n| (20 + n % 200) as u8,
        |_| 0.5,
    );
    let project = |overlays: &str| {
        let json = format!(
            r#"{{
                "version": 1,
                "output": {{"width": 320, "height": 180, "fps": 30}},
                "assets": {{"a": {{"path": "a.mp4"}}}},
                "tracks": [
                    {{"id": "v1", "kind": "video", "clips": [
                        {{"id": "footage", "asset": "a", "start": 0, "duration": 10}}]}},
                    {{"id": "v2", "kind": "video", "clips": [{overlays}]}}
                ]
            }}"#
        );
        std::fs::write(dir.join("project.json"), json).unwrap();
        dukcut_engine::load(&dir.join("project.json")).unwrap()
    };
    let shape = |id: &str, start: i64, frames: i64| {
        format!(
            r#"{{"id": "{id}", "shape": {{"size": [0.2, 0.1]}}, "start": {}, "duration": {}}}"#,
            start as f64 / 30.0,
            frames as f64 / 30.0
        )
    };
    // One picture on each of the first 250 frames.
    let many = (0..250)
        .map(|n| shape(&format!("w{n}"), n, 1))
        .collect::<Vec<_>>()
        .join(",");
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    // Only the last two frames: the plan still looks at every picture.
    let range = |frames| RenderOptions {
        frames: Some(frames),
        ..options.clone()
    };
    let started = std::time::Instant::now();
    let tail =
        dukcut_engine::render(&project(&many), &dir.join("many.mp4"), &range(298..300)).unwrap();
    assert!(
        started.elapsed().as_secs() < 30,
        "planning took {:?}",
        started.elapsed()
    );
    assert_eq!(tail.frames, 2);

    let many = dukcut_engine::render(&project(&many), &dir.join("many.mp4"), &options).unwrap();
    let one = dukcut_engine::render(
        &project(&shape("one", 0, 250)),
        &dir.join("one.mp4"),
        &options,
    )
    .unwrap();
    assert!(one.copied > 0, "the footage after the pictures is copied");
    assert_eq!(many.copied, one.copied);
    // Luma wraps after 200 frames.
    assert_source_frames(
        &dir.join("many.mp4"),
        (250..300).map(|frame| (frame, frame - 200)),
    );
}
