//! Reframing a wide picture for a vertical variant, on a source whose
//! subject is known: a skin-coloured figure over a textured background
//! shaken by a known camera jitter, in three shots: standing still at the
//! right (where a centred crop cuts it off), walking slowly across a new
//! background, then a flat grey picture with nobody in it.

use crate::common;

use std::path::{Path, PathBuf};

use common::{options, workspace};
use dukcut_core::edit::{Op, apply_in};
use dukcut_core::motion::{Behaviour, ReframeRequest};
use dukcut_core::project::Animated;
use dukcut_core::{FrameRate, Project};
use dukcut_engine::edits::Media;
use dukcut_engine::motion::{Limits, planning};
use dukcut_engine::stills;
use dukcut_media::Writer;

const W: usize = 128;
const H: usize = 72;
const FPS: u32 = 20;
/// The first frames of the walk and of the empty shot.
const WALK: u32 = 40;
const EMPTY: u32 = 100;
const FRAMES: u32 = 140;
/// The figure's size.
const FIGURE: (i32, i32) = (14, 26);

/// How far the camera shakes the picture on frame `n`.
fn jitter(n: u32) -> (i32, i32) {
    const X: [i32; 7] = [0, 2, -2, 1, -1, 2, -1];
    const Y: [i32; 5] = [0, -1, 1, 1, -1];
    (X[(n % 7) as usize], Y[(n % 5) as usize])
}

/// The middle of the figure on frame `n`, before the jitter: still at the
/// right (it sways a pixel, as someone talking does), then walking from
/// the left to the right at 0.6 frame widths a second.
fn figure(n: u32) -> (f64, f64) {
    match n < WALK {
        true => (100.0 + [0.0, 1.0, 0.0, -1.0][(n % 4) as usize], 40.0),
        false => (30.0 + (n - WALK) as f64 * 70.0 / 60.0, 40.0),
    }
}

fn texture(x: i32, y: i32, dark: bool) -> u8 {
    let (x, y) = (x as f64, y as f64);
    let v = 0.5
        + 0.3 * (x * 0.41 + y * 0.13).sin() * (y * 0.37 - x * 0.07).cos()
        + 0.2 * ((x + 2.0 * y) * 0.23).sin();
    match dark {
        false => (60.0 + 150.0 * v).clamp(20.0, 235.0) as u8,
        true => (20.0 + 70.0 * v).clamp(16.0, 235.0) as u8,
    }
}

fn make_source(path: &Path) {
    let mut writer = Writer::create(
        path,
        W as u32,
        H as u32,
        FrameRate::new(FPS, 1),
        None,
        &options(),
    )
    .unwrap();
    for n in 0..FRAMES {
        let (jx, jy) = jitter(n);
        let (fx, fy) = figure(n);
        let (left, top) = (
            (fx - FIGURE.0 as f64 / 2.0).round() as i32 + jx,
            (fy - FIGURE.1 as f64 / 2.0).round() as i32 + jy,
        );
        let on = |x: i32, y: i32| {
            n < EMPTY && (left..left + FIGURE.0).contains(&x) && (top..top + FIGURE.1).contains(&y)
        };
        writer
            .write_video(|[y, u, v], [stride, us, vs]| {
                for row in 0..H as i32 {
                    for x in 0..W as i32 {
                        y[row as usize * stride + x as usize] = match (on(x, row), n >= EMPTY) {
                            (true, _) => 150 + ((x * 7 + row * 3) % 5) as u8 * 8,
                            (false, true) => 128,
                            (false, false) => texture(x - jx, row - jy, n >= WALK),
                        };
                    }
                }
                for row in 0..H as i32 / 2 {
                    for x in 0..W as i32 / 2 {
                        let skin = on(2 * x, 2 * row) || on(2 * x + 1, 2 * row + 1);
                        u[row as usize * us + x as usize] = if skin { 110 } else { 128 };
                        v[row as usize * vs + x as usize] = if skin { 152 } else { 128 };
                    }
                }
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

fn project(dir: &Path) -> PathBuf {
    make_source(&dir.join("wide.mp4"));
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        format!(
            r#"{{"version": 1, "output": {{"width": {W}, "height": {H}, "fps": {FPS}}},
            "assets": {{"wide": {{"path": "wide.mp4"}}}},
            "variants": {{"vertical": {{"width": 36, "height": 64}}}},
            "tracks": [{{"id": "v1", "kind": "video", "clips": [{{"id": "f", "asset": "wide", "start": 0, "duration": 7}}]}}]}}"#
        ),
    )
    .unwrap();
    path
}

/// The share of a frame of the vertical variant that shows the figure.
fn figure_shown(project: &Project, path: &Path, frame: i64) -> f64 {
    let timeline = dukcut_engine::resolve_variant(project, path, "vertical").unwrap();
    skin(&timeline, frame)
}

/// The share of a frame's pixels that show the figure.
fn skin(timeline: &dukcut_core::Timeline, frame: i64) -> f64 {
    let image = stills::frame(timeline, frame, None).unwrap();
    let skin = (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, _, b] = image.pixel(x, y);
            r as i32 - b as i32 > 40
        })
        .count();
    skin as f64 / (image.width * image.height) as f64
}

