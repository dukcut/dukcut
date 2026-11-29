//! End-to-end checks of the tools an agent uses between edits: pictures of
//! the timeline, the linter, media analysis.

use crate::common;

use common::{
    media::{make_clip, make_source},
    options, workspace,
};
use dukcut_core::edit::{Op, apply};
use dukcut_engine::check::{CheckOptions, check};
use dukcut_engine::{analyze, stills};

/// Limited-range luma to the gray level it shows as.
fn gray(luma: i32) -> i32 {
    ((luma - 16) as f32 * 255.0 / 219.0).round() as i32
}

fn near(found: [u8; 3], expected: i32) -> bool {
    found
        .iter()
        .all(|&channel| (channel as i32 - expected).abs() <= 3)
}

#[test]
fn pictures_show_the_right_frames() {
    let dir = workspace("stills");
    make_source(&dir.join("a.mp4"), 30, 90, 40, 2);
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [
                {"id": "one", "asset": "a", "start": 0, "in": 0, "duration": 1, "mute": true},
                {"id": "two", "asset": "a", "start": 1, "in": 2, "duration": 1, "mute": true}]}]}"#,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();

    // Output frame 40 is in clip two: source frame 60 + 10.
    let picture = stills::frame(&timeline, 40, None).unwrap();
    assert_eq!((picture.width, picture.height), (320, 180));
    assert!(
        near(picture.pixel(160, 90), gray(40 + 2 * 70)),
        "got {:?}",
        picture.pixel(160, 90)
    );
    let small = stills::frame(&timeline, 40, Some(160)).unwrap();
    assert_eq!((small.width, small.height), (160, 90));
    assert!(near(small.pixel(80, 45), gray(40 + 2 * 70)));
    assert!(stills::frame(&timeline, 60, None).is_err(), "past the end");

    // The cut at frame 30 is shown as its last frame before and first after.
    let cells = stills::cuts(&timeline, 0..60);
    assert_eq!(
        cells
            .iter()
            .map(|cell| (cell.frame, cell.label.as_str()))
            .collect::<Vec<_>>(),
        [(29, "0.967s one"), (30, "1.000s two")]
    );
    let sheet = stills::sheet(&timeline, &cells, 2, 160).unwrap();
    assert_eq!((sheet.width, sheet.height), (4 + 2 * 164, 4 + 94));
    assert!(
        near(sheet.pixel(4 + 80, 4 + 60), gray(40 + 2 * 29)),
        "left cell is source frame 29"
    );
    assert!(
        near(sheet.pixel(4 + 164 + 80, 4 + 60), gray(40 + 2 * 60)),
        "right cell is source frame 60"
    );

    let spread = stills::spread(&timeline, 0..60, 4);
    assert_eq!(
        spread.iter().map(|cell| cell.frame).collect::<Vec<_>>(),
        [7, 22, 37, 52]
    );

    // Comparing an edit shows only frames that changed.
    assert!(
        stills::compare(&timeline, &timeline, 4, 160)
            .unwrap()
            .is_none()
    );
    let mut edited = dukcut_engine::read(&path).unwrap();
    let op: Op =
        serde_json::from_str(r#"{"op": "set", "clip": "two", "fields": {"in": 1}}"#).unwrap();
    apply(&mut edited, &op).unwrap();
    let after = dukcut_engine::resolve(&edited, &path).unwrap();
    let comparison = stills::compare(&timeline, &after, 2, 160).unwrap().unwrap();
    assert_eq!(
        (comparison.width, comparison.height),
        (4 + 2 * 164, 4 + 2 * 94)
    );
    // First changed frame is 30: source frame 60 before, 30 after.
    assert!(near(comparison.pixel(4 + 80, 4 + 60), gray(40 + 2 * 60)));
    assert!(near(
        comparison.pixel(4 + 80, 4 + 94 + 60),
        gray(40 + 2 * 30)
    ));
}

#[test]
fn the_linter_finds_gaps_black_clipping_and_silence() {
    let dir = workspace("check");
    // Three seconds: bright and loud, then black and silent from 1.0 s to 2.5 s.
    let dark = |n: u32| (30..75).contains(&n);
    make_clip(
        &dir.join("a.mp4"),
        30,
        90,
        &options(),
        |n| if dark(n) { 16 } else { 150 },
        |n| if dark(n) { 0.0 } else { 0.7 },
    );
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [
                {"id": "v1", "kind": "video", "clips": [
                    {"id": "main", "asset": "a", "start": 0, "duration": 3},
                    {"id": "late", "asset": "a", "start": 4, "duration": 1, "mute": true}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "loud", "asset": "a", "start": 0, "duration": 0.5, "scale": 0.1}]}
            ]}"#,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();

    let findings = check(&timeline, &CheckOptions::default()).unwrap();
    let found: Vec<(&str, f64, f64)> = findings
        .iter()
        .map(|finding| (finding.code, finding.start, finding.end))
        .collect();
    assert_eq!(
        found,
        [
            // Two tones of 0.7 add up to 1.4.
            ("clipping", 0.0, 0.5),
            // A tone of 0.7 throughout is about -6 LUFS.
            ("loudness", 0.0, 5.0),
            // Silent from the dark stretch, briefly loud again, then nothing to the end.
            ("silence", 1.0, 2.5),
            // Looked at once a second from where `loud` ends: at 1.5 s,
            // and no longer at 2.5 s.
            ("black", 1.5, 2.5),
            // The tone stops dead where the clip ends.
            ("abrupt_audio", 2.99, 3.0),
            ("gap", 3.0, 4.0),
            ("silence", 3.0, 5.0),
        ]
    );
    // 1.4 is 2.9 dB over; lossy audio coding moves the peak slightly.
    let clipping = &findings[0];
    assert!(
        clipping.message.contains("exceeds full scale by 2.")
            || clipping.message.contains("exceeds full scale by 3."),
        "{}",
        clipping.message
    );
    assert!(
        clipping
            .hint
            .starts_with("lower gain_db on the clips playing here by at least "),
        "{}",
        clipping.hint
    );

    let quick = CheckOptions {
        pictures: false,
        audio: false,
        frames: Some(0..90),
        ..Default::default()
    };
    assert_eq!(
        check(&timeline, &quick).unwrap(),
        [],
        "no gap inside the first three seconds"
    );
}

#[test]
fn analysis_finds_silences_and_shot_changes() {
    let dir = workspace("analyze");
    // Shots change at 1.0 s and 2.0 s; silent from 0.5 s to 1.5 s.
    let shot = |n: u32| [60, 200, 110][(n / 30) as usize];
    make_clip(&dir.join("a.mp4"), 30, 90, &options(), shot, |n| {
        if (15..45).contains(&n) { 0.0 } else { 0.5 }
    });

    let silences = analyze::silences(&dir.join("a.mp4"), -35.0, 0.5).unwrap();
    assert_eq!(silences.len(), 1, "{silences:?}");
    let (start, end) = silences[0];
    assert!(
        (start - 0.5).abs() < 0.05 && (end - 1.5).abs() < 0.05,
        "{silences:?}"
    );
    assert_eq!(
        analyze::silences(&dir.join("a.mp4"), -35.0, 2.0).unwrap(),
        [],
        "shorter than the minimum"
    );

    let scenes = analyze::scenes(&dir.join("a.mp4"), 0.3).unwrap();
    assert_eq!(
        scenes
            .iter()
            .map(|scene| ((scene.time * 30.0).round() as i64, scene.gradual))
            .collect::<Vec<_>>(),
        [(30, false), (60, false)]
    );
}
