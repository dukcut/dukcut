//! Clips played backwards: which source frame lands on each output frame,
//! wherever a render starts, and how their sound is reversed.

mod common;

use std::path::Path;

use common::{RATE, options, workspace};
use dukcut_core::edit::{Op, apply};
use dukcut_core::{FrameRate, Project, Timeline};
use dukcut_engine::RenderOptions;
use dukcut_engine::mix::Master;
use dukcut_media::{EncodeOptions, VideoReader, Writer};

/// Luma and chroma that mark source frame `n`: up to 1500 frames.
fn marks(n: i64) -> (u8, u8) {
    ((20 + 3 * (n % 70)) as u8, (40 + 8 * (n / 70)) as u8)
}

/// A 320×180 silent clip of `frames` frames marked by [`marks`], with a
/// keyframe at least every `interval` frames.
fn make_marked(path: &Path, fps: FrameRate, frames: i64, interval: u32) {
    let options = EncodeOptions {
        keyframe_interval: Some(interval),
        ..options()
    };
    let mut writer = Writer::create(path, 320, 180, fps, None, &options).unwrap();
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                let (luma, chroma) = marks(n);
                y.fill(luma);
                u.fill(chroma);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// The source frame a picture shows at `x`, `y` (luma pixels); -1 for the
/// black background.
fn identify(picture: &dukcut_media::VideoFrame, x: usize, y: usize) -> i64 {
    let luma = picture.data(0)[y * picture.stride(0) + x] as f64;
    let chroma = picture.data(1)[y / 2 * picture.stride(1) + x / 2] as f64;
    if (luma - 16.0).abs() <= 1.0 && (chroma - 128.0).abs() <= 1.0 {
        return -1;
    }
    let n = ((chroma - 40.0) / 8.0).round() as i64 * 70 + ((luma - 20.0) / 3.0).round() as i64;
    let (want_luma, want_chroma) = marks(n);
    assert!(
        (luma - want_luma as f64).abs() <= 1.0 && (chroma - want_chroma as f64).abs() <= 1.0,
        "luma {luma}, chroma {chroma} is no source frame"
    );
    n
}

fn project(fps: &str, assets: &str, tracks: &str) -> Project {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": {fps}}},
            "assets": {{{assets}}}, "tracks": [{tracks}]}}"#
    );
    Project::parse(&json).unwrap()
}

fn load_project(dir: &Path, project: &Project) -> Timeline {
    let path = dir.join("project.json");
    std::fs::write(&path, serde_json::to_string(project).unwrap()).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn load(dir: &Path, fps: &str, assets: &str, tracks: &str) -> Timeline {
    load_project(dir, &project(fps, assets, tracks))
}

/// Renders `frames` of the timeline (all of it when `None`) and returns
/// the source frame each output frame shows at `x`.
fn render_frames(
    timeline: &Timeline,
    output: &Path,
    frames: Option<std::ops::Range<i64>>,
    x: usize,
) -> Vec<i64> {
    let options = RenderOptions {
        encode: options(),
        frames: frames.clone(),
        ..Default::default()
    };
    dukcut_engine::render(timeline, output, &options).unwrap();
    let count = frames.map_or(timeline.frames, |frames| frames.end - frames.start);
    let mut reader = VideoReader::open(output).unwrap();
    (0..count)
        .map(|frame| {
            identify(
                reader.frame_at(timeline.fps.frame_time(frame)).unwrap(),
                x,
                90,
            )
        })
        .collect()
}

fn shown_frames(timeline: &Timeline, output: &Path) -> Vec<i64> {
    render_frames(timeline, output, None, 160)
}

#[test]
fn reversed_clips_show_the_frames_of_the_forward_clip_in_reverse_order() {
    for (name, fps) in [
        ("30", FrameRate::new(30, 1)),
        ("ntsc", FrameRate::new(30000, 1001)),
    ] {
        let dir = workspace(&format!("reverse-frames-{name}"));
        make_marked(&dir.join("a.mp4"), fps, 80, 30);
        let rate = format!("\"{}/{}\"", fps.num, fps.den);
        let t = |n: i64| fps.frame_time(n).as_secs_f64();
        let timeline = load(
            &dir,
            &rate,
            r#""a": {"path": "a.mp4"}"#,
            &format!(
                r#"{{"id": "v", "kind": "video", "clips": [
                    {{"id": "back", "asset": "a", "start": 0, "in": {in2}, "duration": {d20}, "speed": -1}},
                    {{"id": "fast", "asset": "a", "start": {s1}, "in": {in2}, "duration": {d10}, "speed": -2}},
                    {{"id": "slow", "asset": "a", "start": {s2}, "in": {in2}, "duration": {d10}, "speed": -0.5}},
                    {{"id": "late", "asset": "a", "start": {s3}, "in": {in40}, "duration": {d15}, "speed": -1}},
                    {{"id": "odd", "asset": "a", "start": {s4}, "in": {in2}, "duration": {d20}, "speed": -1.5}}]}}"#,
                in2 = t(2),
                in40 = t(40),
                d10 = t(10),
                d15 = t(15),
                d20 = t(20),
                s1 = t(20),
                s2 = t(30),
                s3 = t(40),
                s4 = t(55),
            ),
        );
        assert_eq!(timeline.frames, 75);
        let shown = shown_frames(&timeline, &dir.join("out.mp4"));
        // Frame n of a clip of N frames shows what frame N - 1 - n of the
        // same clip played forwards shows: in + (N - 1 - n) × |speed|.
        let expected: Vec<i64> = (0..75)
            .map(|frame| match frame {
                0..20 => 2 + (19 - frame),
                20..30 => 2 + 2 * (29 - frame),
                30..40 => 2 + (39 - frame) / 2,
                40..55 => 40 + (54 - frame),
                _ => 2 + 3 * (74 - frame) / 2,
            })
            .collect();
        assert_eq!(shown, expected, "at {name} fps");
    }
}

