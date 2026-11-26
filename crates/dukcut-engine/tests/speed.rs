//! Clips played faster, slower or frozen: which source frame lands on each
//! output frame, and how their sound follows.

mod common;

use std::f64::consts::PI;
use std::path::Path;

use common::{RATE, make_clip, options, workspace};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, check};
use dukcut_engine::mix::Master;
use dukcut_media::{VideoReader, Writer};

/// Luma of source frame `n` in every clip made here.
fn luma_of(n: i64) -> i32 {
    10 + 3 * n as i32
}

/// A 320×180 silent clip at `fps` whose frame `n` has luma `luma_of(n)`.
fn make_frames(path: &Path, fps: FrameRate, frames: u32) {
    let mut writer = Writer::create(path, 320, 180, fps, None, &options()).unwrap();
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                y.fill(luma_of(n as i64) as u8);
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

/// Renders the timeline and returns the source frame each output frame shows.
fn shown_frames(timeline: &Timeline, output: &Path) -> Vec<i64> {
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    dukcut_engine::render(timeline, output, &options).unwrap();
    let mut reader = VideoReader::open(output).unwrap();
    (0..timeline.frames)
        .map(|frame| {
            let picture = reader.frame_at(timeline.fps.frame_time(frame)).unwrap();
            let luma = picture.data(0)[90 * picture.stride(0) + 160] as i32;
            let source = ((luma - 10) as f64 / 3.0).round() as i64;
            assert!(
                (luma - luma_of(source)).abs() <= 1,
                "output frame {frame}: luma {luma} is no source frame"
            );
            source
        })
        .collect()
}

#[test]
fn sped_clips_show_the_source_frame_at_in_plus_elapsed_times_speed() {
    for (name, fps) in [
        ("30", FrameRate::new(30, 1)),
        ("ntsc", FrameRate::new(30000, 1001)),
    ] {
        let dir = workspace(&format!("speed-frames-{name}"));
        make_frames(&dir.join("a.mp4"), fps, 80);
        let rate = format!("\"{}/{}\"", fps.num, fps.den);
        // Each clip starts on source frame 2; `in` is that frame's time.
        let start = fps.frame_time(2).as_secs_f64();
        let second = |n: i64| fps.frame_time(n).as_secs_f64();
        let timeline = load(
            &dir,
            &rate,
            r#""a": {"path": "a.mp4"}"#,
            &format!(
                r#"{{"id": "v", "kind": "video", "clips": [
                    {{"id": "fast", "asset": "a", "start": 0, "in": {start}, "duration": {d1}, "speed": 2}},
                    {{"id": "slow", "asset": "a", "start": {d1}, "in": {start}, "duration": {d2}, "speed": 0.5}},
                    {{"id": "odd", "asset": "a", "start": {s3}, "in": {start}, "duration": {d1}, "speed": 1.5}},
                    {{"id": "hold", "asset": "a", "start": {s4}, "in": {start}, "duration": {d1}, "speed": 0}}]}}"#,
                d1 = second(20),
                d2 = second(10),
                s3 = second(30),
                s4 = second(50),
            ),
        );
        assert_eq!(timeline.frames, 70);
        let shown = shown_frames(&timeline, &dir.join("out.mp4"));
        // Output frame n of a clip shows source frame 2 + floor(n × speed):
        // slow motion repeats frames, fast motion skips them.
        let expected: Vec<i64> = (0..70)
            .map(|frame| match frame {
                0..20 => 2 + 2 * frame,
                20..30 => 2 + (frame - 20) / 2,
                30..50 => 2 + (frame - 30) * 3 / 2,
                _ => 2,
            })
            .collect();
        assert_eq!(shown, expected, "at {name} fps");
    }
}

#[test]
fn a_sped_clip_is_never_copied_from_its_source() {
    let dir = workspace("speed-copy");
    // One group of pictures, exactly as long as the clip.
    make_frames(&dir.join("a.mp4"), FrameRate::new(30, 1), 60);
    let render = |speed: f64, duration: f64| {
        let timeline = load(
            &dir,
            "30",
            r#""a": {"path": "a.mp4"}"#,
            &format!(
                r#"{{"id": "v", "kind": "video", "clips": [
                    {{"id": "c", "asset": "a", "start": 0, "duration": {duration}, "speed": {speed}}}]}}"#
            ),
        );
        let options = RenderOptions {
            encode: options(),
            ..Default::default()
        };
        dukcut_engine::render(&timeline, &dir.join("out.mp4"), &options).unwrap()
    };
    assert!(
        render(1.0, 2.0).copied > 0,
        "the same source at speed 1 is copied"
    );
    assert_eq!(render(2.0, 1.0).copied, 0);
    assert_eq!(render(0.0, 2.0).copied, 0);
}

/// A 16-bit stereo WAV file of a sine at `hz`.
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

