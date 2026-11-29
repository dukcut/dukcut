//! The final mix: limiter, loudness normalization and ducking, and that they
//! sound the same however the mix is cut up.

use crate::common;

use std::path::Path;

use common::{
    RATE,
    media::{make_clip, tone},
    options,
    sound::{component, db, pull_in_chunks},
    workspace,
};
use dukcut_core::Timeline;
use dukcut_core::edit::{Op, apply};
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_engine::mix::Master;

fn load(dir: &Path, output: &str, tracks: &str) -> Timeline {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{output}}},
            "assets": {{"music": {{"path": "music.wav"}}, "voice": {{"path": "voice.wav"}}}},
            "tracks": [{tracks}]}}"#
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
}

#[test]
fn the_limiter_holds_the_ceiling_and_check_stops_reporting_clipping() {
    let dir = workspace("mixing-limiter");
    tone(&dir.join("music.wav"), 3.0, 1000.0, |_| 0.5);
    tone(&dir.join("voice.wav"), 3.0, 1000.0, |_| 0.5);
    // Plus 12 dB: twice full scale.
    let tracks = r#"{"id": "m", "kind": "audio", "clips": [
        {"id": "song", "asset": "music", "start": 0, "duration": 3, "gain_db": 12}]}"#;
    let audio_only = CheckOptions {
        pictures: false,
        ..Default::default()
    };

    let plain = load(&dir, "", tracks);
    let report = inspect(&plain, &audio_only).unwrap();
    let clipping = report
        .findings
        .iter()
        .find(|finding| finding.code == "clipping")
        .expect("clipping is reported");
    assert!(
        clipping.hint.ends_with("or set output.limiter"),
        "{}",
        clipping.hint
    );

    let limited = load(&dir, r#", "limiter": {"ceiling_db": -1}"#, tracks);
    let samples = pull_in_chunks(&limited, 0, 4096);
    let ceiling = 10f32.powf(-1.0 / 20.0);
    assert!(peak(&samples) <= ceiling, "{}", peak(&samples));
    // Lowered by the same gain throughout, it keeps its shape.
    let level = db(component(&samples, 0, 1000.0, 1.0, 2.0));
    assert!((level - -1.0).abs() < 0.05, "{level}");
    let report = inspect(&limited, &audio_only).unwrap();
    assert!(
        report.findings.iter().all(|f| f.code != "clipping"),
        "{:?}",
        report.findings
    );
    let audio = report.audio.unwrap();
    assert!(audio.peak_db <= -1.0 + 1e-4, "{}", audio.peak_db);

    // What is rendered stays under full scale too, AAC coding aside.
    let output = dir.join("out.mp4");
    dukcut_engine::render(
        &limited,
        &output,
        &RenderOptions {
            encode: options(),
            ..Default::default()
        },
    )
    .unwrap();
    let probe = dukcut_engine::analyze::loudness(&output).unwrap().unwrap();
    // A 1 kHz sine peaking at -1 dBFS in both channels reads about -1 LUFS.
    assert!((probe - -1.0).abs() < 0.3, "{probe}");
}

