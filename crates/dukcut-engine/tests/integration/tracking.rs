//! Following a point through footage and stabilizing it, on a source
//! whose motion is known: a textured background that jumps by a known
//! jitter every frame, and a marker patch moving along a known curve over
//! it until a flat block covers it.

use crate::common;

use std::path::{Path, PathBuf};

use common::{options, workspace};
use dukcut_core::edit::{Op, apply_in};
use dukcut_core::{FrameRate, Project};
use dukcut_engine::edits::Media;
use dukcut_engine::image::Image;
use dukcut_engine::stills;
use dukcut_media::Writer;

const W: usize = 128;
const H: usize = 72;
/// The source's frames, at 20 a second.
const FRAMES: u32 = 64;
/// The first frame the marker is covered on.
const COVERED: u32 = 50;

/// How far the background is moved on frame `n`, in whole pixels.
fn jitter(n: u32) -> (i32, i32) {
    const X: [i32; 7] = [0, 3, -2, 2, -3, 1, -1];
    const Y: [i32; 5] = [0, -2, 1, 2, -1];
    (X[(n % 7) as usize], Y[(n % 5) as usize])
}

/// The middle of the marker on frame `n`, in source pixels (a pixel `x`
/// spans `x..x + 1`).
fn marker(n: u32) -> (i32, i32) {
    (
        24 + n as i32,
        36 + (10.0 * (n as f64 * 0.15).sin()).round() as i32,
    )
}

fn texture(x: i32, y: i32) -> u8 {
    let (x, y) = (x as f64, y as f64);
    let v = 128.0
        + 55.0 * (x * 0.41 + y * 0.13).sin() * (y * 0.37 - x * 0.07).cos()
        + 35.0 * ((x + 2.0 * y) * 0.23).sin();
    v.clamp(20.0, 235.0) as u8
}

/// The marker's own pattern, 10×10, with no direction it looks the same
/// along.
fn spot(dx: i32, dy: i32) -> u8 {
    (30 + ((dx * 37 + dy * 91 + dx * dy * 13).rem_euclid(11)) * 19) as u8
}

