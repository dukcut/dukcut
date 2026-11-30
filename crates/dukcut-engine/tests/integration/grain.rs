//! Film grain and glitches: noise that is a function of the seed and the
//! frame within the clip alone, so that it looks the same in a full
//! render, a range, with any number of workers and after a ripple edit
//! that moves the clip, and that a censor above still hides.

use std::path::{Path, PathBuf};

use crate::common::{options, workspace};
use dukcut_core::{FrameRate, Project, Timeline, edit};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader, Writer};

const FPS: u32 = 10;

/// A 64×36 source, 3 s at 10 fps, the same detailed picture throughout,
/// a keyframe every half second.
fn source(dir: &Path) -> PathBuf {
    let path = dir.join("s.mp4");
    let encode = EncodeOptions {
        keyframe_interval: Some(5),
        ..options()
    };
    let mut writer = Writer::create(&path, 64, 36, FrameRate::new(FPS, 1), None, &encode).unwrap();
    for _ in 0..30 {
        writer
            .write_video(|[y, u, v], strides| {
                for row in 0..36 {
                    for x in 0..64 {
                        y[row * strides[0] + x] = (16 + (x * 37 + row * 23) % 200) as u8;
                    }
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
    path
}

/// A project of `width`×`height` on a mid-gray background with `tracks`,
/// the source as asset `s`.
fn project(dir: &Path, name: &str, size: (u32, u32), tracks: &str, ops: &str) -> Timeline {
    let mut project = Project::parse(&format!(
        r##"{{"version": 1, "output": {{"width": {}, "height": {}, "fps": {FPS}, "background": "#808080"}},
            "assets": {{"s": {{"path": "s.mp4"}}}}, "tracks": [{tracks}]}}"##,
        size.0, size.1
    ))
    .unwrap();
    let ops: Vec<edit::Op> = serde_json::from_str(ops).unwrap();
    for op in &ops {
        edit::apply(&mut project, op).unwrap();
    }
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, serde_json::to_string(&project).unwrap()).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// An adjustment clip over the background with `effects`, for 1 s.
fn over_gray(effects: &str) -> String {
    format!(
        r#"{{"id": "fx", "kind": "video", "clips": [
            {{"id": "a", "adjustment": {{}}, "start": 0, "duration": 1, "effects": {effects}}}]}}"#
    )
}