#[test]
fn loudness_normalization_reaches_the_target() {
    let dir = workspace("mixing-loudness");
    // A quiet programme with a quieter and a louder half.
    tone(&dir.join("music.wav"), 6.0, 440.0, |t| match t < 3.0 {
        true => 0.02,
        false => 0.05,
    });
    tone(&dir.join("voice.wav"), 6.0, 1000.0, |_| 0.1);
    let tracks = r#"{"id": "m", "kind": "audio", "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 6}]}"#;
    let audio_only = CheckOptions {
        pictures: false,
        ..Default::default()
    };
    let before = inspect(&load(&dir, "", tracks), &audio_only)
        .unwrap()
        .audio
        .unwrap();
    let quiet = before.integrated.unwrap();
    assert!(quiet < -25.0, "{quiet}");
    assert_eq!(before.before_normalization, None);

    let timeline = load(&dir, r#", "loudness": -14"#, tracks);
    let after = inspect(&timeline, &audio_only).unwrap().audio.unwrap();
    assert_eq!(after.before_normalization, Some(quiet));
    let found = after.integrated.unwrap();
    assert!((found - -14.0).abs() < 0.5, "{found}");
    // The gain is the same throughout: the halves keep their difference.
    let samples = pull_in_chunks(&timeline, 0, 4096);
    let difference =
        db(component(&samples, 0, 440.0, 4.0, 5.0) / component(&samples, 0, 440.0, 1.0, 2.0));
    assert!((difference - db(2.5)).abs() < 0.05, "{difference}");

    // A loud target makes the limiter work, and nothing passes the ceiling.
    let loud = load(
        &dir,
        r#", "loudness": -6, "limiter": {"ceiling_db": -2}"#,
        tracks,
    );
    let samples = pull_in_chunks(&loud, 0, 4096);
    assert!(peak(&samples) <= 10f32.powf(-2.0 / 20.0));
}

#[test]
fn music_ducks_under_a_voice_and_comes_back() {
    let dir = workspace("mixing-duck");
    tone(&dir.join("music.wav"), 8.0, 200.0, |_| 0.25);
    // Speech from 3 s to 5 s, with a short pause in the middle.
    tone(&dir.join("voice.wav"), 8.0, 2000.0, |t| {
        match (3.0..5.0).contains(&t) && !(3.9..4.0).contains(&t) {
            true => 0.3,
            false => 0.0,
        }
    });
    let tracks = r#"{"id": "m", "kind": "audio", "duck": {"under": ["v"], "amount_db": -12, "attack": 0.1, "hold": 0.25, "release": 0.4},
            "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 8}]},
        {"id": "v", "kind": "audio", "clips": [{"id": "talk", "asset": "voice", "start": 0, "duration": 8}]}"#;
    let timeline = load(&dir, "", tracks);
    let samples = pull_in_chunks(&timeline, 0, 1024);
    let music = |from: f64, to: f64| db(component(&samples, 0, 200.0, from, to) / 0.25);
    assert!(music(1.0, 2.8).abs() < 0.05, "before: {}", music(1.0, 2.8));
    // Fully down when the voice starts, and through its pause.
    assert!(
        (music(3.0, 3.9) - -12.0).abs() < 0.05,
        "{}",
        music(3.0, 3.9)
    );
    assert!(
        (music(3.9, 4.0) - -12.0).abs() < 0.05,
        "pause: {}",
        music(3.9, 4.0)
    );
    assert!((music(4.0, 5.0) - -12.0).abs() < 0.05);
    // Back once the hold and release are over.
    assert!(music(5.8, 8.0).abs() < 0.05, "after: {}", music(5.8, 8.0));
    // The voice itself is untouched.
    assert!((db(component(&samples, 0, 2000.0, 3.0, 3.9) / 0.3)).abs() < 0.05);
    // Going down and up takes many samples: no step is audible.
    let largest = samples
        .chunks(2)
        .collect::<Vec<_>>()
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).abs())
        .fold(0f32, f32::max);
    assert!(largest < 0.1, "{largest}");

    // A quiet voice below the threshold leaves the music alone.
    let quiet = tracks.replace(r#""release": 0.4"#, r#""release": 0.4, "threshold_db": -6"#);
    let samples = pull_in_chunks(&load(&dir, "", &quiet), 0, 1024);
    assert!(db(component(&samples, 0, 200.0, 3.0, 5.0) / 0.25).abs() < 0.05);
}

#[test]
fn the_mix_is_the_same_however_it_is_pulled_and_wherever_it_starts() {
    let dir = workspace("mixing-chunks");
    tone(&dir.join("music.wav"), 6.0, 200.0, |_| 0.6);
    tone(&dir.join("voice.wav"), 6.0, 1500.0, |t| {
        match (2.0..4.0).contains(&t) {
            true => 0.8,
            false => 0.0,
        }
    });
    let tracks = r#"{"id": "m", "kind": "audio", "duck": {"under": ["v"], "amount_db": -9},
            "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 6}]},
        {"id": "v", "kind": "audio", "clips": [{"id": "talk", "asset": "voice", "start": 0.5, "in": 0.5, "duration": 5.5}]}"#;
    // Loudness, ducking and a limiter that is always at work.
    let timeline = load(
        &dir,
        r#", "loudness": -8, "limiter": {"ceiling_db": -12}"#,
        tracks,
    );
    let whole = pull_in_chunks(&timeline, 0, 4096);
    assert_eq!(pull_in_chunks(&timeline, 0, 1024), whole);
    assert_eq!(pull_in_chunks(&timeline, 0, 1601), whole);
    // A range render starts mid-way; its samples are those of the whole.
    for start in [RATE as i64 * 2, RATE as i64 * 3 + 77] {
        let part = pull_in_chunks(&timeline, start, 1024);
        assert_eq!(part, whole[start as usize * 2..], "from sample {start}");
    }
    // And so does the frame-by-frame mix a render makes.
    let mut master = Master::new(&timeline).unwrap();
    let frame = 75;
    let from = timeline.fps.frame_time(frame).sample_index(RATE) as usize;
    let first = master.mix(frame).unwrap().to_vec();
    assert_eq!(first, whole[from * 2..from * 2 + first.len()]);
}

