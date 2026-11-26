//! Clips with `frames: blend`: the pictures between source frames in slow
//! motion, the averages of fast motion and of frame-rate conversion, and
//! that they are the same wherever a render or a piece starts.

mod common;

use std::path::Path;

use common::{options, workspace};
use dukcut_core::{FrameRate, Playing, Time, Timeline};
use dukcut_engine::RenderOptions;
use dukcut_media::testing::{Tags, Video, write_video};
use dukcut_media::{VideoReader, Writer};

/// Luma of source frame `n` of a source made by [`make_frames`]: up to
/// frame 29 with the default step.
fn level(n: f64, step: f64) -> f64 {
    16.0 + step * n
}

/// A 320×180 silent clip at `fps` whose frame `n` is flat gray at
/// `level(n, step)`, with a keyframe every `interval` frames.
fn make_frames(path: &Path, fps: FrameRate, frames: u32, step: f64, interval: u32) {
    let options = dukcut_engine::EncodeOptions {
        keyframe_interval: Some(interval),
        ..options()
    };
    let mut writer = Writer::create(path, 320, 180, fps, None, &options).unwrap();
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                y.fill(level(n as f64, step).round() as u8);
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

fn load(dir: &Path, fps: &str, assets: &str, tracks: &str) -> Timeline {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": {fps}}},
            "assets": {{{assets}}}, "tracks": [{tracks}]}}"#
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn render_with(
    timeline: &Timeline,
    output: &Path,
    options: &RenderOptions,
) -> (dukcut_engine::RenderStats, Vec<i32>) {
    let stats = dukcut_engine::render(timeline, output, options).unwrap();
    let count = options
        .frames
        .as_ref()
        .map_or(timeline.frames, |frames| frames.end - frames.start);
    let mut reader = VideoReader::open(output).unwrap();
    let lumas = (0..count)
        .map(|frame| {
            let picture = reader.frame_at(timeline.fps.frame_time(frame)).unwrap();
            picture.data(0)[90 * picture.stride(0) + 160] as i32
        })
        .collect();
    (stats, lumas)
}

/// Renders the whole timeline and returns the luma at the center of each
/// output frame.
fn render(timeline: &Timeline, output: &Path) -> Vec<i32> {
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    render_with(timeline, output, &options).1
}

/// Where in the source, in source frames of `period`, output frame `frame`
/// of clip `clip` on the first track begins.
fn position(timeline: &Timeline, clip: usize, frame: i64, period: Time) -> f64 {
    let clip = &timeline.tracks[0].clips[clip];
    clip.source_time(frame, timeline.fps).0 as f64 / period.0 as f64
}

#[track_caller]
fn assert_levels(found: &[i32], expected: &[f64], tolerance: f64, what: &str) {
    assert_eq!(found.len(), expected.len(), "{what}");
    let rounded: Vec<i32> = expected.iter().map(|v| v.round() as i32).collect();
    for (frame, (&luma, &want)) in found.iter().zip(expected).enumerate() {
        assert!(
            (luma as f64 - want.round()).abs() <= tolerance,
            "{what}: frame {frame} has luma {luma}, expected {want:.2}\nfound    {found:?}\nexpected {rounded:?}",
        );
    }
}