#[test]
fn a_long_reversed_clip_is_the_same_in_every_piece_and_in_any_range() {
    let fps = FrameRate::new(30, 1);
    // Keyframes every 10 frames, and one for the whole source.
    for interval in [10, 1000] {
        let dir = workspace(&format!("reverse-long-{interval}"));
        make_marked(&dir.join("a.mp4"), fps, 300, interval);
        // A plain clip, then 7 s backwards from 1.3 s on, over pieces of
        // 2 s that start wherever the source is, then 1.5 s at -2.
        let timeline = load(
            &dir,
            "30",
            r#""a": {"path": "a.mp4"}"#,
            r#"{"id": "v", "kind": "video", "clips": [
                {"id": "lead", "asset": "a", "start": 0, "duration": 1.3},
                {"id": "back", "asset": "a", "start": 1.3, "in": 0.5, "duration": 7, "speed": -1},
                {"id": "fast", "asset": "a", "start": 8.3, "in": 5, "duration": 1.5, "speed": -2}]},
             {"id": "top", "kind": "video", "clips": [
                {"id": "dot", "shape": {"size": [0.05, 0.05]}, "start": 0.4, "duration": 9, "position": [0.9, -0.9]}]}"#,
        );
        assert_eq!(timeline.frames, 294);
        let expected: Vec<i64> = (0..294)
            .map(|frame| match frame {
                0..39 => frame,
                // 0.5 to 7.5 s from the top down: frames 224 to 15.
                39..249 => 15 + (248 - frame),
                // 5 to 8 s, from frame 238 down by two.
                _ => 150 + 2 * (293 - frame),
            })
            .collect();
        let whole = shown_frames(&timeline, &dir.join("out.mp4"));
        assert_eq!(whole, expected, "keyframes every {interval}");

        // A range starting and ending inside the reversed clip shows the
        // same frames as the whole render there.
        let range = render_frames(&timeline, &dir.join("range.mp4"), Some(100..187), 160);
        assert_eq!(range, expected[100..187], "keyframes every {interval}");
    }
}

#[test]
fn a_reversed_clip_is_cached_and_never_copied() {
    let dir = workspace("reverse-cache");
    make_marked(&dir.join("a.mp4"), FrameRate::new(30, 1), 150, 30);
    let path = dir.join("project.json");
    let render = |speed: i32| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "in": 0, "duration": 5, "speed": {speed}}}]}}]}}"#
            ),
        )
        .unwrap();
        let options = RenderOptions {
            encode: options(),
            cache: Some(dir.join("cache")),
            ..Default::default()
        };
        dukcut_engine::render(
            &dukcut_engine::load(&path).unwrap(),
            &dir.join("out.mp4"),
            &options,
        )
        .unwrap()
    };
    let forward = render(1);
    assert!(forward.copied > 0, "the same clip forwards is copied");
    let first = render(-1);
    assert_eq!(
        (first.frames, first.copied, first.cached),
        (150, 0, 0),
        "nothing of the forward render is reused"
    );
    let second = render(-1);
    assert_eq!((second.frames, second.cached), (150, 150));
}