#[test]
fn audio_settings_leave_every_cached_picture_valid() {
    let dir = workspace("mixing-cache");
    make_clip(
        &dir.join("a.mp4"),
        30,
        120,
        &options(),
        |n| (20 + n) as u8,
        |_| 0.5,
    );
    tone(&dir.join("music.wav"), 4.0, 200.0, |_| 0.5);
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}, "music": {"path": "music.wav"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [{"id": "one", "asset": "a", "start": 0, "duration": 4}]},
                       {"id": "m", "kind": "audio", "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 4}]}]}"#,
    )
    .unwrap();
    let output = dir.join("out.mp4");
    let cached = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render =
        || dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, &cached).unwrap();
    assert_eq!(render().cached, 0);
    let mut project = dukcut_engine::read(&path).unwrap();
    let ops: Vec<Op> = serde_json::from_str(
        r#"[{"op": "set_output", "fields": {"loudness": -16, "limiter": {"ceiling_db": -1.5}}},
            {"op": "set_track", "track": "m", "fields": {"duck": {"under": ["v1"]}}}]"#,
    )
    .unwrap();
    ops.iter().for_each(|op| apply(&mut project, op).unwrap());
    std::fs::write(&path, project.to_json()).unwrap();
    let again = render();
    assert_eq!((again.frames, again.cached), (120, 120));
    let found = dukcut_engine::analyze::loudness(&output).unwrap().unwrap();
    assert!((found - -16.0).abs() < 0.5, "{found}");
}

/// The loudest sample of a WAV render.
fn rendered_peak(path: &Path) -> f32 {
    let mut reader = dukcut_media::AudioReader::open(path, RATE, dukcut_core::Time::ZERO).unwrap();
    let mut chunk = vec![0f32; 9600];
    let mut loudest = 0f32;
    loop {
        let read = reader.read(&mut chunk).unwrap();
        loudest = peak(&chunk[..read * 2]).max(loudest);
        if read < 4800 {
            return loudest;
        }
    }
}

#[test]
fn the_rendered_mix_lands_on_its_loudness_target_through_the_limiter() {
    let dir = workspace("mixing-through-limiter");
    // A steady tone with a short loud burst every half second: the limiter
    // takes the bursts down, and with them over 1.5 LU of the loudness.
    let bursts = |base: f64| {
        move |t: f64| match t % 0.5 < 0.025 {
            true => 0.9,
            false => base,
        }
    };
    tone(&dir.join("music.wav"), 8.0, 300.0, bursts(0.2));
    // The same over a quieter tone: only crushing the bursts would make
    // it loud.
    tone(&dir.join("voice.wav"), 8.0, 300.0, bursts(0.05));
    let track = |asset: &str| {
        format!(
            r#"{{"id": "m", "kind": "audio", "clips": [{{"id": "song", "asset": "{asset}", "start": 0, "duration": 8}}]}}"#
        )
    };
    let ceiling = 10f32.powf(-1.0 / 20.0);
    for (name, target) in [("mp4", -9.0), ("wav", -9.0), ("wav", -10.0)] {
        let timeline = load(&dir, &format!(r#", "loudness": {target}"#), &track("music"));
        let output = dir.join(format!("out.{name}"));
        let options = match name {
            "mp4" => RenderOptions {
                encode: options(),
                reencode_all: true,
                ..Default::default()
            },
            _ => RenderOptions::default(),
        };
        dukcut_engine::render(&timeline, &output, &options).unwrap();
        let found = dukcut_engine::analyze::loudness(&output).unwrap().unwrap();
        assert!((found - target).abs() <= 0.2, "{name} at {target}: {found}");
        if name == "wav" {
            let loudest = rendered_peak(&output);
            assert!(loudest <= ceiling * 1.0001, "{loudest}");
        }
        // check measures what the render holds, and has nothing to say.
        let report = inspect(
            &timeline,
            &CheckOptions {
                pictures: false,
                ..Default::default()
            },
        )
        .unwrap();
        let measured = report.audio.unwrap().integrated.unwrap();
        assert!((measured - found).abs() < 0.1, "{measured} {found}");
        assert!(report.findings.iter().all(|f| f.code != "loudness"));
    }

    // The bursts would have to be crushed: the mix stays under its target,
    // no louder than the limiter allows, and check says why.
    let timeline = load(&dir, r#", "loudness": -8"#, &track("voice"));
    let output = dir.join("clicks.wav");
    dukcut_engine::render(&timeline, &output, &RenderOptions::default()).unwrap();
    let found = dukcut_engine::analyze::loudness(&output).unwrap().unwrap();
    assert!(found < -8.5, "{found}");
    assert!(rendered_peak(&output) <= ceiling * 1.0001);
    let report = inspect(
        &timeline,
        &CheckOptions {
            pictures: false,
            ..Default::default()
        },
    )
    .unwrap();
    let note = report
        .findings
        .iter()
        .find(|f| f.code == "loudness")
        .expect("a loudness note");
    assert!(
        note.message.contains("not the target -8") && note.message.contains("more than 3 dB"),
        "{}",
        note.message
    );
}