#[test]
fn slow_motion_mixes_the_two_frames_around_each_moment() {
    let dir = workspace("blend-slow");
    let fps = FrameRate::new(30, 1);
    make_frames(&dir.join("a.mp4"), fps, 30, 8.0, 30);
    let frame = fps.frame_time(1);
    let tracks = |frames: &str| {
        format!(
            r#"{{"id": "v", "kind": "video", "clips": [
                {{"id": "half", "asset": "a", "start": 0, "in": {in2}, "duration": {d20}, "speed": 0.5{frames}}},
                {{"id": "quarter", "asset": "a", "start": {d20}, "in": {in2}, "duration": {d40}, "speed": 0.25{frames}}}]}}"#,
            in2 = fps.frame_time(2).as_secs_f64(),
            d20 = fps.frame_time(20).as_secs_f64(),
            d40 = fps.frame_time(40).as_secs_f64(),
        )
    };
    let assets = r#""a": {"path": "a.mp4"}"#;
    let blended = load(&dir, "30", assets, &tracks(r#", "frames": "blend""#));
    assert_eq!(blended.frames, 60);
    let shown = render(&blended, &dir.join("blend.mp4"));
    // Output frame n shows source frame 2 + n × speed, between two frames
    // a mix of both by how close each one is.
    let positions: Vec<f64> = (0..60)
        .map(|n| match n {
            0..20 => 2.0 + n as f64 * 0.5,
            _ => 2.0 + (n - 20) as f64 * 0.25,
        })
        .collect();
    for (n, &at) in positions.iter().enumerate() {
        let clip = if n < 20 { 0 } else { 1 };
        assert!((position(&blended, clip, n as i64, frame) - at).abs() < 1e-6);
    }
    let expected: Vec<f64> = positions.iter().map(|&p| level(p, 8.0)).collect();
    assert_levels(&shown, &expected, 1.0, "blend");

    // Nearest repeats frames: every in-between picture differs from it by
    // at least a quarter of a step, and the others are the same frames.
    let nearest = load(&dir, "30", assets, &tracks(""));
    let repeated = render(&nearest, &dir.join("nearest.mp4"));
    let floors: Vec<f64> = positions.iter().map(|&p| level(p.floor(), 8.0)).collect();
    assert_levels(&repeated, &floors, 1.0, "nearest");
    for (n, &p) in positions.iter().enumerate() {
        match p.fract() == 0.0 {
            true => assert!((shown[n] - repeated[n]).abs() <= 1, "frame {n}"),
            false => assert!((shown[n] - repeated[n]).abs() >= 2, "frame {n}"),
        }
    }
}

#[test]
fn at_speed_1_on_a_source_of_the_same_rate_blending_changes_nothing() {
    let dir = workspace("blend-same");
    let fps = FrameRate::new(30, 1);
    // One group of pictures every second, so whole ones can be copied.
    make_frames(&dir.join("a.mp4"), fps, 90, 2.0, 30);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let tracks = |frames: &str, start: f64| {
        format!(
            r#"{{"id": "v", "kind": "video", "clips": [
                {{"id": "c", "asset": "a", "start": 0, "in": {start}, "duration": 2{frames}}}]}}"#
        )
    };
    let render_all = |timeline: &Timeline, name: &str, reencode_all: bool| {
        let options = RenderOptions {
            encode: options(),
            reencode_all,
            ..Default::default()
        };
        let output = dir.join(name);
        let stats = dukcut_engine::render(timeline, &output, &options).unwrap();
        let mut reader = VideoReader::open(&output).unwrap();
        let planes: Vec<Vec<u8>> = (0..timeline.frames)
            .flat_map(|frame| {
                let picture = reader.frame_at(fps.frame_time(frame)).unwrap();
                (0..3).map(|p| picture.data(p).to_vec()).collect::<Vec<_>>()
            })
            .collect();
        (stats.copied, planes, std::fs::read(&output).unwrap())
    };
    for start in [0.0, fps.frame_time(7).as_secs_f64()] {
        let nearest = load(&dir, "30", assets, &tracks("", start));
        let blended = load(&dir, "30", assets, &tracks(r#", "frames": "blend""#, start));
        // Encoded, the same pictures make the same file.
        let (_, near_planes, near_bytes) = render_all(&nearest, "near.mp4", true);
        let (_, blend_planes, blend_bytes) = render_all(&blended, "blend.mp4", true);
        assert!(near_planes == blend_planes, "in {start}: same pictures");
        assert!(near_bytes == blend_bytes, "in {start}: same file");
        // Copied where the source's frames are shown as they are.
        let (near_copied, near_planes, _) = render_all(&nearest, "near.mp4", false);
        let (blend_copied, blend_planes, _) = render_all(&blended, "blend.mp4", false);
        assert!(near_copied > 0, "in {start}");
        assert_eq!(blend_copied, near_copied, "in {start}");
        assert!(
            near_planes == blend_planes,
            "in {start}: same pictures copied"
        );
    }

    // Half a frame into the source, every picture is a mix of two frames,
    // and none is copied; nearest shows the source's own and copies them.
    make_frames(&dir.join("b.mp4"), fps, 40, 6.0, 10);
    let assets = r#""a": {"path": "b.mp4"}"#;
    let half = fps.frame_time(7).as_secs_f64() + fps.frame_time(1).as_secs_f64() / 2.0;
    let tracks = |frames: &str| {
        format!(
            r#"{{"id": "v", "kind": "video", "clips": [
                {{"id": "c", "asset": "a", "start": 0, "in": {half}, "duration": 1{frames}}}]}}"#
        )
    };
    let nearest = load(&dir, "30", assets, &tracks(""));
    let blended = load(&dir, "30", assets, &tracks(r#", "frames": "blend""#));
    assert!(render_all(&nearest, "near.mp4", false).0 > 0);
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let (stats, shown) = render_with(&blended, &dir.join("blend.mp4"), &options);
    assert_eq!(stats.copied, 0);
    let expected: Vec<f64> = (0..30).map(|n| level(7.5 + n as f64, 6.0)).collect();
    assert_levels(&shown, &expected, 1.0, "half a frame in");
}

#[test]
fn frame_rates_are_converted_by_mixing_and_fast_motion_averages() {
    let dir = workspace("blend-rates");
    make_frames(&dir.join("a24.mp4"), FrameRate::new(24, 1), 40, 5.0, 24);
    make_frames(&dir.join("a60.mp4"), FrameRate::new(60, 1), 40, 5.0, 60);
    make_frames(&dir.join("a30.mp4"), FrameRate::new(30, 1), 40, 5.0, 30);
    let timeline = load(
        &dir,
        "30",
        r#""a24": {"path": "a24.mp4"}, "a60": {"path": "a60.mp4"}, "a30": {"path": "a30.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "film", "asset": "a24", "start": 0, "duration": 1, "frames": "blend"},
            {"id": "sixty", "asset": "a60", "start": 1, "duration": 0.5, "frames": "blend"},
            {"id": "double", "asset": "a30", "start": 1.5, "duration": 0.5, "speed": 2, "frames": "blend"},
            {"id": "triple", "asset": "a30", "start": 2, "duration": 0.3, "speed": 3, "frames": "blend"},
            {"id": "faster", "asset": "a30", "start": 2.3, "duration": 0.2, "speed": 1.4, "frames": "blend"}]}"#,
    );
    assert_eq!(timeline.frames, 75);
    let shown = render(&timeline, &dir.join("out.mp4"));
    let expected: Vec<f64> = (0..75)
        .map(|n| match n {
            // 24 fps on 30: output frame n is at 0.8 n source frames.
            0..30 => level(0.8 * n as f64, 5.0),
            // 60 on 30: two frames each, averaged.
            30..45 => level(2.0 * (n - 30) as f64 + 0.5, 5.0),
            // Twice as fast: the same.
            45..60 => level(2.0 * (n - 45) as f64 + 0.5, 5.0),
            // Three times: the mean of three.
            60..69 => level(3.0 * (n - 60) as f64 + 1.0, 5.0),
            // 1.4 frames per frame rounds to one: a mix around the moment.
            _ => level(1.4 * (n - 69) as f64, 5.0),
        })
        .collect();
    assert_levels(&shown, &expected, 1.0, "rates");
}