#[test]
fn splitting_and_trimming_a_reversed_clip_keep_its_pictures() {
    let dir = workspace("reverse-edits");
    make_marked(&dir.join("a.mp4"), FrameRate::new(30, 1), 120, 15);
    let original = project(
        "30",
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "back", "asset": "a", "start": 0, "in": 0.1, "duration": 1, "speed": -1},
            {"id": "fast", "asset": "a", "start": 1, "in": 1, "duration": 1, "speed": -2}]}"#,
    );
    let before = shown_frames(&load_project(&dir, &original), &dir.join("before.mp4"));
    let edited = |ops: &str| {
        let mut project = original.clone();
        let ops: Vec<Op> = serde_json::from_str(ops).unwrap();
        for op in &ops {
            apply(&mut project, op).unwrap();
        }
        project
    };

    let split = edited(
        r#"[{"op": "split", "clip": "back", "at": 0.4}, {"op": "split", "clip": "fast", "at": 1.5}]"#,
    );
    let ins: Vec<f64> = split.tracks[0]
        .clips
        .iter()
        .map(|clip| clip.source_in)
        .collect();
    // 0.1 to 1.1 s down: 1.1 to 0.7 s, then 0.7 to 0.1 s; 1 to 3 s down by
    // two: 3 to 2 s, then 2 to 1 s.
    assert_eq!(ins, [0.7, 0.1, 2.0, 1.0]);
    let after = shown_frames(&load_project(&dir, &split), &dir.join("split.mp4"));
    assert_eq!(after, before);

    let trimmed = edited(
        r#"[{"op": "trim", "clip": "back", "head": 0.2, "tail": 0.1},
            {"op": "trim", "clip": "fast", "head": 0.3, "tail": 0.2}]"#,
    );
    let timeline = load_project(&dir, &trimmed);
    // Where both are still there, they show the same.
    let shown = shown_frames(&timeline, &dir.join("trimmed.mp4"));
    let kept = (6..27).chain(39..54);
    for frame in kept {
        assert_eq!(shown[frame], before[frame], "frame {frame}");
    }
}

#[test]
fn a_transition_brings_in_and_takes_out_a_reversed_clip_with_its_spare_source() {
    let dir = workspace("reverse-transition");
    make_marked(&dir.join("a.mp4"), FrameRate::new(30, 1), 300, 30);
    // A wipe uncovers the incoming clip from the right edge: during it the
    // left edge shows the outgoing clip, the right edge the incoming one.
    let timeline = load(
        &dir,
        "30",
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2},
            {"id": "b", "asset": "a", "start": 2, "in": 3, "duration": 2, "speed": -1,
             "transition": {"kind": "wipe", "duration": 0.4}},
            {"id": "c", "asset": "a", "start": 4, "in": 6, "duration": 1,
             "transition": {"kind": "wipe", "duration": 0.4}}]}"#,
    );
    let left = render_frames(&timeline, &dir.join("out.mp4"), None, 2);
    let right = render_frames(&timeline, &dir.join("out.mp4"), None, 317);
    // b plays 3 to 5 s down, frame 60 + n showing source frame 149 - n:
    // above 5 s in the 6 frames before its start, below 3 s after its end.
    let b = |frame: i64| 149 - (frame - 60);
    for frame in 54..60 {
        assert_eq!(left[frame as usize], 30 + frame, "a goes on at {frame}");
        assert_eq!(right[frame as usize], b(frame), "b comes in at {frame}");
    }
    assert_eq!(right[54], 155, "6 frames above its stretch");
    for frame in 60..66 {
        assert_eq!(left[frame as usize], 30 + frame, "a goes on at {frame}");
        assert_eq!(right[frame as usize], b(frame));
    }
    for frame in 114..126 {
        assert_eq!(left[frame as usize], b(frame), "b goes out at {frame}");
        assert_eq!(
            right[frame as usize],
            180 + frame - 120,
            "c comes in at {frame}"
        );
    }
    assert_eq!(left[125], 84, "6 frames below its in");
}

