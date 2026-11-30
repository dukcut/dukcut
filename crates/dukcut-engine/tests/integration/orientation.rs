//! Sources stored on their side with a display matrix, as phones store
//! portrait video, are shown upright: probed at the size shown, drawn
//! turned, and never stream copied (the copy would lose the matrix).
//!
//! Each source has a different colour in each quarter, so where each
//! colour lands tells how the picture was turned.

use std::path::Path;

use dukcut_core::Time;
use dukcut_core::project::CheckRule;
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_media::testing::{Tags, Video, write_video_with_matrix};
use dukcut_media::{Orientation, VideoReader};
use dukcut_render::cpu::rgb_to_yuv709;

use crate::common;

use common::{options, picture::assert_near, workspace};

const TOP_LEFT: [u8; 3] = [200, 40, 40];
const TOP_RIGHT: [u8; 3] = [40, 200, 40];
const BOTTOM_LEFT: [u8; 3] = [40, 40, 200];
const BOTTOM_RIGHT: [u8; 3] = [220, 220, 220];
const STORED: [[u8; 3]; 4] = [TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT];

/// Writes 64x36 of four quarters, a second at 30 fps in the working
/// colour space (so it could be copied), with `matrix` on its stream.
fn quarters(path: &Path, matrix: [i32; 9]) {
    let video = Video {
        encoder: "libx264",
        format: "yuv420p",
        width: 64,
        height: 36,
        frames: 30,
        gop: 15,
        tags: Tags {
            matrix: Some("bt709"),
            range: Some("tv"),
            primaries: Some("bt709"),
            transfer: Some("bt709"),
        },
    };
    let written = write_video_with_matrix(path, &video, Some(matrix), |_, frame| {
        for (plane, shift) in [(0, 0), (1, 1), (2, 1)] {
            let (width, height) = (frame.plane_width(plane), frame.plane_height(plane));
            let stride = frame.stride(plane);
            let data = frame.data_mut(plane);
            for y in 0..height {
                for x in 0..width {
                    let quarter = ((y << shift) * 2 / 36 * 2 + (x << shift) * 2 / 64) as usize;
                    data[y as usize * stride + x as usize] = rgb_to_yuv709(STORED[quarter])[plane];
                }
            }
        }
    })
    .unwrap();
    assert!(written, "libx264 is needed");
}

fn project(dir: &Path, (width, height): (u32, u32)) -> std::path::PathBuf {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": {width}, "height": {height}, "fps": 30}},
            "assets": {{"a": {{"path": "a.mp4"}}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
                {{"id": "c", "asset": "a", "start": 0, "duration": 1}}]}}]}}"#
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

#[test]
fn turned_sources_are_shown_upright_and_reencoded() {
    // What lands in each quarter of the picture shown (top left, top right,
    // bottom left, bottom right).
    let cases = [
        (
            (90, false),
            [BOTTOM_LEFT, TOP_LEFT, BOTTOM_RIGHT, TOP_RIGHT],
        ),
        (
            (180, false),
            [BOTTOM_RIGHT, BOTTOM_LEFT, TOP_RIGHT, TOP_LEFT],
        ),
        (
            (270, false),
            [TOP_RIGHT, BOTTOM_RIGHT, TOP_LEFT, BOTTOM_LEFT],
        ),
        ((90, true), [BOTTOM_RIGHT, TOP_RIGHT, BOTTOM_LEFT, TOP_LEFT]),
    ];
    for ((rotation, mirrored), shown) in cases {
        let what = format!("{rotation}° mirrored {mirrored}");
        let dir = workspace(&format!("orientation-{rotation}-{mirrored}"));
        let orientation = Orientation::new(rotation, mirrored).unwrap();
        quarters(&dir.join("a.mp4"), orientation.matrix());

        let info = dukcut_media::probe(dir.join("a.mp4")).unwrap();
        let video = info.video.unwrap();
        let size = orientation.shown(64, 36);
        assert_eq!((video.width, video.height), size, "{what}");
        assert_eq!((video.rotation, video.mirrored), (rotation, mirrored));
        assert!(!video.rotation_ignored);

        // Drawn on a canvas of the size shown, each quarter where it shows.
        let path = project(&dir, size);
        let timeline = dukcut_engine::load(&path).unwrap();
        let (w, h) = size;
        let frame = dukcut_engine::stills::frame(&timeline, 0, None).unwrap();
        for (quarter, expected) in shown.iter().enumerate() {
            let (x, y) = (
                w / 4 + quarter as u32 % 2 * w / 2,
                h / 4 + quarter as u32 / 2 * h / 2,
            );
            assert_near(
                frame.pixel(x, y).map(i32::from),
                expected.map(i32::from),
                &format!("{what}, quarter {quarter}"),
            );
        }

        if rotation == 180 {
            // The source is H.264 of the canvas's size and rate in the
            // working space: only its matrix keeps it from being copied.
            let output = dir.join("out.mp4");
            let options = RenderOptions {
                encode: options(),
                ..Default::default()
            };
            let stats = dukcut_engine::render(&timeline, &output, &options).unwrap();
            assert_eq!((stats.frames, stats.copied), (30, 0));
            let out = dukcut_media::probe(&output).unwrap().video.unwrap();
            assert_eq!((out.width, out.height, out.rotation), (64, 36, 0));
            let mut reader = VideoReader::open(&output).unwrap();
            let picture = reader.frame_at(Time::ZERO).unwrap();
            let luma = |x: usize, y: usize| picture.data(0)[y * picture.stride(0) + x] as i32;
            assert!((luma(16, 9) - rgb_to_yuv709(BOTTOM_RIGHT)[0] as i32).abs() <= 3);
            assert!((luma(48, 27) - rgb_to_yuv709(TOP_LEFT)[0] as i32).abs() <= 3);
        }
    }
}

#[test]
fn a_tilted_source_is_drawn_as_stored_and_check_says_so() {
    let dir = workspace("orientation-tilted");
    // 45°, which is not turned.
    quarters(
        &dir.join("a.mp4"),
        [46341, -46341, 0, 46341, 46341, 0, 0, 0, 1 << 30],
    );
    let video = dukcut_media::probe(dir.join("a.mp4"))
        .unwrap()
        .video
        .unwrap();
    assert_eq!((video.width, video.height, video.rotation), (64, 36, 0));
    assert!(video.rotation_ignored);

    let timeline = dukcut_engine::load(&project(&dir, (64, 36))).unwrap();
    let frame = dukcut_engine::stills::frame(&timeline, 0, None).unwrap();
    assert_near(
        frame.pixel(16, 9).map(i32::from),
        TOP_LEFT.map(i32::from),
        "as stored",
    );
    let options = CheckOptions {
        pictures: false,
        audio: false,
        only: Some(vec![CheckRule::IgnoredRotation]),
        ..Default::default()
    };
    let findings = inspect(&timeline, &options).unwrap().findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "ignored_rotation");
    assert_eq!(findings[0].clip.as_deref(), Some("c"));
    assert!(
        findings[0].message.contains("asset a"),
        "{}",
        findings[0].message
    );
}