/// Every sample of the mix from sample `from` on.
fn pull(timeline: &Timeline, from: i64) -> Vec<f32> {
    let total = timeline.fps.frame_time(timeline.frames).sample_index(RATE);
    let mut master = Master::new(timeline).unwrap();
    master.samples(from..total).unwrap().to_vec()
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

/// The quietest stretch of `width` samples of the left channel, as RMS.
fn quietest(samples: &[f32], from: f64, to: f64, width: usize) -> f32 {
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let range = &left[(from * RATE as f64) as usize..(to * RATE as f64) as usize];
    range
        .windows(width)
        .step_by(width / 4)
        .map(|window| (window.iter().map(|s| s * s).sum::<f32>() / width as f32).sqrt())
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn sound_follows_the_speed_exactly_and_the_same_wherever_mixing_starts() {
    let dir = workspace("speed-sound");
    tone(&dir.join("tone.wav"), 10.0, 600.0);
    let timeline = load(
        &dir,
        "30",
        r#""t": {"path": "tone.wav"}"#,
        r#"{"id": "m", "kind": "audio", "clips": [
            {"id": "keep", "asset": "t", "start": 0, "in": 0.25, "duration": 1, "speed": 2},
            {"id": "shift", "asset": "t", "start": 1, "in": 0.25, "duration": 1, "speed": 2, "pitch": "shift"},
            {"id": "slow", "asset": "t", "start": 2, "in": 1.3, "duration": 1, "speed": 0.7},
            {"id": "odd", "asset": "t", "start": 3, "in": 0.1, "duration": 1, "speed": 1.37, "pitch": "shift"},
            {"id": "plain", "asset": "t", "start": 4, "in": 7, "duration": 1}]}"#,
    );
    let whole = pull(&timeline, 0);
    assert_eq!(
        whole.len(),
        5 * RATE as usize * 2,
        "every clip fills its frames"
    );

    // Keeping the pitch leaves the tone at 600 Hz; shifting it doubles it.
    let at = |hz, from| component(&whole, hz, from + 0.1, from + 0.9);
    assert!((at(600.0, 0.0) - 0.5).abs() < 0.03, "{}", at(600.0, 0.0));
    assert!(at(1200.0, 0.0) < 0.02);
    assert!((at(1200.0, 1.0) - 0.5).abs() < 0.01, "{}", at(1200.0, 1.0));
    assert!(at(600.0, 1.0) < 0.01);
    assert!((at(600.0, 2.0) - 0.5).abs() < 0.03, "{}", at(600.0, 2.0));
    assert!((at(600.0 * 1.37, 3.0) - 0.5).abs() < 0.01);
    // The sound never drops out: no gap or fade at a clip's edges.
    assert!(
        quietest(&whole, 0.0, 5.0, 480) > 0.3,
        "{}",
        quietest(&whole, 0.0, 5.0, 480)
    );
    // A clip begins exactly on its `in`, as it does at speed 1.
    let first = 0.5 * (2.0 * PI * 600.0 * 0.25f64).sin();
    assert!((whole[0] as f64 - first).abs() < 1e-3, "{}", whole[0]);

    // A range starting inside a sped clip gets the samples of the whole mix.
    for start in [
        RATE as i64 / 2 + 77,
        RATE as i64 * 2 + 1234,
        RATE as i64 * 3 + 5,
    ] {
        assert!(
            pull(&timeline, start) == whole[start as usize * 2..],
            "from sample {start}"
        );
    }
    let mut master = Master::new(&timeline).unwrap();
    let frame = 70;
    let from = timeline.fps.frame_time(frame).sample_index(RATE) as usize;
    let mixed = master.mix(frame).unwrap().to_vec();
    assert!(mixed == whole[from * 2..from * 2 + mixed.len()]);
}

#[test]
fn a_freeze_frame_is_silent_and_check_warns_about_stretched_sound() {
    let dir = workspace("speed-check");
    make_clip(
        &dir.join("a.mp4"),
        30,
        90,
        &options(),
        |n| (20 + n) as u8,
        |_| 0.5,
    );
    let timeline = load(
        &dir,
        "30",
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "hold", "asset": "a", "start": 0, "in": 1, "duration": 1, "speed": 0},
            {"id": "rush", "asset": "a", "start": 1, "duration": 0.5, "speed": 4},
            {"id": "tape", "asset": "a", "start": 1.5, "duration": 0.5, "speed": 4, "pitch": "shift"}]}"#,
    );
    let mix = pull(&timeline, 0);
    assert!(
        mix[..RATE as usize * 2].iter().all(|s| *s == 0.0),
        "a freeze frame plays no sound"
    );
    let options = CheckOptions {
        pictures: false,
        ..Default::default()
    };
    let findings = check(&timeline, &options).unwrap();
    let stretched: Vec<(&str, f64)> = findings
        .iter()
        .filter(|f| f.code == "stretched_audio")
        .map(|f| (f.code, f.start))
        .collect();
    assert_eq!(stretched, [("stretched_audio", 1.0)]);
}