#[test]
fn a_speed_ramp_backwards_shows_the_source_its_speeds_add_up_to() {
    let fps = FrameRate::new(30, 1);
    let dir = workspace("reverse-ramp");
    make_marked(&dir.join("a.mp4"), fps, 80, 30);
    // From a quarter of the way into source frame 2, so that no output
    // frame falls exactly on the edge between two source frames.
    let start = 2.25 / 30.0;
    // Backwards at 1× rising to 3× over one second, then 3× for four
    // frames more: 72 source frames in all.
    let timeline = load(
        &dir,
        "30",
        r#""a": {"path": "a.mp4"}"#,
        &format!(
            r#"{{"id": "v", "kind": "video", "clips": [{{"id": "ramp", "asset": "a", "start": 0, "in": {start}, "duration": {},
                "speed": [{{"t": 0, "v": -1}}, {{"t": 1, "v": -3}}]}}]}}"#,
            34.0 / 30.0
        ),
    );
    // After m frames it has played m + m²/30 source frames (3m - 30
    // after 30), and frame n shows where it is at its end, m = n + 1.
    let played = |m: i64| match m {
        0..=30 => 120 * m + 4 * m * m,
        _ => 120 * (60 + 3 * (m - 30)),
    };
    let expected: Vec<i64> = (0..34)
        .map(|n| (270 + 120 * 72 - played(n + 1)).div_euclid(120))
        .collect();
    assert_eq!(shown_frames(&timeline, &dir.join("out.mp4")), expected);
    assert_eq!((expected[0], expected[33]), (73, 2));
}

/// A 16-bit stereo WAV file with `value(n)` as sample `n` on the left and
/// its negative on the right.
fn wav(path: &Path, count: usize, value: impl Fn(usize) -> i16) {
    let data = count as u32 * 4;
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
        bytes.extend_from_slice(&value(n).to_le_bytes());
        bytes.extend_from_slice(&(-value(n)).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// Every sample of the mix from sample `from` on.
fn pull(timeline: &Timeline, from: i64) -> Vec<f32> {
    let total = timeline.fps.frame_time(timeline.frames).sample_index(RATE);
    let mut master = Master::new(timeline).unwrap();
    master.samples(from..total).unwrap().to_vec()
}

#[test]
fn reversed_sound_plays_the_mirrored_samples_wherever_mixing_starts() {
    let dir = workspace("reverse-sound");
    // Every sample a different value, wrapping every 65535 samples.
    let count = |n: usize| ((n % 65535) as i32 - 32767) as i16;
    wav(&dir.join("count.wav"), 10 * RATE as usize, count);
    // A gentle slope: half a step per sample, from -30000 up.
    let slope = |n: usize| ((n / 2) as i32 - 30000) as i16;
    wav(&dir.join("slope.wav"), 120_000, slope);
    let timeline = load(
        &dir,
        "30",
        r#""count": {"path": "count.wav"}, "slope": {"path": "slope.wav"}"#,
        r#"{"id": "m", "kind": "audio", "clips": [
            {"id": "back", "asset": "count", "start": 0, "in": 0.5, "duration": 2, "speed": -1},
            {"id": "shift", "asset": "slope", "start": 2, "in": 0.25, "duration": 0.5, "speed": -2, "pitch": "shift"},
            {"id": "keep", "asset": "slope", "start": 2.5, "in": 0.25, "duration": 0.5, "speed": -2},
            {"id": "slow", "asset": "slope", "start": 3, "in": 0.5, "duration": 1, "speed": -0.5, "pitch": "shift"}]}"#,
    );
    let whole = pull(&timeline, 0);
    assert_eq!(whole.len(), 4 * RATE as usize * 2);
    let at = |k: usize| {
        (
            whole[2 * k] as f64 * 32768.0,
            whole[2 * k + 1] as f64 * 32768.0,
        )
    };

    // 0.5 to 2.5 s backwards: output sample k is source sample 119 999 - k,
    // exactly.
    for k in 0..2 * RATE as usize {
        let want = count(119_999 - k) as f64;
        assert_eq!(at(k), (want, -want), "sample {k}");
    }
    // Twice as fast with the pitch shifted: source sample 60 000 - 2(k + 1),
    // filtered; on a slope that is the slope.
    for k in 0..RATE as usize / 2 {
        let want = (60_000.0 - 2.0 * (k as f64 + 1.0)) / 2.0 - 30000.0;
        let (left, right) = at(2 * RATE as usize + k);
        assert!(
            (left - want).abs() < 2.0 && (right + want).abs() < 2.0,
            "shift, sample {k}: {left} for {want}"
        );
    }
    // With the pitch kept, 20 ms pieces of the source played as they are
    // stand in for it: on average over 50 ms it follows the pace down.
    for from in (0..RATE as usize / 2).step_by(2400) {
        let mean = (from..from + 2400)
            .map(|k| at(5 * RATE as usize / 2 + k).0)
            .sum::<f64>()
            / 2400.0;
        let want = (60_000.0 - 2.0 * (from as f64 + 1200.0)) / 2.0 - 30000.0;
        assert!(
            (mean - want).abs() < 600.0,
            "keep, from {from}: {mean} for {want}"
        );
    }
    // Half speed: 0.5 to 1 s, from the top down.
    for k in 0..RATE as usize {
        let want = (48_000.0 - 0.5 * (k as f64 + 1.0)) / 2.0 - 30000.0;
        let (left, _) = at(3 * RATE as usize + k);
        assert!(
            (left - want).abs() < 2.0,
            "slow, sample {k}: {left} for {want}"
        );
    }

    // A range starting anywhere gets the samples of the whole mix.
    for start in [
        77,
        RATE as i64 + 12_345,
        RATE as i64 * 2 + 1234,
        RATE as i64 * 5 / 2 + 5,
        RATE as i64 * 3 + 999,
    ] {
        assert!(
            pull(&timeline, start) == whole[start as usize * 2..],
            "from sample {start}"
        );
    }
}

