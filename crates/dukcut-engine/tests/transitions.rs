//! Transitions between neighbouring clips: what each kind looks like as it
//! goes, how the sound crosses over, and that pieces, workers and ranges
//! render them the same.

mod common;

use std::f64::consts::PI;
use std::path::Path;

use common::{RATE, make_clip, options, workspace};
use dukcut_core::{Timeline, describe};
use dukcut_engine::RenderOptions;
use dukcut_engine::mix::Master;
use dukcut_engine::stills;
use dukcut_media::{EncodeOptions, VideoReader};

fn load(dir: &Path, assets: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "assets": {{{assets}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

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
    load(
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
fn each_clip_keeps_its_own_look_and_animation_in_a_transition() {
    let dir = workspace("transition-look");
    // The incoming clip is half transparent, and its opacity animation
    // starts at its own start: before it, the first key's value holds.
    let timeline = load(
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
    let timeline = load(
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
        load(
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

/// A 16-bit stereo WAV file of a sine at `hz` with amplitude 0.5.
fn tone(path: &Path, seconds: f64, hz: f64) {
    let count = (seconds * RATE as f64) as u32;
    let data = count * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for n in 0..count {
        let t = n as f64 / RATE as f64;
        let value = (0.5 * (2.0 * PI * hz * t).sin() * 32767.0).round() as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn pull(timeline: &Timeline, from: i64) -> Vec<f32> {
    let total = timeline.fps.frame_time(timeline.frames).sample_index(RATE);
    Master::new(timeline)
        .unwrap()
        .samples(from..total)
        .unwrap()
        .to_vec()
}

/// Amplitude of the `hz` component of the left channel over `from..to` seconds.
fn component(samples: &[f32], hz: f64, from: f64, to: f64) -> f64 {
    let range = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
    let (mut re, mut im) = (0.0, 0.0);
    for n in range.clone() {
        let phase = 2.0 * PI * hz * n as f64 / RATE as f64;
        re += samples[2 * n] as f64 * phase.cos();
        im += samples[2 * n] as f64 * phase.sin();
    }
    2.0 * (re * re + im * im).sqrt() / range.len() as f64
}

fn sound(dir: &Path, clips: &str) -> Timeline {
    load(
        dir,
        r#""low": {"path": "low.wav"}, "high": {"path": "high.wav"}"#,
        &format!(r#"{{"id": "m", "kind": "audio", "clips": [{clips}]}}"#),
    )
}

#[test]
fn sound_crosses_over_without_a_dip_or_a_bump() {
    let dir = workspace("transition-sound");
    tone(&dir.join("low.wav"), 10.0, 600.0);
    tone(&dir.join("high.wav"), 10.0, 1500.0);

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
    let middle = |hz| component(&crossed, hz, 1.95, 2.05) / 0.5;
    assert!((middle(600.0) - 0.707).abs() < 0.02, "{}", middle(600.0));
    assert!((middle(1500.0) - 0.707).abs() < 0.02, "{}", middle(1500.0));
    assert!(component(&crossed, 600.0, 2.5, 3.5) < 0.005);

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
    assert!((component(&dipped, 600.0, 0.2, 1.2) - 0.25).abs() < 0.01);
    assert!((component(&dipped, 600.0, 1.6, 1.7) - 0.25 * 0.75).abs() < 0.02);
}

#[test]
fn a_silent_neighbour_lets_the_other_fade_and_a_restart_mid_way_matches() {
    let dir = workspace("transition-silent");
    tone(&dir.join("low.wav"), 10.0, 600.0);
    tone(&dir.join("high.wav"), 10.0, 1500.0);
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
    let x = |from| component(&whole, 600.0, from, from + 0.1) / 0.5;
    assert!((x(1.0) - 1.0).abs() < 0.02);
    assert!((x(1.95) - 0.707).abs() < 0.03, "{}", x(1.95));
    assert!(
        component(&whole, 1500.0, 1.5, 2.5) < 0.005,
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