#[test]
fn the_vertical_frame_holds_still_pans_with_a_walk_cuts_with_the_picture_and_centres_on_nothing() {
    let dir = workspace("reframe");
    let path = project(&dir);
    let project = dukcut_engine::read(&path).unwrap();
    let request = ReframeRequest {
        variant: Some("vertical".into()),
        clips: Vec::new(),
        smooth: 0.5,
    };
    let planned = planning(&project, &path, &request).unwrap();
    let shots = &planned.reframe.shots;
    let summary: Vec<_> = shots
        .iter()
        .map(|s| (s.start, s.behaviour, s.confidence, s.low, s.inside))
        .collect();
    assert_eq!(shots.len(), 3, "{summary:?}");
    // One shot per shot of the picture, cut on its first frame.
    assert_eq!((shots[1].start, shots[2].start), (2.0, 5.0), "{summary:?}");
    assert_eq!(shots[0].behaviour, Behaviour::Locked, "{summary:?}");
    assert_eq!(shots[1].behaviour, Behaviour::Pan, "{summary:?}");
    assert_eq!(shots[2].behaviour, Behaviour::Centred, "{summary:?}");
    assert!(
        !shots[0].low && !shots[1].low && shots[2].low,
        "{summary:?}"
    );
    let window = 72.0 * 9.0 / 16.0;
    let middle = |frame: u32| {
        let look = &planned.looks[frame as usize];
        assert_eq!(look.frame, frame as i64);
        (look.window[0] + look.window[2]) / 2.0
    };
    // The figure is inside the frame kept, whole, on every frame it shows.
    for n in 0..EMPTY {
        let (x, _) = figure(n);
        let x = x + jitter(n).0 as f64;
        let c = middle(n);
        assert!(
            (x - c).abs() + FIGURE.0 as f64 / 2.0 <= window / 2.0,
            "frame {n}: figure at {x}, frame kept around {c}"
        );
    }
    // Locked: one framing for the still figure, despite the shake.
    assert!((0..WALK).all(|n| middle(n) == middle(0)));
    // The cut: on the first frame of the walk, from the right to the left.
    assert!(middle(WALK - 1) > 90.0 && middle(WALK) < 40.0);
    // The pan stays within the limits of speed and acceleration.
    let limits = Limits::of(0.5);
    let fps = FPS as f64;
    let speeds: Vec<f64> = (WALK..EMPTY - 1)
        .map(|n| (middle(n + 1) - middle(n)) * fps)
        .collect();
    assert!(speeds.iter().any(|v| v.abs() > 0.2 * window), "{speeds:?}");
    for pair in speeds.windows(2) {
        assert!(pair[1].abs() <= limits.speed * window * 1.01, "{speeds:?}");
        assert!(
            (pair[1] - pair[0]).abs() * fps <= limits.accel * window * 1.05,
            "{speeds:?}"
        );
    }
    // Nobody: the middle, with low confidence.
    assert!((EMPTY..FRAMES).all(|n| middle(n) == 64.0));
    assert!(shots[2].confidence < 0.2, "{summary:?}");

    // Written as the variant's focus: the figure shows in the vertical
    // frame where the centred crop of the variant cut it off.
    let centred = figure_shown(&project, &path, 20);
    let mut edited = project.clone();
    let mut notes = Vec::new();
    let op: Op = serde_json::from_str(r#"{"op": "reframe", "variant": "vertical"}"#).unwrap();
    apply_in(&mut edited, &op, &mut notes, &Media::new(&path)).unwrap();
    assert!(notes.iter().any(|n| n.contains("locked")), "{notes:?}");
    assert!(
        notes.last().unwrap().contains("look at 5.000-7.000"),
        "{notes:?}"
    );
    let Animated::Keys(keys) = &edited.variants["vertical"].focus else {
        panic!("{:?}", edited.variants["vertical"].focus)
    };
    assert!(keys.len() < 40, "{} keys", keys.len());
    assert!(centred < 0.01, "{centred}");
    for frame in [20, 70] {
        assert!(figure_shown(&edited, &path, frame) > 0.08, "frame {frame}");
    }
    // The analysis is kept: asked again, it is not done again.
    let again = planning(&project, &path, &request).unwrap();
    assert!(again.reframe.cached && again.reframe.shots == *shots);

    // A vertical project playing the wide clip: its own position moves,
    // and a clip shown whole is made to cover the canvas first.
    let mut vertical = project.clone();
    vertical.variants.clear();
    (vertical.output.width, vertical.output.height) = (36, 64);
    vertical.tracks[0].clips[0].fit = dukcut_core::project::Fit::Contain;
    let mut notes = Vec::new();
    let op: Op = serde_json::from_str(r#"{"op": "reframe"}"#).unwrap();
    apply_in(&mut vertical, &op, &mut notes, &Media::new(&path)).unwrap();
    let clip = &vertical.tracks[0].clips[0];
    assert_eq!(clip.fit, dukcut_core::project::Fit::Cover);
    assert!(matches!(clip.position, Animated::Keys(_)), "{notes:?}");
    let timeline = dukcut_engine::resolve(&vertical, &path).unwrap();
    assert!(skin(&timeline, 20) > 0.08);
}