#[test]
fn a_speed_ramp_shows_the_source_its_speeds_add_up_to() {
    let fps = FrameRate::new(30, 1);
    let dir = workspace("speed-ramp-frames");
    make_frames(&dir.join("a.mp4"), fps, 75);
    // From a quarter of the way into source frame 2, so that no output
    // frame falls exactly on the edge between two source frames.
    let start = 2.25 / 30.0;
    let clips = |clips: &str| {
        load(
            &dir,
            "30",
            r#""a": {"path": "a.mp4"}"#,
            &format!(r#"{{"id": "v", "kind": "video", "clips": [{clips}]}}"#),
        )
    };
    // 1× rising to 3× over one second, then 3× for four frames more.
    let timeline = clips(&format!(
        r#"{{"id": "ramp", "asset": "a", "start": 0, "in": {start}, "duration": {},
            "speed": [{{"t": 0, "v": 1}}, {{"t": 1, "v": 3}}]}}"#,
        34.0 / 30.0
    ));
    // After n frames the clip has played n + n²/30 source frames.
    let expected: Vec<i64> = (0..34)
        .map(|n| match n {
            0..30 => 2 + (30 * n + n * n + 7) / 30,
            _ => 62 + 3 * (n - 30),
        })
        .collect();
    assert_eq!(shown_frames(&timeline, &dir.join("out.mp4")), expected);

    // A ramp is never copied from its source.
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let report = dukcut_engine::render(&timeline, &dir.join("again.mp4"), &options).unwrap();
    assert_eq!(report.copied, 0);

    // The clip may not read past the end of its source: 75 frames.
    let json = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}}, "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "long", "asset": "a", "start": 0, "duration": 1.5, "speed": [{"t": 0, "v": 1}, {"t": 1, "v": 3}]},
            {"id": "still", "asset": "a", "start": 2, "duration": 1, "speed": [{"t": 0, "v": 1}, {"t": 1, "v": 0}]}]}]}"#;
    std::fs::write(dir.join("bad.json"), json).unwrap();
    let issues = dukcut_engine::load(&dir.join("bad.json")).unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("source_overrun", "/tracks/0/clips/0/duration"),
            ("invalid_value", "/tracks/0/clips/1/speed")
        ]
    );
    // 2 s of source by 1 s, then 0.5 s at 3× to its end at 2.5 s: 1.167 s.
    assert_eq!(
        issues[0].hint.as_deref(),
        Some("set duration to at most 1.167, or lower the speeds")
    );
}

#[test]
fn sound_follows_a_speed_ramp() {
    let dir = workspace("speed-ramp-sound");
    tone(&dir.join("tone.wav"), 10.0, 600.0);
    let timeline = load(
        &dir,
        "30",
        r#""t": {"path": "tone.wav"}"#,
        r#"{"id": "m", "kind": "audio", "clips": [
            {"id": "step", "asset": "t", "start": 0, "in": 0.25, "duration": 2, "pitch": "shift",
             "speed": [{"t": 0, "v": 1, "ease": "hold"}, {"t": 1, "v": 2}]},
            {"id": "rise", "asset": "t", "start": 2, "duration": 2, "pitch": "shift",
             "speed": [{"t": 0, "v": 1}, {"t": 2, "v": 2, "ease": "hold"}, {"t": 3, "v": 1}]},
            {"id": "keep", "asset": "t", "start": 4, "duration": 2,
             "speed": [{"t": 0, "v": 0.5, "ease": "in_out"}, {"t": 2, "v": 2}]}]}"#,
    );
    let whole = pull(&timeline, 0);
    assert_eq!(whole.len(), 6 * RATE as usize * 2);
    let at = |hz, from: f64, to: f64| component(&whole, hz, from, to);
    // Shifted, the tone is at 600 Hz while the speed is 1 and 1200 Hz at 2.
    assert!((at(600.0, 0.1, 0.9) - 0.5).abs() < 0.01);
    assert!((at(1200.0, 1.1, 1.9) - 0.5).abs() < 0.01);
    assert!(at(600.0, 1.1, 1.9) < 0.01);
    // Half way up a ramp from 1× to 2× it passes through 900 Hz, and it
    // starts the ramp at 600 Hz.
    assert!(at(900.0, 2.98, 3.02) > 0.4, "{}", at(900.0, 2.98, 3.02));
    assert!(at(600.0, 2.98, 3.02) < 0.05);
    assert!(at(600.0, 2.0, 2.02) > 0.4, "{}", at(600.0, 2.0, 2.02));
    // Kept, it stays at 600 Hz through the whole ramp.
    assert!(
        (at(600.0, 4.1, 5.9) - 0.5).abs() < 0.05,
        "{}",
        at(600.0, 4.1, 5.9)
    );
    assert!(
        quietest(&whole, 0.0, 6.0, 480) > 0.3,
        "{}",
        quietest(&whole, 0.0, 6.0, 480)
    );
    // A range starting inside a ramp gets the samples of the whole mix.
    for start in [
        RATE as i64 + 4321,
        RATE as i64 * 3 + 5,
        RATE as i64 * 5 + 99,
    ] {
        assert!(
            pull(&timeline, start) == whole[start as usize * 2..],
            "from sample {start}"
        );
    }
    // Only the kept pitch is far enough from the source's pace to warn about.
    let options = CheckOptions {
        pictures: false,
        ..Default::default()
    };
    let findings = check(&timeline, &options).unwrap();
    assert!(findings.iter().all(|f| f.code != "stretched_audio"));
}