#[test]
fn a_ramp_and_a_reversed_clip_blend_at_whatever_moment_they_reach() {
    let dir = workspace("blend-ramp");
    let fps = FrameRate::new(30, 1);
    make_frames(&dir.join("a.mp4"), fps, 40, 5.0, 10);
    let timeline = load(
        &dir,
        "30",
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "ramp", "asset": "a", "start": 0, "in": 0.1, "duration": 1, "frames": "blend",
             "speed": [{"t": 0, "v": 0.25}, {"t": 1, "v": 1}]},
            {"id": "back", "asset": "a", "start": 1, "in": 0.2, "duration": 1, "speed": -0.25, "frames": "blend"},
            {"id": "rewind", "asset": "a", "start": 2, "in": 0.1, "duration": 0.5, "speed": -2, "frames": "blend"}]}"#,
    );
    assert_eq!(timeline.frames, 75);
    let shown = render(&timeline, &dir.join("out.mp4"));
    let frame = fps.frame_time(1);
    let expected: Vec<f64> = (0..75)
        .map(|n| match n {
            0..30 => level(position(&timeline, 0, n, frame), 5.0),
            30..60 => level(position(&timeline, 1, n, frame), 5.0),
            // Backwards twice as fast: the frame shown and the one above it.
            _ => level(position(&timeline, 2, n, frame) + 0.5, 5.0),
        })
        .collect();
    // The ramp reaches moments between frames; the reversed clip plays
    // quarter frames down from 0.2 + 0.25 s.
    let fractions = |range: std::ops::Range<i64>, clip: usize| {
        range
            .map(|n| position(&timeline, clip, n, frame).fract())
            .filter(|fract| *fract > 0.1 && *fract < 0.9)
            .count()
    };
    assert!(fractions(0..30, 0) > 10 && fractions(30..60, 1) >= 20);
    assert!((position(&timeline, 1, 30, frame) - (6.0 + 7.5 - 0.25)).abs() < 1e-6);
    assert!((position(&timeline, 1, 59, frame) - 6.0).abs() < 1e-6);
    assert_levels(&shown, &expected, 1.0, "ramp and reversed");
}

