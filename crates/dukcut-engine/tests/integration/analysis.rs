//! `analyze`'s shot changes on sources with exactly known pictures: cuts,
//! dissolves and a slow pan, found in a file decoded in stretches side by
//! side, and kept next to the file.

use crate::common::workspace;

use std::path::Path;

use dukcut_engine::analyze::{self, Scene};
use dukcut_media::testing::{Tags, Video, write_video};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

/// Deterministic texture from 0 to 99, so a picture's brightness is spread
/// over many values as in footage.
fn grain(x: u32, y: u32) -> u32 {
    let n = (x as u64 * 7919 + y as u64 * 104_729).wrapping_mul(2_654_435_761) >> 7;
    (n % 100) as u32
}

/// Writes 12 seconds at 30 fps, a keyframe every second, whose frame `n`
/// has luma `luma(n, x, y)`. `false` when this FFmpeg cannot encode H.264.
fn source(path: &Path, luma: impl Fn(u32, u32, u32) -> u8) -> bool {
    let video = Video {
        encoder: "libx264",
        format: "yuv420p",
        width: WIDTH,
        height: HEIGHT,
        frames: 360,
        gop: 30,
        tags: Tags::default(),
    };
    let written = write_video(path, &video, |n, frame| {
        let stride = frame.stride(0);
        let data = frame.data_mut(0);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                data[(y as usize) * stride + x as usize] = luma(n, x, y);
            }
        }
        for plane in 1..3 {
            frame.data_mut(plane).fill(128);
        }
    })
    .unwrap();
    if !written {
        eprintln!("skipped: this FFmpeg cannot encode H.264");
    }
    written
}

/// A dark textured picture and a bright one, `mix` of the way from the first.
fn between(mix: f64, x: u32, y: u32) -> u8 {
    let dark = 20.0 + grain(x, y) as f64;
    let bright = 130.0 + grain(y, x) as f64;
    (dark + (bright - dark) * mix).round() as u8
}

fn rounded(scenes: &[Scene]) -> Vec<(f64, bool)> {
    scenes
        .iter()
        .map(|scene| ((scene.time * 100.0).round() / 100.0, scene.gradual))
        .collect()
}

#[test]
fn a_dissolve_is_one_gradual_change_at_its_middle_and_a_cut_is_a_cut() {
    let dir = workspace("analyze-dissolve");
    let path = dir.join("a.mp4");
    // Dark, dissolving to bright over 0.3 s from 4.0 s, then cut back to
    // dark at 9.0 s.
    let written = source(&path, |n, x, y| {
        let t = n as f64 / 30.0;
        match t {
            t if t < 4.0 => between(0.0, x, y),
            t if t < 4.3 => between((t - 4.0) / 0.3 + 1.0 / 18.0, x, y),
            t if t < 9.0 => between(1.0, x, y),
            _ => between(0.0, x, y),
        }
    });
    if !written {
        return;
    }
    let found = analyze::scenes(&path, 0.3).unwrap();
    let found = rounded(&found);
    assert_eq!(found.len(), 2, "{found:?}");
    let (dissolve, cut) = (found[0], found[1]);
    assert!(dissolve.1 && (dissolve.0 - 4.15).abs() <= 0.1, "{found:?}");
    assert_eq!(cut, (9.0, false), "{found:?}");
}

#[test]
fn a_slow_pan_is_no_shot_change() {
    let dir = workspace("analyze-pan");
    let path = dir.join("a.mp4");
    // A gradient four pictures wide, panned across in 12 seconds: by the
    // end nothing of the first picture is left, but it never jumps.
    let written = source(&path, |n, x, _| {
        let at = x as f64 + n as f64 * 3.0 * WIDTH as f64 / 360.0;
        (16.0 + 200.0 * at / (4.0 * WIDTH as f64)).round() as u8
    });
    if !written {
        return;
    }
    assert_eq!(analyze::scenes(&path, 0.3).unwrap(), []);
}

#[test]
fn shot_changes_are_kept_next_to_the_file() {
    let dir = workspace("analyze-kept");
    let path = dir.join("a.mp4");
    let written = source(&path, |n, x, y| {
        between(if n < 180 { 0.0 } else { 1.0 }, x, y)
    });
    if !written {
        return;
    }
    let folder = analyze::analysis_folder(&path);
    assert_eq!(folder, dir.join(".dukcut").join("analysis"));
    let _ = std::fs::remove_dir_all(&folder);
    let (first, cached) = analyze::scenes_cached(&path, 0.3, &folder).unwrap();
    assert!(!cached);
    assert_eq!(rounded(&first), [(6.0, false)]);
    let (again, cached) = analyze::scenes_cached(&path, 0.3, &folder).unwrap();
    assert!(cached);
    assert_eq!(again, first);
    // Another threshold is another answer.
    let (_, cached) = analyze::scenes_cached(&path, 0.5, &folder).unwrap();
    assert!(!cached);
}