fn make_source(path: &Path) {
    let mut writer = Writer::create(
        path,
        W as u32,
        H as u32,
        FrameRate::new(20, 1),
        None,
        &options(),
    )
    .unwrap();
    for n in 0..FRAMES {
        let (jx, jy) = jitter(n);
        let (mx, my) = marker(n);
        writer
            .write_video(|[y, u, v], [stride, us, vs]| {
                for row in 0..H {
                    for x in 0..W {
                        let (dx, dy) = (x as i32 - (mx - 5), row as i32 - (my - 5));
                        let on_marker = (0..10).contains(&dx) && (0..10).contains(&dy);
                        y[row * stride + x] = match (on_marker, n >= COVERED) {
                            (true, true) => 120,
                            (true, false) => spot(dx, dy),
                            _ => texture(x as i32 - jx, row as i32 - jy),
                        };
                    }
                }
                for row in 0..H / 2 {
                    u[row * us..row * us + W / 2].fill(128);
                    v[row * vs..row * vs + W / 2].fill(128);
                }
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// A project on the source with clip `f` playing it as `clip` says (the
/// inside of the clip object), and a red dot `dot`.
fn project(dir: &Path, clip: &str) -> PathBuf {
    let source = dir.join("shaky.mp4");
    if !source.exists() {
        make_source(&source);
    }
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        format!(
            r##"{{"version": 1, "output": {{"width": {W}, "height": {H}, "fps": 20, "background": "#ff00ff"}},
            "assets": {{"shaky": {{"path": "shaky.mp4"}}}},
            "tracks": [{{"id": "v1", "kind": "video", "clips": [{{"id": "f", "asset": "shaky", "start": 0, {clip}}}]}},
                       {{"id": "v2", "kind": "video", "clips": [
                {{"id": "dot", "start": 0, "duration": 1.4, "shape": {{"size": [0.04, 0.07], "color": "#ff0000"}}}}]}}]}}"##
        ),
    )
    .unwrap();
    path
}

fn edited(path: &Path, op: &str) -> (Project, Vec<String>) {
    let mut project = dukcut_engine::read(path).unwrap();
    let op: Op = serde_json::from_str(op).unwrap();
    let mut notes = Vec::new();
    apply_in(&mut project, &op, &mut notes, &Media::new(path)).unwrap();
    (project, notes)
}

/// Position units of a source pixel, the canvas being the source's size.
fn units(x: f64, y: f64) -> [f64; 2] {
    [2.0 * x / W as f64 - 1.0, 2.0 * y / H as f64 - 1.0]
}

fn red(image: &Image, x: i32, y: i32) -> bool {
    let [r, g, b] = image.pixel(x as u32, y as u32);
    r > 180 && g < 80 && b < 80
}

#[test]
fn a_point_is_followed_through_in_and_speed_and_lost_where_it_is_covered() {
    let dir = workspace("tracking-follow");
    // From source frame 4 at twice the speed: timeline frame k shows
    // source frame 4 + 2k, and the marker is covered from k = 23.
    let path = project(&dir, r#""in": 0.2, "speed": 2, "duration": 1.4"#);
    let (mx, my) = marker(24);
    let op = format!(
        r#"{{"op": "follow", "clip": "dot", "target": "f", "at": 0.5, "point": [{}, {}]}}"#,
        units(mx as f64, my as f64)[0],
        units(mx as f64, my as f64)[1]
    );
    let started = std::time::Instant::now();
    let track = dukcut_engine::motion::track(
        &dukcut_engine::read(&path).unwrap(),
        &path,
        &dukcut_core::motion::TrackRequest {
            clip: "f".into(),
            at: 0.5,
            point: units(mx as f64, my as f64),
            range: None,
            size: dukcut_core::motion::PATCH,
        },
    )
    .unwrap();
    eprintln!("tracked in {:?}", started.elapsed());
    let frames: Vec<i64> = track.samples.iter().map(|s| s.frame).collect();
    assert_eq!(frames, (0..23).collect::<Vec<_>>());
    for sample in &track.samples {
        let (x, y) = marker(4 + 2 * sample.frame as u32);
        let error = (sample.source[0] - x as f64).hypot(sample.source[1] - y as f64);
        assert!(
            error < 1.0,
            "frame {}: {:?} for ({x}, {y})",
            sample.frame,
            sample.source
        );
    }
    assert_eq!(track.lost.len(), 1, "{:?}", track.lost);
    assert_eq!(
        (track.lost[0].frame, track.lost[0].direction.as_str()),
        (23, "forward")
    );
    assert!(
        track.lost[0].reason.contains("no longer looks"),
        "{}",
        track.lost[0].reason
    );

    // `follow` writes the track as keys on the dot, which is then on the
    // marker on every frame, and stays where it was lost after.
    let (project, notes) = edited(&path, &op);
    assert!(
        notes.iter().any(|n| n.contains("lost forward at 1.150")),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|n| n.contains("kept from before")),
        "{notes:?}"
    );
    let timeline = dukcut_engine::resolve(&project, &path).unwrap();
    for frame in [0, 7, 15, 22, 26] {
        let image = stills::frame(&timeline, frame, None).unwrap();
        let (x, y) = marker(4 + 2 * frame.min(22) as u32);
        assert!(red(&image, x, y), "frame {frame}: no dot at ({x}, {y})");
        assert!(
            !red(&image, x - 6, y) && !red(&image, x + 6, y),
            "frame {frame}"
        );
    }
}

/// How far the background moves from `a` to `b`, in whole pixels: the
/// shift of `b` that matches `a` best in the middle of the picture.
fn shift(a: &Image, b: &Image) -> (i32, i32) {
    let luma = |image: &Image, x: i32, y: i32| image.pixel(x as u32, y as u32)[1] as i64;
    let mut best = (i64::MAX, (0, 0));
    for dy in -4..=4 {
        for dx in -4..=4 {
            let mut cost = 0;
            for y in 20..52 {
                for x in 70..110 {
                    cost += (luma(a, x, y) - luma(b, x + dx, y + dy)).abs();
                }
            }
            if cost < best.0 {
                best = (cost, (dx, dy));
            }
        }
    }
    best.1
}

#[test]
fn a_shaky_clip_is_held_still_without_showing_its_edges() {
    let dir = workspace("tracking-stabilize");
    let path = project(&dir, r#""duration": 2.4"#);
    let started = std::time::Instant::now();
    let op = r#"{"op": "stabilize", "clip": "f", "strength": 1}"#;
    let (project, notes) = edited(&path, op);
    eprintln!("stabilized in {:?}", started.elapsed());
    assert!(notes[0].contains("zoomed in"), "{notes:?}");
    let timeline = dukcut_engine::resolve(&project, &path).unwrap();
    let images: Vec<Image> = (0..20)
        .map(|frame| stills::frame(&timeline, frame, None).unwrap())
        .collect();
    let mut moved = 0;
    for (n, pair) in images.windows(2).enumerate() {
        let (a, b) = (jitter(n as u32), jitter(n as u32 + 1));
        assert_ne!(a, b);
        let (dx, dy) = shift(&pair[0], &pair[1]);
        moved += dx.abs() + dy.abs();
        // No border: the magenta background shows nowhere along the edges.
        for x in 0..W as u32 {
            for y in [0, H as u32 - 1] {
                let [r, g, b] = pair[1].pixel(x, y);
                assert!(
                    !(r > 200 && b > 200 && g < 80),
                    "frame {}: edge at ({x}, {y})",
                    n + 1
                );
            }
        }
    }
    // Before, it jumps several pixels every frame; after, at most a pixel
    // now and then, from rounding.
    assert!(moved <= 4, "moved {moved} pixels in 19 frames");

    // Asked again, the analysis is kept, and the keys are the same.
    let (again, notes) = edited(&path, op);
    assert!(notes[0].contains("kept from before"), "{notes:?}");
    assert_eq!(again, project);
}
