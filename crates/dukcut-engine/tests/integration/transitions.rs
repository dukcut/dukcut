//! Transitions between neighbouring clips: what each kind looks like as it
//! goes, how the sound crosses over, and that pieces, workers and ranges
//! render them the same.

use crate::common;

use std::path::Path;

use common::{
    RATE,
    media::{make_clip, tone},
    options,
    project::load_with_assets,
    sound::{component, pull},
    workspace,
};
use dukcut_core::{Timeline, describe};
use dukcut_engine::RenderOptions;
use dukcut_engine::stills;
use dukcut_media::{EncodeOptions, VideoReader};

/// Asserts the colour at `(x, y)` of output frame `frame`, within rounding.
#[track_caller]
fn assert_colour(timeline: &Timeline, frame: i64, (x, y): (u32, u32), expected: [i32; 3]) {
    let found = stills::frame(timeline, frame, None).unwrap().pixel(x, y);
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(&f, e)| (f as i32 - e).abs() <= 4),
        "frame {frame} at ({x}, {y}): {found:?}, expected {expected:?}"
    );
}

const RED: [i32; 3] = [255, 0, 0];
const BLUE: [i32; 3] = [0, 0, 255];
const BLACK: [i32; 3] = [0, 0, 0];

/// A red clip until 2 s, then a blue one coming in with `transition`.
/// The transition lasts 31 frames, 45 to 75: 15 before the cut at frame
/// 60 and 16 after, so frame 60 is its exact middle.
fn red_to_blue(dir: &Path, red: &str, transition: &str) -> Timeline {
    load_with_assets(
        dir,
        "",
        &format!(
            r##"{{"id": "v", "kind": "video", "clips": [
                {{"id": "a", "shape": {{"size": {red}, "color": "#ff0000"}}, "start": 0, "duration": 2}},
                {{"id": "b", "shape": {{"size": [1, 1], "color": "#0000ff"}}, "start": 2, "duration": 2,
                  "transition": {{"duration": 1.0333333, {transition}}}}}]}}"##
        ),
    )
}

