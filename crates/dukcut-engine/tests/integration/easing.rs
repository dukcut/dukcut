//! Eases that overshoot: a shape moved with `out_back` passes its end
//! position and comes back to it at the frames the curve says, rendered
//! and decoded as well as drawn; one scaled with `in_back` below 0 shows
//! nothing rather than a turned-over picture.

use crate::common;

use std::path::Path;

use common::{options, workspace};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::VideoReader;

fn load(dir: &Path, clip: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [{clip}]}}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// easings.net's `easeOutBack`.
fn out_back(x: f64) -> f64 {
    let (c1, c3) = (1.70158, 2.70158);
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

/// The middle of the bright run along row 90 of a picture, in pixels.
fn middle(row: impl Fn(u32) -> u8) -> Option<f64> {
    let lit: Vec<u32> = (0..320).filter(|&x| row(x) > 128).collect();
    Some((*lit.first()? as f64 + *lit.last()? as f64 + 1.0) / 2.0)
}

#[test]
fn a_shape_eased_out_back_passes_its_end_and_comes_back() {
    let dir = workspace("easing_out_back");
    // From x -0.5 to 0.5 (pixels 80 to 240) over the first second.
    let timeline = load(
        &dir,
        r##"{"id": "box", "start": 0, "duration": 2, "shape": {"size": [0.1, 0.1], "color": "#ffffff"},
             "position": [{"t": 0, "v": [-0.5, 0], "ease": "out_back"}, {"t": 1, "v": [0.5, 0]}]}"##,
    );
    let drawn = |frame: i64| {
        let image = stills::frame(&timeline, frame, None).unwrap();
        middle(|x| image.pixel(x, 90)[0]).unwrap()
    };
    let expected = |frame: i64| {
        let progress = (frame as f64 / 30.0).min(1.0);
        (1.0 + (-0.5 + out_back(progress))) * 160.0
    };
    let centers: Vec<f64> = (0..60).map(drawn).collect();
    for (frame, center) in centers.iter().enumerate() {
        let frame = frame as i64;
        assert!(
            (center - expected(frame)).abs() <= 1.0,
            "frame {frame}: {center}, expected {}",
            expected(frame)
        );
    }
    // Short of the end until frame 11 (out_back reaches 1 at 0.37 s), past
    // it from 12 on (by under a pixel at 29), furthest around frame 17
    // (0.58 s, about 10% of the move: 16 pixels), and on it from the
    // second key on.
    assert!(centers[..=11].iter().all(|&c| c < 240.0), "{centers:?}");
    assert!(centers[12..29].iter().all(|&c| c > 240.0), "{centers:?}");
    let furthest = (0..30)
        .max_by(|&a, &b| centers[a].total_cmp(&centers[b]))
        .unwrap();
    assert!((17..=18).contains(&furthest), "{furthest}: {centers:?}");
    assert!(centers[furthest] >= 255.0, "{}", centers[furthest]);
    assert!(centers[30..].iter().all(|&c| c == 240.0), "{centers:?}");

    // Rendered and decoded, the box is as far out at frame 17.
    let output = dir.join("out.mp4");
    let render = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    dukcut_engine::render(&timeline, &output, &render).unwrap();
    let mut reader = VideoReader::open(&output).unwrap();
    let mut decoded = |frame: i64| {
        let picture = reader
            .frame_at(FrameRate::new(30, 1).frame_time(frame))
            .unwrap();
        let row = &picture.data(0)[90 * picture.stride(0)..];
        middle(|x| row[x as usize]).unwrap()
    };
    for frame in [5, 17, 25, 40] {
        let found = decoded(frame);
        assert!(
            (found - centers[frame as usize]).abs() <= 1.0,
            "frame {frame}: {found}, drawn {}",
            centers[frame as usize]
        );
    }
}

#[test]
fn a_scale_eased_below_zero_shows_nothing() {
    let dir = workspace("easing_scale_below_zero");
    // From 0.05 up to 1 with in_back, which first pulls back by about 10%
    // of the move: below 0 between about 0.06 s and 0.55 s.
    let timeline = load(
        &dir,
        r##"{"id": "box", "start": 0, "duration": 2, "shape": {"size": [0.5, 0.5], "color": "#ffffff"},
             "scale": [{"t": 0, "v": 0.5, "ease": "in_back"}, {"t": 1, "v": 1}],
             "opacity": [{"t": 0, "v": 0.2, "ease": "out_elastic"}, {"t": 1, "v": 1}]}"##,
    );
    let lit = |frame: i64| {
        let image = stills::frame(&timeline, frame, None).unwrap();
        image.pixel(160, 90)[0]
    };
    // At frame 4 out_elastic takes the opacity to about 1.3, held at 1:
    // the middle is fully white, while the box is just under half size.
    let opacity = {
        let x: f64 = 4.0 / 30.0;
        0.2 + 0.8
            * (2f64.powf(-10.0 * x) * ((x * 10.0 - 0.75) * 2.0 * std::f64::consts::PI / 3.0).sin()
                + 1.0)
    };
    assert!(opacity > 1.2, "{opacity}");
    assert_eq!(lit(4), 255);

    let gone = load(
        &dir,
        r##"{"id": "box", "start": 0, "duration": 2, "shape": {"size": [0.5, 0.5], "color": "#ffffff"},
             "scale": [{"t": 0, "v": 0.05, "ease": "in_back"}, {"t": 1, "v": 1}]}"##,
    );
    let shown = |frame: i64| stills::frame(&gone, frame, None).unwrap().pixel(160, 90)[0];
    let scale = |frame: i64| {
        let x = frame as f64 / 30.0;
        0.05 + 0.95 * (2.70158 * x * x * x - 1.70158 * x * x)
    };
    for frame in 0..45 {
        match scale(frame.min(30)) {
            s if s <= 0.0 => assert_eq!(shown(frame), 0, "frame {frame}"),
            s if s > 0.2 => assert_eq!(shown(frame), 255, "frame {frame}"),
            _ => {}
        }
    }
    assert!((1..30).any(|frame| scale(frame) < 0.0));
}