/// The green of every pixel of `frame`, which follows luma.
fn greens(timeline: &Timeline, frame: i64) -> Vec<f64> {
    let image = stills::frame(timeline, frame, None).unwrap();
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .map(|(x, y)| image.pixel(x, y)[1] as f64)
        .collect()
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn deviation(values: &[f64]) -> f64 {
    let m = mean(values);
    (values.iter().map(|v| (v - m).powi(2)).sum::<f64>() / values.len() as f64).sqrt()
}

/// How alike the picture is with itself `lag` pixels to the right.
fn correlation(values: &[f64], width: usize, lag: usize) -> f64 {
    let m = mean(values);
    let (mut together, mut alone) = (0.0, 0.0);
    for row in values.chunks(width) {
        for x in 0..width - lag {
            together += (row[x] - m) * (row[x + lag] - m);
            alone += (row[x] - m).powi(2);
        }
    }
    together / alone
}

#[test]
fn grain_keeps_the_picture_scales_with_amount_and_canvas_and_changes_every_frame() {
    let dir = workspace("grain_statistics");
    let plain = project(&dir, "plain", (64, 36), &over_gray("{}"), "[]");
    let gray = greens(&plain, 0);
    let light = project(
        &dir,
        "light",
        (64, 36),
        &over_gray(r#"{"grain": {}}"#),
        "[]",
    );
    let heavy = project(
        &dir,
        "heavy",
        (64, 36),
        &over_gray(r#"{"grain": {"amount": 1}}"#),
        "[]",
    );
    let (first, again) = (greens(&light, 0), greens(&light, 0));
    assert_eq!(first, again, "the same frame twice is the same grain");
    assert_ne!(first, greens(&light, 1), "each frame has its own");
    assert!((mean(&first) - mean(&gray)).abs() < 1.0);
    // Green moves about 1.16 times as far as luma: 14 × 0.3 code values.
    let (light, heavy) = (deviation(&first), deviation(&greens(&heavy, 0)));
    assert!((3.5..7.0).contains(&light), "{light}");
    assert!((heavy / light - 1.0 / 0.3).abs() < 0.4, "{heavy} / {light}");

    // The same grain size on a canvas four times as large: grains four
    // times as many pixels across.
    let coarse = r#"{"grain": {"amount": 1, "size": 0.02, "response": 0}}"#;
    let small = greens(
        &project(&dir, "small", (128, 72), &over_gray(coarse), "[]"),
        0,
    );
    let large = greens(
        &project(&dir, "large", (512, 288), &over_gray(coarse), "[]"),
        0,
    );
    let (near, far) = (correlation(&small, 128, 1), correlation(&large, 512, 4));
    assert!(near > 0.2 && (near - far).abs() < 0.1, "{near} {far}");
    assert!(correlation(&large, 512, 1) > 0.8);
}

#[test]
fn a_glitch_holds_its_pattern_and_a_censor_above_still_hides_it() {
    let dir = workspace("glitch_frames");
    // A still picture with detail everywhere.
    let tracks = |effects: &str| {
        format!(
            r##"{{"id": "v", "kind": "video", "clips": [
                {{"id": "street", "shape": {{"size": [1, 1],
                  "gradient": {{"kind": "radial", "radius": 0.3, "stops": ["#ff8000", "#0040ff", "#ffffff"]}}}},
                  "start": 0, "duration": 3, "effects": {effects}}}]}}"##
        )
    };
    let plain = project(&dir, "plain", (64, 36), &tracks("{}"), "[]");
    let none = project(
        &dir,
        "none",
        (64, 36),
        &tracks(r#"{"glitch": {"amount": 0}}"#),
        "[]",
    );
    let held = r#"{"glitch": {"amount": 1, "hold": 3, "seed": 5}}"#;
    let glitched = project(&dir, "glitched", (64, 36), &tracks(held), "[]");
    assert_eq!(
        greens(&none, 4),
        greens(&plain, 4),
        "amount 0 changes nothing"
    );
    let frames: Vec<Vec<f64>> = (0..7).map(|n| greens(&glitched, n)).collect();
    assert!(frames[0] == frames[1] && frames[1] == frames[2]);
    assert!(frames[2] != frames[3] && frames[3] == frames[5] && frames[5] != frames[6]);
    assert!(frames[0] != greens(&plain, 0));
    // Split, the second half keeps its frames' noise.
    let both = r#"{"glitch": {"amount": 1, "hold": 3, "seed": 5}, "grain": {"amount": 0.5}}"#;
    let whole = project(&dir, "whole", (64, 36), &tracks(both), "[]");
    let split = r#"[{"op": "split", "clip": "street", "at": 0.4}]"#;
    let cut = project(&dir, "cut", (64, 36), &tracks(both), split);
    for frame in [3, 4, 5, 9] {
        assert_eq!(greens(&cut, frame), greens(&whole, frame), "frame {frame}");
    }

    // A censor above mosaics what the glitch made: 16-pixel blocks,
    // meeting at the middle of the region, each flat.
    let censor = r#"[{"op": "censor", "range": [0, 3], "amount": 0.4444444, "region": {"size": [0.5, 0.5]}}]"#;
    let censored = project(&dir, "censored", (64, 36), &tracks(held), censor);
    for frame in 0..7 {
        let image = stills::frame(&censored, frame, None).unwrap();
        for (columns, rows) in [(17..31, 10..17), (33..47, 10..17), (17..31, 19..26)] {
            let values: Vec<[u8; 3]> = rows
                .flat_map(|y| columns.clone().map(move |x| (x, y)))
                .map(|(x, y)| image.pixel(x, y))
                .collect();
            assert!(
                values.iter().all(|v| *v == values[0]),
                "frame {frame}: a block is flat"
            );
        }
    }
}

/// Every pixel of each frame of a decoded file.
fn decoded(path: &Path, frames: std::ops::Range<i64>) -> Vec<Vec<u8>> {
    let mut reader = VideoReader::open(path).unwrap();
    frames
        .map(|frame| {
            let picture = reader
                .frame_at(FrameRate::new(FPS, 1).frame_time(frame))
                .unwrap();
            let (data, stride) = (picture.data(0), picture.stride(0));
            (0..36)
                .flat_map(|y| data[y * stride..][..64].to_vec())
                .collect()
        })
        .collect()
}

#[test]
fn noise_is_the_same_in_any_render_and_moves_with_its_clip() {
    let dir = workspace("grain_render");
    source(&dir);
    let tracks = |first: u32| {
        format!(
            r##"{{"id": "v", "kind": "video", "clips": [
                {{"id": "lead", "shape": {{"size": [1, 1], "color": "#204060"}}, "start": 0, "duration": {first}}},
                {{"id": "street", "asset": "s", "start": {first}, "duration": 3,
                  "effects": {{"grain": {{"amount": 0.6, "chroma": 0.5}}, "glitch": {{"amount": 0.4}}}}}}]}}"##
        )
    };
    let timeline = project(&dir, "render", (64, 36), &tracks(1), "[]");
    let render = |timeline: &Timeline, name: &str, range, workers, cache: &str| {
        let output = dir.join(name);
        let options = RenderOptions {
            encode: options(),
            frames: range,
            workers: Some(workers),
            cache: Some(dir.join(cache)),
            ..Default::default()
        };
        let stats = dukcut_engine::render(timeline, &output, &options).unwrap();
        (output, stats)
    };
    let (one, stats) = render(&timeline, "one.mp4", None, 1, "one");
    assert_eq!(stats.copied, 0, "noisy footage is never copied");
    let (four, _) = render(&timeline, "four.mp4", None, 4, "four");
    assert!(
        std::fs::read(&one).unwrap() == std::fs::read(&four).unwrap(),
        "one worker and four write the same bytes"
    );
    // From the start of a piece, with nothing cached.
    let (part, _) = render(&timeline, "part.mp4", Some(30..40), 2, "part");
    assert_eq!(decoded(&part, 0..10), decoded(&one, 30..40));

    // The clip a second later: its frames are found in the cache.
    let later = project(&dir, "later", (64, 36), &tracks(2), "[]");
    let (moved, stats) = render(&later, "moved.mp4", None, 2, "one");
    assert!(
        stats.cached >= 30,
        "{} of {} cached",
        stats.cached,
        stats.frames
    );
    assert_eq!(decoded(&moved, 20..50), decoded(&one, 10..40));
}