#[test]
fn reversed_sound_goes_through_fades_and_effects_like_any_other() {
    let dir = workspace("reverse-sound-chain");
    let count = |n: usize| ((n % 65535) as i32 - 32767) as i16;
    wav(&dir.join("count.wav"), 5 * RATE as usize, count);
    let timeline = load(
        &dir,
        "30",
        r#""count": {"path": "count.wav"}"#,
        r#"{"id": "m", "kind": "audio", "clips": [
            {"id": "back", "asset": "count", "start": 0, "in": 0.5, "duration": 2, "speed": -1,
             "fade_in": 0.5, "gain_db": -6, "audio": {"highpass": 200}}]}"#,
    );
    let whole = pull(&timeline, 0);
    // Silent at the start of the fade, then heard.
    assert!(
        whole[..20].iter().all(|s| s.abs() < 0.01),
        "{:?}",
        &whole[..20]
    );
    assert!(whole[RATE as usize * 2..].iter().any(|s| s.abs() > 0.1));
    for start in [4321, RATE as i64 + 17] {
        assert!(
            pull(&timeline, start) == whole[start as usize * 2..],
            "from sample {start}"
        );
    }
}

#[test]
fn check_warns_about_stretched_sound_however_it_plays() {
    let dir = workspace("reverse-check");
    let count = |n: usize| ((n % 65535) as i32 - 32767) as i16;
    wav(&dir.join("count.wav"), 5 * RATE as usize, count);
    let timeline = load(
        &dir,
        "30",
        r#""count": {"path": "count.wav"}"#,
        r#"{"id": "m", "kind": "audio", "clips": [
            {"id": "back", "asset": "count", "start": 0, "in": 0.5, "duration": 1, "speed": -1},
            {"id": "rush", "asset": "count", "start": 1, "duration": 0.5, "speed": -4},
            {"id": "tape", "asset": "count", "start": 1.5, "duration": 0.5, "speed": -4, "pitch": "shift"},
            {"id": "easy", "asset": "count", "start": 2, "duration": 0.5, "speed": -1.5}]}"#,
    );
    let options = dukcut_engine::check::CheckOptions {
        pictures: false,
        ..Default::default()
    };
    let findings = dukcut_engine::check::check(&timeline, &options).unwrap();
    let stretched: Vec<f64> = findings
        .iter()
        .filter(|f| f.code == "stretched_audio")
        .map(|f| f.start)
        .collect();
    assert_eq!(stretched, [1.0]);
}

#[test]
fn a_composition_can_hold_a_reversed_clip() {
    let dir = workspace("reverse-nested");
    make_marked(&dir.join("a.mp4"), FrameRate::new(30, 1), 90, 30);
    let json = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
        "assets": {"a": {"path": "a.mp4"}},
        "compositions": {"rewind": {"tracks": [{"id": "inner", "kind": "video", "clips": [
            {"id": "back", "asset": "a", "start": 0, "in": 1, "duration": 1, "speed": -1}]}]}},
        "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "c", "composition": "rewind", "start": 0, "in": 0.5, "duration": 0.5, "opacity": 0.999}]}]}"#;
    let timeline = load_project(&dir, &Project::parse(json).unwrap());
    // From half way through: 1.5 s down to 1 s.
    let expected: Vec<i64> = (0..15).map(|n| 44 - n).collect();
    assert_eq!(shown_frames(&timeline, &dir.join("out.mp4")), expected);
}
