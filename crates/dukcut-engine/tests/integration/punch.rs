//! `punch_in`, rendered: a source with a white square in the middle and a
//! white dot off-centre, pushed in on. The square grows by the punch's
//! factor while it holds; pushed in on the dot, the dot stays on its pixel
//! all the way in and back while the rest of the picture grows about it.

use crate::common;

use std::path::Path;

use common::{options, workspace};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::stills;
use dukcut_media::Writer;

/// 3 s at 30 fps of black with a white 20×20 square at the middle
/// (150..170, 80..100) and a white 8×8 dot centred on (240, 45), the point
/// `[0.5, -0.5]` of the canvas.
fn make_pattern(path: &Path) {
    let mut writer =
        Writer::create(path, 320, 180, FrameRate::new(30, 1), None, &options()).unwrap();
    for _ in 0..90 {
        writer
            .write_video(|[y, u, v], [stride, u_stride, v_stride]| {
                for row in 0..180 {
                    for x in 0..320 {
                        let lit = ((150..170).contains(&x) && (80..100).contains(&row))
                            || ((236..244).contains(&x) && (41..49).contains(&row));
                        y[row * stride + x] = if lit { 235 } else { 16 };
                    }
                }
                for row in 0..90 {
                    u[row * u_stride..row * u_stride + 160].fill(128);
                    v[row * v_stride..row * v_stride + 160].fill(128);
                }
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// The project on the pattern, with `op` applied.
fn punched(dir: &Path, op: &str) -> Timeline {
    make_pattern(&dir.join("pattern.mp4"));
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#000000"},
            "assets": {"pattern": {"path": "pattern.mp4"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [
                {"id": "a", "asset": "pattern", "start": 0, "duration": 3}]}]}"##,
    )
    .unwrap();
    let mut project = dukcut_engine::read(&path).unwrap();
    let op: dukcut_core::edit::Op = serde_json::from_str(op).unwrap();
    dukcut_core::edit::apply(&mut project, &op).unwrap();
    dukcut_engine::resolve(&project, &path).unwrap()
}

/// The lit run of pixels across `(from..to, y)` or down `(x, from..to)`:
/// its first pixel and its length.
fn run(lit: impl Fn(u32) -> bool, from: u32, to: u32) -> Option<(f64, f64)> {
    let on: Vec<u32> = (from..to).filter(|&n| lit(n)).collect();
    let (first, last) = (*on.first()?, *on.last()?);
    Some((first as f64, (last - first + 1) as f64))
}

/// The centre of the lit blob in the box `x0..x1` × `y0..y1` of `frame`,
/// read along the row and column through `(x, y)`, and its width.
fn blob(timeline: &Timeline, frame: i64, (x, y): (u32, u32), area: [u32; 4]) -> [f64; 3] {
    let image = stills::frame(timeline, frame, None).unwrap();
    let lit = |x: u32, y: u32| image.pixel(x, y)[1] > 128;
    let [x0, x1, y0, y1] = area;
    let (left, width) = run(|n| lit(n, y), x0, x1).expect("lit across");
    let (top, height) = run(|n| lit(x, n), y0, y1).expect("lit down");
    [left + width / 2.0, top + height / 2.0, width]
}

#[test]
fn a_punch_in_grows_the_picture_by_its_factor_while_it_holds() {
    let dir = workspace("punch_in_centre");
    // Held from 1 s to 2 s (frames 30..60), in over 0.2 s before.
    let timeline = punched(
        &dir,
        r#"{"op": "punch_in", "track": "v1", "range": [1, 2], "scale": 1.5, "ramp": 0.2}"#,
    );
    let square = |frame: i64| blob(&timeline, frame, (160, 90), [100, 220, 40, 140]);
    for frame in [15, 23, 66, 80] {
        let [x, y, width] = square(frame);
        assert_eq!(width, 20.0, "frame {frame}: not pushed in yet, or back");
        assert!((x - 160.0).abs() <= 0.5 && (y - 90.0).abs() <= 0.5);
    }
    for frame in [30, 45, 59] {
        let [x, y, width] = square(frame);
        assert!((width - 30.0).abs() <= 1.0, "frame {frame}: {width}");
        assert!((x - 160.0).abs() <= 0.5 && (y - 90.0).abs() <= 0.5);
    }
    // Moving in between.
    let [_, _, width] = square(27);
    assert!(width > 21.0 && width < 29.0, "{width}");
}

#[test]
fn a_punch_in_on_a_point_keeps_that_point_where_it_is() {
    let dir = workspace("punch_in_point");
    let timeline = punched(
        &dir,
        r#"{"op": "punch_in", "clip": "a", "range": [1, 2], "scale": 1.5, "ramp": 0.3, "to": [0.5, -0.5]}"#,
    );
    // The dot, at every frame of the way in, the hold and the way back.
    for frame in 15..80 {
        let [x, y, _] = blob(&timeline, frame, (240, 45), [215, 265, 25, 65]);
        assert!(
            (x - 240.0).abs() <= 1.5 && (y - 45.0).abs() <= 1.5,
            "frame {frame}: the dot is at ({x}, {y})"
        );
    }
    let [_, _, width] = blob(&timeline, 45, (240, 45), [215, 265, 25, 65]);
    assert!((width - 12.0).abs() <= 1.0, "{width}");
    // The square grows about the dot: its centre goes from (160, 90) to
    // (240, 45) + 1.5 × (-80, 45) = (120, 112.5).
    let [x, y, width] = blob(&timeline, 45, (120, 112), [60, 180, 70, 160]);
    assert!(
        (x - 120.0).abs() <= 1.0 && (y - 112.5).abs() <= 1.0,
        "({x}, {y})"
    );
    assert!((width - 30.0).abs() <= 1.0, "{width}");
}
