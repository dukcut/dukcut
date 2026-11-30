//! Hiding part of the picture: `censor` writes an adjustment clip with a
//! mask, whose mosaic covers the whole region on every frame, moves with
//! it block for block, changes nothing outside it, and holds in pieces, in
//! a `--range` render and where the rest is copied from the source.

use std::path::{Path, PathBuf};

use crate::common::{options, workspace};
use dukcut_core::{FrameRate, Project, Timeline, edit};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader, Writer};

const FPS: u32 = 10;

/// The luma of the source at `(x, y)`: detail everywhere, so every edge
/// between two blocks shows.
fn detail(x: usize, y: usize) -> u8 {
    (16 + (x * 37 + y * 23) % 200) as u8
}

/// A 64×36 gray source, 3 s at 10 fps, the same picture throughout, a
/// keyframe every half second so that its stretches can be copied.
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
                        y[row * strides[0] + x] = detail(x, row);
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

/// The project playing the source, with `ops` applied and `extra` clips
/// on a track above.
fn project(dir: &Path, name: &str, ops: &str, extra: &str) -> Timeline {
    let mut project = Project::parse(&format!(
        r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": {FPS}}},
            "assets": {{"s": {{"path": "s.mp4"}}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
                {{"id": "street", "asset": "s", "start": 0, "duration": 3}}]}},
              {{"id": "extra", "kind": "video", "clips": [{extra}]}}]}}"#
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

/// The luma of each pixel of output frame `frame`, as composed.
fn luma(timeline: &Timeline, frame: i64) -> Vec<Vec<i32>> {
    let image = stills::frame(timeline, frame, None).unwrap();
    (0..36)
        .map(|y| (0..64).map(|x| image.pixel(x, y)[1] as i32).collect())
        .collect()
}

#[test]
fn a_mosaic_covers_its_moving_region_on_every_frame_and_nothing_else() {
    let dir = workspace("censor_frames");
    source(&dir);
    // A region half the canvas each way (32×18 pixels) moving right by
    // half a pixel a frame, in blocks of 8 pixels.
    let ops = r#"[{"op": "censor", "range": [0, 3], "how": "pixelate", "amount": 0.2222222,
        "region": {"size": [0.5, 0.5], "position": [{"t": 0, "v": [-0.25, 0]}, {"t": 2.9, "v": [0.25, 0]}]}}]"#;
    let censored = project(&dir, "censored", ops, "");
    let plain = project(&dir, "plain", "[]", "");
    for frame in [0, 9, 10, 19, 20, 29] {
        let (hidden, shown) = (luma(&censored, frame), luma(&plain, frame));
        let t = frame as f64 / FPS as f64;
        let middle = 32.0 * (1.0 + (-0.25 + 0.5 * (t / 2.9).min(1.0)));
        let (left, right) = (middle - 16.0, middle + 16.0);
        // Blocks meet at the middle of the region, to the nearest even pixel.
        let anchor = 2 * (middle / 2.0).round() as i64;
        let mut edges = 0;
        for y in 0..36usize {
            for x in 0..64usize {
                let (xf, inside_rows) = (x as f64, (10..26).contains(&y));
                if inside_rows && xf >= left.ceil() + 1.0 && xf < right.floor() - 1.0 {
                    if x > 0 && xf - 1.0 >= left.ceil() + 1.0 && hidden[y][x] != hidden[y][x - 1] {
                        assert_eq!(
                            (x as i64 - anchor).rem_euclid(8),
                            0,
                            "frame {frame}: an edge at {x} inside a block"
                        );
                        edges += 1;
                    }
                    if y > 10 && hidden[y][x] != hidden[y - 1][x] {
                        assert_eq!(
                            (y as i64 - 18).rem_euclid(8),
                            0,
                            "frame {frame}: an edge at row {y} inside a block"
                        );
                    }
                } else if !(9..27).contains(&y)
                    || xf < left.floor() - 1.0
                    || xf > right.ceil() + 1.0
                {
                    assert_eq!(
                        hidden[y][x], shown[y][x],
                        "frame {frame}: ({x}, {y}) is outside the region"
                    );
                }
            }
        }
        assert!(
            edges > 0,
            "frame {frame}: the region is pixelated, not flat"
        );
    }

    // Worked out on the region alone, the blocks are what a mosaic of the
    // whole canvas makes there.
    let still = r#"[{"op": "censor", "range": [0, 3], "amount": 0.2222222, "region": {"size": [0.5, 0.5]}}]"#;
    let region = luma(&project(&dir, "region", still, ""), 4);
    let whole = r#"{"id": "all", "adjustment": {}, "start": 0, "duration": 3, "effects": {"pixelate": 0.2222222}}"#;
    let whole = luma(&project(&dir, "whole", "[]", whole), 4);
    for y in 10..26 {
        assert_eq!(region[y][17..47], whole[y][17..47], "row {y}");
    }

    // The default mosaic is strong enough for `check`; a light blur is not.
    let quick = dukcut_engine::check::CheckOptions {
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let weak = |timeline: &Timeline| {
        let found = dukcut_engine::check::check(timeline, &quick).unwrap();
        found.iter().filter(|f| f.code == "weak_censor").count()
    };
    let default = r#"[{"op": "censor", "clip": "street", "region": {"size": [0.3, 0.3]}}]"#;
    assert_eq!(weak(&project(&dir, "default", default, "")), 0);
    let light = r#"[{"op": "censor", "clip": "street", "how": "blur", "amount": 0.01, "region": {"size": [0.3, 0.3]}}]"#;
    assert_eq!(weak(&project(&dir, "light", light, "")), 1);
}