#[test]
fn each_kind_goes_from_one_picture_to_the_other() {
    let dir = workspace("transition-kinds");
    let mid = (160, 90);
    // Progress is sampled mid-frame: 1/62 of the way at the first frame,
    // 1/2 at the middle one, 61/62 at the last. The frames around it are
    // the clips alone.
    let dissolve = red_to_blue(&dir, "[1, 1]", r#""kind": "dissolve""#);
    assert_colour(&dissolve, 44, mid, RED);
    assert_colour(&dissolve, 45, mid, [251, 0, 4]);
    assert_colour(&dissolve, 60, mid, [128, 0, 128]);
    assert_colour(&dissolve, 75, mid, [4, 0, 251]);
    assert_colour(&dissolve, 76, mid, BLUE);
    let text = describe::at(&dissolve, 60);
    assert!(
        text.contains("v  a -> b  dissolve 50% (16 of 31 frames)"),
        "{text}"
    );

    let dip = red_to_blue(&dir, "[1, 1]", r#""kind": "dip""#);
    assert_colour(&dip, 45, mid, [247, 0, 0]);
    assert_colour(&dip, 52, mid, [132, 0, 0]);
    assert_colour(&dip, 60, mid, BLACK);
    assert_colour(&dip, 75, mid, [0, 0, 247]);
    let quiet = dukcut_engine::check::CheckOptions {
        audio: false,
        ..Default::default()
    };
    let findings = dukcut_engine::check::check(&dip, &quiet).unwrap();
    assert!(
        findings.is_empty(),
        "a dip is black on purpose: {findings:?}"
    );
    let white = red_to_blue(&dir, "[1, 1]", r##""kind": "dip", "color": "#ffffff""##);
    assert_colour(&white, 60, mid, [255, 255, 255]);

    // A wipe's edge moves the way it is going; the new picture is behind it.
    let wipe = red_to_blue(&dir, "[1, 1]", r#""kind": "wipe""#);
    assert_colour(&wipe, 45, (300, 90), RED);
    assert_colour(&wipe, 45, (316, 90), BLUE);
    assert_colour(&wipe, 60, (150, 90), RED);
    assert_colour(&wipe, 60, (170, 90), BLUE);
    assert_colour(&wipe, 75, (2, 90), RED);
    assert_colour(&wipe, 75, (10, 90), BLUE);
    let down = red_to_blue(&dir, "[1, 1]", r#""kind": "wipe", "direction": "down""#);
    assert_colour(&down, 60, (160, 80), BLUE);
    assert_colour(&down, 60, (160, 100), RED);

    // Slide brings the new picture in over the old one, which stays; push
    // moves both. The red clip is a square in the middle to tell them apart.
    let slide = red_to_blue(&dir, "[0.25, 0.4444]", r#""kind": "slide""#);
    assert_colour(&slide, 60, (140, 90), RED);
    assert_colour(&slide, 60, (20, 90), BLACK);
    assert_colour(&slide, 60, (220, 90), BLUE);
    let push = red_to_blue(&dir, "[0.25, 0.4444]", r#""kind": "push""#);
    assert_colour(&push, 60, (20, 90), RED);
    assert_colour(&push, 60, (140, 90), BLACK);
    assert_colour(&push, 60, (220, 90), BLUE);
    let up = red_to_blue(&dir, "[1, 1]", r#""kind": "slide", "direction": "up""#);
    assert_colour(&up, 60, (160, 80), RED);
    assert_colour(&up, 60, (160, 100), BLUE);
    let right = red_to_blue(&dir, "[1, 1]", r#""kind": "push", "direction": "right""#);
    assert_colour(&right, 60, (150, 90), BLUE);
    assert_colour(&right, 60, (170, 90), RED);
}

#[test]
fn pushed_pictures_meet_without_a_seam() {
    // Both pictures move by even pixels, so where they meet falls between
    // two chroma samples too: no sample is shared with the black below.
    let dir = workspace("transition-seam");
    let push = red_to_blue(&dir, "[1, 1]", r#""kind": "push""#);
    for frame in 45..=75 {
        let picture = stills::frame(&push, frame, None).unwrap();
        for x in 0..320 {
            let found = picture.pixel(x, 90);
            assert!(
                [RED, BLUE]
                    .iter()
                    .any(|colour| found
                        .iter()
                        .zip(colour)
                        .all(|(&f, &c)| (f as i32 - c).abs() <= 4)),
                "frame {frame} at x {x}: {found:?}"
            );
        }
    }
}

#[test]
fn each_clip_keeps_its_own_look_and_animation_in_a_transition() {
    let dir = workspace("transition-look");
    // The incoming clip is half transparent, and its opacity animation
    // starts at its own start: before it, the first key's value holds.
    let timeline = load_with_assets(
        &dir,
        "",
        r##"{"id": "bottom", "kind": "video", "clips": [
                {"id": "ground", "shape": {"size": [1, 1], "color": "#00ff00"}, "start": 0, "duration": 4}]},
            {"id": "v", "kind": "video", "clips": [
                {"id": "a", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 2},
                {"id": "b", "shape": {"size": [1, 1], "color": "#0000ff"}, "start": 2, "duration": 2,
                 "opacity": [{"t": 0, "v": 0.5}, {"t": 1, "v": 1}],
                 "transition": {"kind": "dissolve", "duration": 1.0333333}}]}"##,
    );
    // 5.5 of 31 frames in, before b starts: 45/256 of (blue at 0.5 over green).
    assert_colour(&timeline, 50, (160, 90), [210, 22, 22]);
    // Middle frame: half red, half (blue at 0.5 over green).
    assert_colour(&timeline, 60, (160, 90), [128, 64, 64]);
    // After it, b alone at its animated opacity: 0.5 + 0.5 × 16/30.
    assert_colour(&timeline, 76, (160, 90), [0, 60, 196]);
}

/// Flat pictures: frame `n` of `a.mp4` has luma 20 + n, of `b.mp4` 220 - n;
/// both 6 s long, with a tone.
fn sources(dir: &Path, source: &EncodeOptions) {
    make_clip(
        &dir.join("a.mp4"),
        30,
        180,
        source,
        |n| (20 + n) as u8,
        |_| 0.5,
    );
    make_clip(
        &dir.join("b.mp4"),
        30,
        180,
        source,
        |n| (220 - n) as u8,
        |_| 0.5,
    );
}

fn decoded(path: &Path, frames: std::ops::Range<i64>) -> Vec<i32> {
    let mut reader = VideoReader::open(path).unwrap();
    frames
        .map(|frame| {
            let picture = reader
                .frame_at(dukcut_core::FrameRate::new(30, 1).frame_time(frame))
                .unwrap();
            picture.data(0)[90 * picture.stride(0) + 160] as i32
        })
        .collect()
}

#[test]
fn a_transition_renders_the_same_across_pieces_workers_and_ranges() {
    let dir = workspace("transition-pieces");
    sources(&dir, &options());
    // A 4.4 s dissolve centred on 3 s: frames 24 to 156, longer than a
    // piece, so pieces start inside it as well as at the cut.
    let timeline = load_with_assets(
        &dir,
        r#""a": {"path": "a.mp4"}, "b": {"path": "b.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "c1", "asset": "a", "start": 0, "duration": 3},
            {"id": "c2", "asset": "b", "start": 3, "in": 2.5, "duration": 3, "transition": {"kind": "dissolve", "duration": 4.4}}]}"#,
    );
    let render = |name: &str, workers: usize, frames: Option<std::ops::Range<i64>>| {
        let output = dir.join(name);
        let options = RenderOptions {
            encode: options(),
            reencode_all: true,
            workers: Some(workers),
            frames,
            ..Default::default()
        };
        dukcut_engine::render(&timeline, &output, &options).unwrap();
        output
    };
    // One compositor going through every piece, or a fresh one for each.
    let one = std::fs::read(render("one.mp4", 1, None)).unwrap();
    let many = std::fs::read(render("many.mp4", 4, None)).unwrap();
    assert!(
        one == many,
        "the same bytes however the pieces are shared out"
    );

    // What the compositor draws for each frame on its own, from scratch.
    let expected: Vec<i32> = (0..180)
        .map(|frame| {
            let shown = |n: i64, base: i64, step: i64| base + step * n;
            let p = ((frame - 24) as f64 + 0.5) / 132.0;
            match frame {
                0..24 => shown(frame, 20, 1) as f64,
                156.. => shown(frame - 90 + 75, 220, -1) as f64,
                _ => {
                    let a = shown(frame, 20, 1) as f64;
                    let b = shown(frame - 90 + 75, 220, -1) as f64;
                    a + (b - a) * (p * 256.0).round() / 256.0
                }
            }
        })
        .map(|luma| luma.round() as i32)
        .collect();
    let whole = decoded(&dir.join("one.mp4"), 0..180);
    for (frame, (found, wanted)) in whole.iter().zip(&expected).enumerate() {
        assert!(
            (found - wanted).abs() <= 2,
            "frame {frame}: {found}, expected {wanted}"
        );
    }
    // A range starting mid-transition.
    let part = decoded(&render("part.mp4", 2, Some(100..170)), 0..70);
    for (n, found) in part.iter().enumerate() {
        assert!((found - whole[100 + n]).abs() <= 2, "range frame {n}");
    }
}

#[test]
fn frames_outside_a_transition_are_still_copied() {
    let dir = workspace("transition-copy");
    let source = EncodeOptions {
        preset: Some("ultrafast".into()),
        crf: Some(8),
        keyframe_interval: Some(15),
        ..Default::default()
    };
    sources(&dir, &source);
    let project = |transition: &str| {
        load_with_assets(
            &dir,
            r#""a": {"path": "a.mp4"}, "b": {"path": "b.mp4"}"#,
            &format!(
                r#"{{"id": "v", "kind": "video", "clips": [
                    {{"id": "c1", "asset": "a", "start": 0, "duration": 3}},
                    {{"id": "c2", "asset": "b", "start": 3, "in": 1, "duration": 3{transition}}}]}}"#
            ),
        )
    };
    let output = dir.join("out.mp4");
    let render = |timeline: &Timeline| {
        let options = RenderOptions {
            encode: options(),
            ..Default::default()
        };
        dukcut_engine::render(timeline, &output, &options).unwrap()
    };
    // Both clips start on keyframes and are whole groups of 15 frames.
    assert_eq!(render(&project("")).copied, 180);
    // The 1 s dissolve covers frames 75 to 105: those two groups are composited.
    let stats = render(&project(
        r#", "transition": {"kind": "dissolve", "duration": 1}"#,
    ));
    assert_eq!(stats.copied, 150);
    let shown = decoded(&output, 0..180);
    for frame in [0, 74, 105, 170] {
        let wanted = if frame < 90 {
            20 + frame
        } else {
            220 - (frame - 90 + 30)
        };
        assert!((shown[frame as usize] - wanted).abs() <= 2, "frame {frame}");
    }
    // In the middle of the dissolve, halfway between the two sources.
    let (a, b) = (20 + 90, 220 - 30);
    assert!((shown[90] - (a + b) / 2).abs() <= 3, "{}", shown[90]);
}

fn sound(dir: &Path, clips: &str) -> Timeline {
    load_with_assets(
        dir,
        r#""low": {"path": "low.wav"}, "high": {"path": "high.wav"}"#,
        &format!(r#"{{"id": "m", "kind": "audio", "clips": [{clips}]}}"#),
    )
}

#[test]
fn sound_crosses_over_without_a_dip_or_a_bump() {
    let dir = workspace("transition-sound");
    tone(&dir.join("low.wav"), 10.0, 600.0, |_| 0.5);
    tone(&dir.join("high.wav"), 10.0, 1500.0, |_| 0.5);

    // Two parts of one recording that follow on: the crossfade is linear,
    // so the sound is the recording as if it had not been cut at all.
    let joined = pull(
        &sound(
            &dir,
            r#"{"id": "x", "asset": "low", "start": 0, "in": 1, "duration": 2},
               {"id": "y", "asset": "low", "start": 2, "in": 3, "duration": 2, "transition": {"kind": "dissolve", "duration": 1}}"#,
        ),
        0,
    );
    let whole = pull(
        &sound(
            &dir,
            r#"{"id": "x", "asset": "low", "start": 0, "in": 1, "duration": 4}"#,
        ),
        0,
    );
    let error = joined
        .iter()
        .zip(&whole)
        .fold(0f32, |most, (a, b)| most.max((a - b).abs()));
    assert!(error < 1e-4, "differs by {error}");

    // Unrelated sounds cross at equal power: each at 0.707 in the middle.
    let crossed = pull(
        &sound(
            &dir,
            r#"{"id": "x", "asset": "low", "start": 0, "duration": 2},
               {"id": "y", "asset": "high", "start": 2, "in": 1, "duration": 2, "transition": {"kind": "wipe", "duration": 1}}"#,
        ),
        0,
    );
    let middle = |hz| component(&crossed, 0, hz, 1.95, 2.05) / 0.5;
    assert!((middle(600.0) - 0.707).abs() < 0.02, "{}", middle(600.0));
    assert!((middle(1500.0) - 0.707).abs() < 0.02, "{}", middle(1500.0));
    assert!(component(&crossed, 0, 600.0, 2.5, 3.5) < 0.005);

    // A dip goes through silence; the clips' own gain still applies.
    let dipped = pull(
        &sound(
            &dir,
            r#"{"id": "x", "asset": "low", "start": 0, "duration": 2, "gain_db": -6},
               {"id": "y", "asset": "high", "start": 2, "in": 1, "duration": 2, "transition": {"kind": "dip", "duration": 1}}"#,
        ),
        0,
    );
    let quiet = dipped[(1.99 * RATE as f64) as usize * 2..(2.01 * RATE as f64) as usize * 2]
        .iter()
        .fold(0f32, |most, s| most.max(s.abs()));
    assert!(quiet < 0.02, "{quiet}");
    assert!((component(&dipped, 0, 600.0, 0.2, 1.2) - 0.25).abs() < 0.01);
    assert!((component(&dipped, 0, 600.0, 1.6, 1.7) - 0.25 * 0.75).abs() < 0.02);
}

#[test]
fn a_silent_neighbour_lets_the_other_fade_and_a_restart_mid_way_matches() {
    let dir = workspace("transition-silent");
    tone(&dir.join("low.wav"), 10.0, 600.0, |_| 0.5);
    tone(&dir.join("high.wav"), 10.0, 1500.0, |_| 0.5);
    // A muted clip, then a sped-up one that keeps its pitch.
    let timeline = sound(
        &dir,
        r#"{"id": "x", "asset": "low", "start": 0, "in": 1, "duration": 2},
           {"id": "y", "asset": "high", "start": 2, "in": 1, "duration": 2, "mute": true, "transition": {"kind": "dissolve", "duration": 1}},
           {"id": "z", "asset": "low", "start": 4, "in": 4, "duration": 2, "speed": 1.5, "transition": {"kind": "dissolve", "duration": 1}}"#,
    );
    let whole = pull(&timeline, 0);
    // x fades out alone over the first transition (at equal power: the
    // muted clip still plays another file).
    let x = |from| component(&whole, 0, 600.0, from, from + 0.1) / 0.5;
    assert!((x(1.0) - 1.0).abs() < 0.02);
    assert!((x(1.95) - 0.707).abs() < 0.03, "{}", x(1.95));
    assert!(
        component(&whole, 0, 1500.0, 1.5, 2.5) < 0.005,
        "the muted clip is not heard"
    );
    assert!(x(2.6) < 0.01);
    // z fades in over the second, from 3.5 s.
    assert!((x(5.0) - 1.0).abs() < 0.05, "{}", x(5.0));
    // Mixing that starts inside either transition gets the same samples.
    for seconds in [1.7, 2.3, 3.6, 4.4] {
        let start = (seconds * RATE as f64) as i64 + 13;
        assert!(
            pull(&timeline, start) == whole[start as usize * 2..],
            "from {seconds}s"
        );
    }
}

/// The montage transitions' pictures, 320×180, in shades of grey (and of
/// green for `b`), never near the magenta of the background.
fn montage_pictures(dir: &Path) {
    let picture = |name: &str, colour: &dyn Fn(u32, u32) -> [u8; 3]| {
        let mut image = dukcut_engine::image::Image::new(320, 180, [0; 3]);
        for y in 0..180 {
            for x in 0..320 {
                let at = ((y * 320 + x) * 3) as usize;
                image.pixels[at..at + 3].copy_from_slice(&colour(x, y));
            }
        }
        image.save_png(&dir.join(format!("{name}.png"))).unwrap();
    };
    let grey = |lit: bool| if lit { [235; 3] } else { [100; 3] };
    picture("checks", &|x, y| match (x / 8 + y / 8) % 2 {
        0 => [60; 3],
        _ => [200; 3],
    });
    picture("b", &|x, y| match (x / 10 + y / 10) % 2 {
        0 => [10, 60, 30],
        _ => [40, 170, 70],
    });
    picture("upright", &|x, _| grey((150..170).contains(&x)));
    picture("across", &|_, y| grey((80..100).contains(&y)));
    picture("arm", &|x, y| {
        grey((170..300).contains(&x) && (85..95).contains(&y))
    });
    picture("square", &|x, y| {
        grey((140..180).contains(&x) && (70..110).contains(&y))
    });
}

/// Picture `a` until 2 s, then `b` (`checks` and `b` unless said) coming
/// in with `transition`, which lasts 0.4 s: 12 frames, 54 to 65, the cut
/// between 59 and 60. On a magenta background.
fn montage(dir: &Path, a: &str, transition: &str, output: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#ff00ff"{output}}},
            "assets": {{"a": {{"path": "{a}.png"}}, "b": {{"path": "b.png"}}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
                {{"id": "c1", "asset": "a", "start": 0, "duration": 2}},
                {{"id": "c2", "asset": "b", "start": 2, "duration": 2{transition}}}]}}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// The montage kinds, each with its other way.
const MONTAGES: [&str; 8] = [
    r#""kind": "whip""#,
    r#""kind": "whip", "direction": "right""#,
    r#""kind": "whip", "direction": "up""#,
    r#""kind": "whip", "direction": "down""#,
    r#""kind": "zoom""#,
    r#""kind": "zoom", "zoom": "out""#,
    r#""kind": "spin""#,
    r#""kind": "spin", "angle": -360"#,
];

fn with(kind: &str) -> String {
    format!(r#", "transition": {{{kind}, "duration": 0.4}}"#)
}

/// The mean of the three channels of every pixel, row by row.
fn lumas(timeline: &Timeline, frame: i64) -> Vec<f64> {
    let image = stills::frame(timeline, frame, None).unwrap();
    image
        .pixels
        .chunks(3)
        .map(|p| p.iter().map(|&v| v as f64).sum::<f64>() / 3.0)
        .collect()
}

/// How much the picture changes from each pixel to the next, across and
/// down, in a `columns` × `rows` part of it, per pixel.
fn detail(lumas: &[f64], columns: std::ops::Range<usize>, rows: std::ops::Range<usize>) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for y in rows.clone() {
        for x in columns.clone() {
            if x + 1 < 320 && y + 1 < 180 {
                let here = lumas[y * 320 + x];
                sum +=
                    (lumas[y * 320 + x + 1] - here).abs() + (lumas[(y + 1) * 320 + x] - here).abs();
                count += 1.0;
            }
        }
    }
    sum / count
}

#[test]
fn montage_transitions_never_show_the_background_and_leave_the_frames_around_them_alone() {
    let dir = workspace("transition-montage-cover");
    montage_pictures(&dir);
    let plain = montage(&dir, "checks", "", "");
    let before = stills::frame(&plain, 53, None).unwrap().pixels;
    let after = stills::frame(&plain, 66, None).unwrap().pixels;
    for kind in MONTAGES {
        let timeline = montage(&dir, "checks", &with(kind), "");
        assert!(
            stills::frame(&timeline, 53, None).unwrap().pixels == before,
            "{kind}: the frame before"
        );
        assert!(
            stills::frame(&timeline, 66, None).unwrap().pixels == after,
            "{kind}: the frame after"
        );
        for frame in 54..66 {
            let image = stills::frame(&timeline, frame, None).unwrap();
            let shown = image
                .pixels
                .chunks(3)
                .position(|p| p[0] > 120 && p[2] > 120 && p[1] < 90);
            assert!(
                shown.is_none(),
                "{kind}: frame {frame} shows the background at pixel {shown:?}"
            );
        }
    }
}

#[test]
fn montage_transitions_move_the_way_they_say() {
    let dir = workspace("transition-montage-ways");
    montage_pictures(&dir);
    // The middle of the light above the grey along a row or a column, or
    // over a part of the picture: where the bright feature is.
    let middle = |lumas: &[f64], along: &dyn Fn(usize) -> (usize, f64)| {
        let (mut mass, mut moment) = (0.0, 0.0);
        for (i, &luma) in lumas.iter().enumerate() {
            let (keep, at) = (along(i).0, along(i).1);
            if keep == 1 {
                let light = (luma - 100.0).max(0.0);
                mass += light;
                moment += light * at;
            }
        }
        (moment / mass, mass)
    };
    let row = |i: usize| ((i / 320 == 40) as usize, (i % 320) as f64);
    let column = |i: usize| ((i % 320 == 40) as usize, (i / 320) as f64);
    let right_half = |i: usize| ((i % 320 >= 200) as usize, (i / 320) as f64);
    let everywhere = |_: usize| (1, 0.0);
    // Three frames in, the picture has gone a few tens of pixels; on the
    // first frame, under a pixel.
    let x = |kind: &str, frame: i64| {
        middle(
            &lumas(&montage(&dir, "upright", &with(kind), ""), frame),
            &row,
        )
        .0
    };
    let (rest, first) = (x(r#""kind": "whip""#, 53), x(r#""kind": "whip""#, 54));
    assert!((first - rest).abs() < 1.0, "{rest} {first}");
    let left = x(r#""kind": "whip""#, 56);
    let right = x(r#""kind": "whip", "direction": "right""#, 56);
    assert!(left < 150.0 && right > 170.0, "{left} {right}");
    assert!(
        ((rest - left) - (right - rest)).abs() < 0.1,
        "{left} {right}"
    );
    let y = |kind: &str| {
        middle(
            &lumas(&montage(&dir, "across", &with(kind), ""), 56),
            &column,
        )
        .0
    };
    let (up, down) = (
        y(r#""kind": "whip", "direction": "up""#),
        y(r#""kind": "whip", "direction": "down""#),
    );
    assert!(up < 82.0 && down > 98.0, "{up} {down}");
    // Clockwise, the arm out to the right turns down.
    let arm = |kind: &str| {
        middle(
            &lumas(&montage(&dir, "arm", &with(kind), ""), 56),
            &right_half,
        )
        .0
    };
    let (clockwise, counter) = (
        arm(r#""kind": "spin""#),
        arm(r#""kind": "spin", "angle": -360"#),
    );
    assert!(clockwise > 95.0 && counter < 85.0, "{clockwise} {counter}");
    // Zooming in, the square grows: there is more of its light.
    let light = |kind: &str, frame: i64| {
        middle(
            &lumas(&montage(&dir, "square", &with(kind), ""), frame),
            &everywhere,
        )
        .1
    };
    let still = light(r#""kind": "zoom""#, 53);
    let (bigger, smaller) = (
        light(r#""kind": "zoom""#, 57),
        light(r#""kind": "zoom", "zoom": "out""#, 57),
    );
    assert!(
        bigger > 1.3 * still && smaller < 0.8 * still,
        "{still} {bigger} {smaller}"
    );
}

#[test]
fn montage_transitions_blur_more_toward_the_cut_and_mix_across_it() {
    let dir = workspace("transition-montage-blur");
    montage_pictures(&dir);
    let at_rest = detail(&lumas(&montage(&dir, "checks", "", ""), 53), 0..320, 0..180);
    for kind in MONTAGES {
        let timeline = montage(&dir, "checks", &with(kind), "");
        let details: Vec<f64> = (54..60)
            .map(|frame| detail(&lumas(&timeline, frame), 0..320, 0..180))
            .collect();
        // Nearly still on the first frame; less and less sharp after.
        assert!(
            details[0] > 0.8 * at_rest,
            "{kind}: {details:?} from {at_rest}"
        );
        // (The last sees a little of the other picture, after the cut.)
        for pair in details[..5].windows(2) {
            assert!(pair[1] < pair[0], "{kind}: {details:?}");
        }
        assert!(details[5] < 0.4 * at_rest, "{kind}: {details:?}");
    }
    // A zoom blurs along lines through the middle: the middle stays sharper.
    let zoom = lumas(&montage(&dir, "checks", &with(r#""kind": "zoom""#), ""), 57);
    let (middle, edge) = (
        detail(&zoom, 130..190, 60..120),
        detail(&zoom, 0..320, 0..30),
    );
    assert!(middle > 1.4 * edge, "{middle} {edge}");

    // Flat pictures show how much of each the exposure sees: a frame and a
    // half of shutter around frame 59 reaches a sixth past the cut.
    let flat = |kind: &str| {
        load_with_assets(
            &dir,
            "",
            &format!(
                r##"{{"id": "v", "kind": "video", "clips": [
                    {{"id": "a", "shape": {{"size": [1, 1], "color": "#ff0000"}}, "start": 0, "duration": 2}},
                    {{"id": "b", "shape": {{"size": [1, 1], "color": "#0000ff"}}, "start": 2, "duration": 2,
                      "transition": {{{kind}, "duration": 0.4}}}}]}}"##
            ),
        )
    };
    for kind in [
        r#""kind": "whip""#,
        r#""kind": "zoom""#,
        r#""kind": "spin""#,
    ] {
        let timeline = flat(kind);
        assert_colour(&timeline, 54, (160, 90), RED);
        assert_colour(&timeline, 59, (20, 20), [213, 0, 43]);
        assert_colour(&timeline, 60, (300, 170), [43, 0, 213]);
        assert_colour(&timeline, 65, (160, 90), BLUE);
    }
    // Without a shutter, a hard cut in the middle.
    let sharp = flat(r#""kind": "whip", "shutter": 0"#);
    assert_colour(&sharp, 59, (160, 90), RED);
    assert_colour(&sharp, 60, (160, 90), BLUE);
    let text = describe::at(&sharp, 59);
    assert!(text.contains("a -> b  whip"), "{text}");
}

#[test]
fn montage_transitions_ignore_the_projects_motion_blur_and_work_on_adjustment_clips() {
    let dir = workspace("transition-montage-motion-blur");
    montage_pictures(&dir);
    // The transition blurs its own move; motion blur blurs what the clips
    // do themselves, and these stand still.
    for kind in [r#""kind": "whip""#, r#""kind": "spin""#] {
        let plain = montage(&dir, "checks", &with(kind), "");
        let blurred = montage(
            &dir,
            "checks",
            &with(kind),
            r#", "motion_blur": {"shutter": 1}"#,
        );
        for frame in 53..67 {
            assert!(
                stills::frame(&plain, frame, None).unwrap().pixels
                    == stills::frame(&blurred, frame, None).unwrap().pixels,
                "{kind}: frame {frame}"
            );
        }
    }
    // Two adjustment clips: the whip moves the picture beneath as each
    // changes it.
    let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#ff00ff"},
        "assets": {"a": {"path": "checks.png"}},
        "tracks": [{"id": "under", "kind": "video", "clips": [{"id": "p", "asset": "a", "start": 0, "duration": 4}]},
            {"id": "v", "kind": "video", "clips": [
                {"id": "x", "adjustment": {}, "start": 0, "duration": 2, "grade": {"brightness": 0.1}},
                {"id": "y", "adjustment": {}, "start": 2, "duration": 2, "transition": {"kind": "whip", "duration": 0.4}}]}]}"##;
    std::fs::write(dir.join("adjust.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("adjust.json")).unwrap();
    let still = detail(&lumas(&timeline, 53), 0..320, 0..180);
    let moving = detail(&lumas(&timeline, 59), 0..320, 0..180);
    assert!(moving < 0.5 * still, "{still} {moving}");
}

#[test]
fn montage_transitions_in_a_composition_move_what_it_covers_too() {
    let dir = workspace("transition-montage-nested");
    montage_pictures(&dir);
    let top = montage(&dir, "checks", &with(r#""kind": "spin""#), "");
    let nested = |clip: &str| {
        let json = format!(
            r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#ff00ff"}},
                "assets": {{"a": {{"path": "checks.png"}}, "b": {{"path": "b.png"}}}},
                "compositions": {{"cut": {{"tracks": [{{"id": "v", "kind": "video", "clips": [
                    {{"id": "c1", "asset": "a", "start": 0, "duration": 2}},
                    {{"id": "c2", "asset": "b", "start": 2, "duration": 2, "transition": {{"kind": "spin", "duration": 0.4}}}}]}}]}}}},
                "tracks": [{{"id": "under", "kind": "video", "clips": [
                    {{"id": "g", "shape": {{"size": [1, 1], "color": "#00ff00"}}, "start": 0, "duration": 4}}]}},
                    {{"id": "top", "kind": "video", "clips": [{{"id": "n", "composition": "cut", "start": 0, "duration": 4{clip}}}]}}]}}"##
        );
        std::fs::write(dir.join("nested.json"), json).unwrap();
        dukcut_engine::load(&dir.join("nested.json")).unwrap()
    };
    // Shown as it is, the same as on the timeline itself.
    let untouched = nested("");
    for frame in [55, 59, 62] {
        assert!(
            stills::frame(&untouched, frame, None).unwrap().pixels
                == stills::frame(&top, frame, None).unwrap().pixels,
            "frame {frame}"
        );
    }
    // Drawn apart at half opacity: the spun pictures still cover all of it,
    // corners included, so half of the green beneath shows everywhere.
    let half = nested(r#", "opacity": 0.5"#);
    for frame in [57, 59, 62] {
        let (mixed, alone) = (
            stills::frame(&half, frame, None).unwrap(),
            stills::frame(&top, frame, None).unwrap(),
        );
        for (x, y) in [(2, 2), (317, 177), (160, 90), (300, 20)] {
            let (found, own) = (mixed.pixel(x, y), alone.pixel(x, y));
            let expected = [
                own[0] as i32 / 2,
                (own[1] as i32 + 255) / 2,
                own[2] as i32 / 2,
            ];
            assert!(
                found
                    .iter()
                    .zip(expected)
                    .all(|(&f, e)| (f as i32 - e).abs() <= 6),
                "frame {frame} at ({x}, {y}): {found:?}, expected {expected:?}"
            );
        }
    }
}

#[test]
fn montage_transitions_render_the_same_in_ranges_and_pieces_and_from_the_cache() {
    let dir = workspace("transition-montage-pieces");
    montage_pictures(&dir);
    let cache = dir.join("cache");
    let render = |timeline: &Timeline, name: &str, frames: Option<std::ops::Range<i64>>| {
        let options = RenderOptions {
            encode: options(),
            frames,
            cache: Some(cache.clone()),
            workers: Some(3),
            ..Default::default()
        };
        let output = dir.join(name);
        let stats = dukcut_engine::render(timeline, &output, &options).unwrap();
        (stats, output)
    };
    let lumas_of = |path: &Path, count: i64| -> Vec<Vec<u8>> {
        let mut reader = VideoReader::open(path).unwrap();
        (0..count)
            .map(|frame| {
                let picture = reader
                    .frame_at(dukcut_core::FrameRate::new(30, 1).frame_time(frame))
                    .unwrap();
                (0..180)
                    .flat_map(|y| picture.data(0)[y * picture.stride(0)..][..320].to_vec())
                    .collect()
            })
            .collect()
    };
    let whip = montage(&dir, "checks", &with(r#""kind": "whip""#), "");
    let (first, full) = render(&whip, "full.mp4", None);
    assert_eq!(first.cached, 0);
    let full = lumas_of(&full, 120);
    let (second, _) = render(&whip, "again.mp4", None);
    assert_eq!(second.cached, whip.frames, "all from the cache");
    let (_, part) = render(&whip, "part.mp4", Some(57..63));
    let part = lumas_of(&part, 6);
    for (n, frame) in part.iter().enumerate() {
        let most = frame
            .iter()
            .zip(&full[57 + n])
            .map(|(a, b)| (*a as i32 - *b as i32).abs())
            .max()
            .unwrap();
        assert!(most <= 3, "range frame {n} differs by {most}");
    }
    // Another shutter changes the pieces in the transition, not the others.
    let other = montage(&dir, "checks", &with(r#""kind": "whip", "shutter": 1"#), "");
    let (third, _) = render(&other, "other.mp4", None);
    assert!(
        third.cached > 0 && third.cached <= whip.frames - 12,
        "{}",
        third.cached
    );
}

#[test]
fn montage_transitions_cross_the_sound_over() {
    let dir = workspace("transition-montage-sound");
    tone(&dir.join("low.wav"), 10.0, 600.0, |_| 0.5);
    tone(&dir.join("high.wav"), 10.0, 1500.0, |_| 0.5);
    let crossed = pull(
        &sound(
            &dir,
            r#"{"id": "x", "asset": "low", "start": 0, "duration": 2},
               {"id": "y", "asset": "high", "start": 2, "in": 1, "duration": 2, "transition": {"kind": "spin", "duration": 1}}"#,
        ),
        0,
    );
    let middle = |hz| component(&crossed, 0, hz, 1.95, 2.05) / 0.5;
    assert!((middle(600.0) - 0.707).abs() < 0.02, "{}", middle(600.0));
    assert!((middle(1500.0) - 0.707).abs() < 0.02, "{}", middle(1500.0));
}