#[test]
fn a_blended_clip_is_the_same_in_every_piece_in_any_range_and_from_the_cache() {
    let dir = workspace("blend-pieces");
    let fps = FrameRate::new(30, 1);
    make_frames(&dir.join("a.mp4"), fps, 45, 5.0, 12);
    let assets = r#""a": {"path": "a.mp4"}"#;
    // 5 s at 0.25 and backwards, over pieces of 2 s.
    let tracks = |frames: &str| {
        format!(
            r#"{{"id": "v", "kind": "video", "clips": [
                {{"id": "slow", "asset": "a", "start": 0, "in": 0.05, "duration": 3, "speed": 0.25{frames}}},
                {{"id": "back", "asset": "a", "start": 3, "in": 0.1, "duration": 2, "speed": -0.5{frames}}}]}}"#
        )
    };
    let timeline = load(&dir, "30", assets, &tracks(r#", "frames": "blend""#));
    let frame = fps.frame_time(1);
    let expected: Vec<f64> = (0..150)
        .map(|n| level(position(&timeline, (n >= 90) as usize, n, frame), 5.0))
        .collect();
    let cache = dir.join("cache");
    let options = |frames: Option<std::ops::Range<i64>>| RenderOptions {
        encode: options(),
        frames,
        cache: Some(cache.clone()),
        ..Default::default()
    };
    let (first, full) = render_with(&timeline, &dir.join("full.mp4"), &options(None));
    assert_eq!(first.cached, 0);
    // Seamless across the edges of pieces, at 60 and 120.
    assert_levels(&full, &expected, 1.0, "full");
    let (second, again) = render_with(&timeline, &dir.join("again.mp4"), &options(None));
    assert_eq!(second.cached, 150, "a second render is all from the cache");
    assert_eq!(again, full);
    for range in [7..23, 59..61, 95..140] {
        let (_, part) = render_with(
            &timeline,
            &dir.join("part.mp4"),
            &RenderOptions {
                cache: None,
                ..options(Some(range.clone()))
            },
        );
        assert_levels(
            &part,
            &expected[range.start as usize..range.end as usize],
            1.0,
            &format!("range {range:?}"),
        );
        for (n, luma) in part.iter().enumerate() {
            let at = range.start as usize + n;
            assert!((luma - full[at]).abs() <= 1, "range {range:?}: frame {at}");
        }
    }
    // The same clips without blending are other pieces.
    let nearest = load(&dir, "30", assets, &tracks(""));
    let (stats, _) = render_with(&nearest, &dir.join("nearest.mp4"), &options(None));
    assert_eq!(stats.cached, 0, "nearest and blend have their own pieces");
}

#[test]
fn transparency_is_blended_with_the_colors_it_covers() {
    let dir = workspace("blend-alpha");
    let path = dir.join("logo.mkv");
    let video = Video {
        encoder: "ffv1",
        format: "yuva420p",
        width: 320,
        height: 180,
        frames: 20,
        gop: 1,
        tags: Tags::default(),
    };
    // Even frames are seen, odd ones are white but clear.
    let luma = |n: u32| if n.is_multiple_of(2) { 40 + 8 * n } else { 235 };
    let opacity = |n: u32| if n.is_multiple_of(2) { 200 } else { 0 };
    let written = write_video(&path, &video, |n, frame| {
        for (plane, value) in [(0, luma(n)), (1, 128), (2, 128), (3, opacity(n))] {
            let stride = frame.stride(plane);
            let height = if plane == 1 || plane == 2 { 90 } else { 180 };
            let data = frame.data_mut(plane);
            for row in 0..height {
                data[row * stride..][..stride].fill(value as u8);
            }
        }
    })
    .unwrap();
    if !written {
        eprintln!("skipped: this FFmpeg cannot encode FFV1");
        return;
    }
    let tracks = |frames: &str| {
        format!(
            r#"{{"id": "v", "kind": "video", "clips": [
                {{"id": "logo", "asset": "logo", "start": 0, "duration": 1, "speed": 0.5{frames}}}]}}"#
        )
    };
    let assets = r#""logo": {"path": "logo.mkv"}"#;
    let blended = load(&dir, "30", assets, &tracks(r#", "frames": "blend""#));
    let shown = render(&blended, &dir.join("blend.mp4"));
    // Over black (16), frame n alone shows 16 + a(n) (y(n) - 16) / 255;
    // mixed, colors are weighted by their opacity, so a mix of two is the
    // mix of how each looks.
    let alone = |n: u32| 16.0 + opacity(n) as f64 * (luma(n) as f64 - 16.0) / 255.0;
    let expected: Vec<f64> = (0..30)
        .map(|n| {
            let k = n / 2;
            match n % 2 {
                0 => alone(k),
                _ => (alone(k) + alone(k + 1)) / 2.0,
            }
        })
        .collect();
    assert_levels(&shown, &expected, 2.0, "alpha");
    // Mixed as they are, the clear white would show through by half.
    let straight = |k: u32| {
        let (luma, alpha) = (
            (luma(k) + luma(k + 1)) as f64 / 2.0,
            (opacity(k) + opacity(k + 1)) as f64 / 2.0,
        );
        16.0 + alpha * (luma - 16.0) / 255.0
    };
    assert!(straight(0) - expected[1] > 30.0);
}

#[test]
fn each_clip_of_a_transition_blends_its_own_frames() {
    let dir = workspace("blend-transition");
    let fps = FrameRate::new(30, 1);
    make_frames(&dir.join("up.mp4"), fps, 40, 5.0, 30);
    let timeline = load(
        &dir,
        "30",
        r#""up": {"path": "up.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "a", "asset": "up", "start": 0, "in": 0.3, "duration": 1, "speed": 0.25, "frames": "blend"},
            {"id": "b", "asset": "up", "start": 1, "in": 0.1, "duration": 1, "speed": -0.5, "frames": "blend",
             "transition": {"kind": "dissolve", "duration": 0.6}}]}"#,
    );
    let shown = render(&timeline, &dir.join("out.mp4"));
    let frame = fps.frame_time(1);
    let level_of = |clip: &dukcut_core::Clip, n: i64| {
        level(clip.source_time(n, fps).0 as f64 / frame.0 as f64, 5.0)
    };
    let mut mixed = 0;
    let expected: Vec<f64> = (0..timeline.frames)
        .map(|n| match timeline.tracks[0].playing(n).unwrap() {
            Playing::Clip(_, clip) => level_of(clip, n),
            Playing::Transition {
                from,
                to,
                entering,
                step,
            } => {
                mixed += 1;
                let progress = entering.progress(step);
                let (a, b) = (level_of(from.1, n), level_of(to.1, n));
                a + (b - a) * progress
            }
        })
        .collect();
    assert_eq!(mixed, 18);
    assert_levels(&shown, &expected, 1.0, "transition");
}

#[test]
fn clips_inside_a_composition_blend_their_frames() {
    let dir = workspace("blend-composition");
    let fps = FrameRate::new(30, 1);
    make_frames(&dir.join("a.mp4"), fps, 30, 8.0, 30);
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
            "assets": {{"a": {{"path": "a.mp4"}}}},
            "compositions": {{"slow": {{"tracks": [{{"id": "inner", "kind": "video", "clips": [
                {{"id": "x", "asset": "a", "start": 0, "in": {in2}, "duration": 1, "speed": 0.25, "frames": "blend"}}]}}]}}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
                {{"id": "plain", "composition": "slow", "start": 0, "duration": 0.5}},
                {{"id": "graded", "composition": "slow", "start": 0.5, "in": 0.5, "duration": 0.5, "opacity": 0.999}}]}}]}}"#,
        in2 = fps.frame_time(2).as_secs_f64(),
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();
    let shown = render(&timeline, &dir.join("out.mp4"));
    // Drawn straight onto the canvas, or apart and then placed.
    let expected: Vec<f64> = (0..30).map(|n| level(2.0 + n as f64 * 0.25, 8.0)).collect();
    assert_levels(&shown, &expected, 1.0, "composition");
}