/// Whether the 16-pixel blocks of a region at the middle of a decoded
/// 64×36 frame are flat: rows 9..27 and columns 16..48 split at 32 and 18.
fn flat_blocks(reader: &mut VideoReader, frame: i64) -> bool {
    let picture = reader
        .frame_at(FrameRate::new(FPS, 1).frame_time(frame))
        .unwrap();
    let (data, stride) = (picture.data(0), picture.stride(0));
    let blocks = [
        (17..31, 10..17),
        (33..47, 10..17),
        (17..31, 19..26),
        (33..47, 19..26),
    ];
    blocks.into_iter().all(|(columns, rows)| {
        let values: Vec<u8> = rows
            .flat_map(|y| columns.clone().map(move |x| data[y * stride + x]))
            .collect();
        let (low, high) = (values.iter().min().unwrap(), values.iter().max().unwrap());
        high - low <= 8
    })
}

#[test]
fn a_censored_stretch_is_never_copied_and_holds_across_pieces_and_ranges() {
    let dir = workspace("censor_render");
    source(&dir);
    // Frames 5 to 25, across the piece boundary at frame 20.
    let ops = r#"[{"op": "censor", "range": [0.5, 2.5], "amount": 0.4444444, "region": {"size": [0.5, 0.5]}}]"#;
    let timeline = project(&dir, "render", ops, "");
    let output = dir.join("out.mp4");
    let render = |range: Option<std::ops::Range<i64>>, output: &Path, cache: &str| {
        let options = RenderOptions {
            encode: options(),
            frames: range,
            cache: Some(dir.join(cache)),
            ..Default::default()
        };
        dukcut_engine::render(&timeline, output, &options).unwrap()
    };
    let stats = render(None, &output, "cache");
    assert!(
        stats.copied > 0 && stats.copied <= 10,
        "only the uncensored half seconds at either end are copied: {}",
        stats.copied
    );
    let mut reader = VideoReader::open(&output).unwrap();
    for frame in [5, 19, 20, 24] {
        assert!(flat_blocks(&mut reader, frame), "frame {frame} is hidden");
    }
    assert!(!flat_blocks(&mut reader, 4) && !flat_blocks(&mut reader, 25));

    // From the middle of the stretch, with nothing cached.
    let part = dir.join("part.mp4");
    render(Some(15..25), &part, "other");
    let mut reader = VideoReader::open(&part).unwrap();
    for frame in [0, 5, 9] {
        assert!(
            flat_blocks(&mut reader, frame),
            "frame {} of the range is hidden",
            frame + 15
        );
    }
}
