//! Beats end to end, run as a caller would run them: found by `analyze`,
//! placed on the timeline by `beats`, kept in `.dukcut/beats`, written as
//! markers and used to move cuts, without changing what is rendered. And
//! the silences of the sound, cut by `cut_silences`.

mod common;

use std::path::Path;

use common::{ok, run, text, workspace, write_wav};
use serde_json::Value;

/// A 16-bit PCM WAV file of `seconds` with `channels` at `rate`: a click
/// at 120 BPM every 0.5 s from 0.5 s, every 4th (from the first) louder,
/// only in the left channel of a stereo file.
fn write_clicks(path: &Path, rate: u32, channels: u16, seconds: f64) {
    let frames = (seconds * rate as f64) as usize;
    let mut left = vec![0f32; frames];
    let mut seed = 5u32;
    let mut beat = 0;
    let mut time = 0.5;
    while time < seconds - 0.1 {
        let gain = if beat % 4 == 0 { 0.9 } else { 0.3 };
        let start = (time * rate as f64) as usize;
        for i in 0..(0.03 * rate as f64) as usize {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            let decay = (-(i as f32) / (0.005 * rate as f32)).exp();
            left[start + i] += gain * noise * decay;
        }
        beat += 1;
        time += 0.5;
    }
    let mut samples = Vec::with_capacity(frames * channels as usize);
    for sample in left {
        samples.push((sample.clamp(-1.0, 1.0) * 32767.0) as i16);
        if channels == 2 {
            samples.push(0);
        }
    }
    write_wav(path, rate, channels, &samples);
}

fn times(list: &Value, field: &str) -> Vec<f64> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_f64().unwrap())
        .collect()
}

/// Each of `found` is within 20 ms of the one `expected` at its place.
fn assert_near(found: &[f64], expected: &[f64]) {
    assert_eq!(found.len(), expected.len(), "{found:?} vs {expected:?}");
    for (f, e) in found.iter().zip(expected) {
        assert!((f - e).abs() <= 0.02, "{found:?} vs {expected:?}");
    }
}

#[test]
fn analyze_reports_the_tempo_beats_bars_and_onsets() {
    let dir = workspace("beats-analyze");
    // Stereo at 44.1 kHz with the clicks on the left only, mono at the
    // 22.05 kHz the analysis works at, and mono at 16 kHz, raised to it.
    write_clicks(&dir.join("stereo.wav"), 44_100, 2, 12.0);
    write_clicks(&dir.join("mono.wav"), 22_050, 1, 12.0);
    write_clicks(&dir.join("speech.wav"), 16_000, 1, 12.0);
    let grid: Vec<f64> = (0..23).map(|i| 0.5 + i as f64 * 0.5).collect();
    for file in ["stereo.wav", "mono.wav", "speech.wav"] {
        let answer = ok(
            &dir,
            &[
                "analyze",
                file,
                "--no-silence",
                "--no-loudness",
                "--no-scenes",
            ],
        );
        let rhythm = &answer["rhythm"];
        let tempo = rhythm["tempo"].as_f64().unwrap();
        assert!((tempo - 120.0).abs() <= 1.0, "{file}: {rhythm}");
        assert!(rhythm["confidence"].as_f64().unwrap() > 0.5, "{file}");
        assert_eq!(rhythm["meter"], 4, "{file}");
        assert_near(&times(&rhythm["beats"], "time"), &grid);
        let beats = rhythm["beats"].as_array().unwrap();
        assert_eq!(
            (beats[0]["bar"].as_u64(), beats[0]["position"].as_u64()),
            (Some(1), Some(1))
        );
        assert_eq!(
            (beats[5]["bar"].as_u64(), beats[5]["position"].as_u64()),
            (Some(2), Some(2))
        );
        assert!(beats[0]["strength"].as_f64().unwrap() > beats[1]["strength"].as_f64().unwrap());
        assert_near(&times(&rhythm["onsets"], "time"), &grid);
    }
    let said = text(
        &dir,
        &["analyze", "stereo.wav", "--no-silence", "--no-loudness"],
    );
    assert!(said.contains("tempo     120.0 BPM, confidence"), "{said}");
    assert!(
        said.contains("bars      4 beats a bar, first downbeat 0.50"),
        "{said}"
    );
    assert!(said.contains("beats     23 from 0.50"), "{said}");
    assert!(said.contains("... 7 more"), "{said}");
    assert!(!text(&dir, &["analyze", "stereo.wav", "--all", "--no-silence"]).contains("more"));
    // Skipped on request.
    let answer = ok(
        &dir,
        &["analyze", "stereo.wav", "--no-beats", "--no-silence"],
    );
    assert!(answer["rhythm"].is_null());
}

/// The clicks played three ways on the timeline.
const PROJECT: &str = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
  "assets": {"music": {"path": "clicks.wav"}},
  "markers": [{"id": "drop", "at": 5}],
  "tracks": [
    {"id": "m1", "kind": "audio", "clips": [
      {"id": "song", "asset": "music", "start": 2, "in": 3.25, "duration": 6}]},
    {"id": "m2", "kind": "audio", "clips": [
      {"id": "fast", "asset": "music", "start": 0, "in": 1, "duration": 2, "speed": 2},
      {"id": "back", "asset": "music", "start": 3, "in": 4.1, "duration": 2, "speed": -1}]}]}"#;

#[test]
fn beats_are_placed_where_each_clip_plays_them_and_kept() {
    let dir = workspace("beats-timeline");
    write_clicks(&dir.join("clicks.wav"), 48_000, 2, 12.0);
    std::fs::write(dir.join("p.json"), PROJECT).unwrap();
    // song plays the file from 3.25 at 2: its beat at 3.5 is at 2.25.
    let first = ok(&dir, &["beats", "p.json", "--clip", "song"]);
    assert_eq!(first["cached"], false);
    let expected: Vec<f64> = (0..12).map(|i| 2.25 + i as f64 * 0.5).collect();
    assert_near(&times(&first["beats"], "time"), &expected);
    assert_near(
        &times(&first["beats"], "source"),
        &expected.iter().map(|t| t + 1.25).collect::<Vec<_>>(),
    );
    assert_eq!(first["beats"][0]["number"], 7);
    assert_eq!(first["tempo"].as_f64().map(f64::round), Some(120.0));
    // Kept in .dukcut/beats: the second time it is not analyzed again.
    let kept: Vec<_> = std::fs::read_dir(dir.join(".dukcut/beats"))
        .unwrap()
        .collect();
    assert_eq!(kept.len(), 1);
    let again = ok(&dir, &["beats", "p.json", "--clip", "song"]);
    assert_eq!(again["cached"], true);
    assert_eq!(again["beats"], first["beats"]);

    // A range, with a marker.
    let ranged = ok(
        &dir,
        &[
            "beats",
            "p.json",
            "--clip",
            "song",
            "--range",
            "@drop:@drop+1.5",
        ],
    );
    assert_near(&times(&ranged["beats"], "time"), &[5.25, 5.75, 6.25]);
    // Bars: the louder clicks, 0.5, 2.5, 4.5 … of the file.
    let bars = ok(
        &dir,
        &["beats", "p.json", "--clip", "song", "--what", "bars"],
    );
    assert_near(&times(&bars["beats"], "time"), &[3.25, 5.25, 7.25]);
    assert_eq!(times(&bars["beats"], "number"), [3.0, 4.0, 5.0]);

    // Twice as fast: the file's 1.0, 1.5 … 4.5 at 0, 0.25 … 1.75.
    let fast = ok(&dir, &["beats", "p.json", "--clip", "fast"]);
    let expected: Vec<f64> = (0..8).map(|i| i as f64 * 0.25).collect();
    assert_near(&times(&fast["beats"], "time"), &expected);
    assert_eq!(fast["timeline_tempo"].as_f64().map(f64::round), Some(240.0));
    // Backwards from 6.1 down to 4.1: the file's 6.0 at 3.1, 5.5 at 3.6 …
    let back = ok(&dir, &["beats", "p.json", "--clip", "back"]);
    assert_near(&times(&back["beats"], "time"), &[3.1, 3.6, 4.1, 4.6]);
    assert_near(&times(&back["beats"], "source"), &[6.0, 5.5, 5.0, 4.5]);

    let said = text(&dir, &["beats", "p.json", "--clip", "song"]);
    assert!(
        said.starts_with("song  clicks.wav  tempo 120.0 BPM"),
        "{said}"
    );
    assert!(said.contains("(kept from before)"), "{said}");
    assert!(
        said.contains("\nbar 2           -        -    2.25"),
        "{said}"
    );
    let (code, answer) = run(&dir, &["beats", "p.json", "--clip", "nope"]);
    assert_eq!(code, 2, "{answer}");
}

/// Four shapes cut at 0.9, 2.1 and 3.4, and the clicks under them from 0.
const MONTAGE: &str = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
  "assets": {"music": {"path": "clicks.wav"}},
  "tracks": [
    {"id": "v1", "kind": "video", "clips": [
      {"id": "s1", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 0.9},
      {"id": "s2", "shape": {"size": [1, 1], "color": "#00ff00"}, "start": 0.9, "duration": 1.2},
      {"id": "s3", "shape": {"size": [1, 1], "color": "#0000ff"}, "start": 2.1, "duration": 1.3},
      {"id": "s4", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 3.4, "duration": 2.6}]},
    {"id": "m", "kind": "audio", "clips": [
      {"id": "song", "asset": "music", "start": 0, "duration": 6}]}]}"##;

fn layout(dir: &Path) -> Vec<(String, f64, f64)> {
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("p.json")).unwrap()).unwrap();
    project["tracks"][0]["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["start"].as_f64().unwrap(),
                c["duration"].as_f64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn snap_moves_cuts_onto_beats_and_mark_beats_names_them() {
    let dir = workspace("beats-edit");
    write_clicks(&dir.join("clicks.wav"), 48_000, 2, 12.0);
    std::fs::write(dir.join("p.json"), MONTAGE).unwrap();
    let answer = ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "snap", "track": "v1", "of": "song", "within": 0.15}"#,
        ],
    );
    // 0.9 -> 1.0, 2.1 -> 2.0 and 3.4 -> 3.5: the rolls keep the total.
    assert_eq!(
        layout(&dir),
        [
            ("s1".to_string(), 0.0, 1.0),
            ("s2".to_string(), 1.0, 1.0),
            ("s3".to_string(), 2.0, 1.5),
            ("s4".to_string(), 3.5, 2.5)
        ]
    );
    let notes: Vec<&str> = answer["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(
        notes.last(),
        Some(&"snap: 3 cuts moved, 0 stayed"),
        "{notes:?}"
    );
    ok(&dir, &["undo", "p.json"]);
    // The bars (0.5, 2.5, 4.5) are none within 0.15 of a cut.
    let answer = ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "snap", "track": "v1", "of": "song", "to": "bars", "within": 0.15}"#,
        ],
    );
    assert!(
        answer["notes"][0]
            .as_str()
            .unwrap()
            .contains("stays, no bar within 0.15s"),
        "{answer}"
    );

    // Bars as markers on the music clip, by default.
    let answer = ok(
        &dir,
        &["edit", "p.json", r#"{"op": "mark_beats", "clip": "song"}"#],
    );
    // Three are listed one by one.
    assert_eq!(answer["changes"].as_array().unwrap().len(), 3, "{answer}");
    let first = answer["changes"][0].as_str().unwrap();
    assert!(
        first.starts_with("+ marker bar_1 on clip song at 0.50"),
        "{first}"
    );
    let listed = ok(&dir, &["markers", "p.json"]);
    let ids: Vec<&str> = listed["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["bar_1", "bar_2", "bar_3"]);
    // Every beat: many markers, one line in describe and in the answer.
    let answer = ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "mark_beats", "clip": "song", "what": "beats"}"#,
        ],
    );
    let changes: Vec<&str> = answer["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(
        changes[0].starts_with("+ markers beat_1..beat_11 (11 markers) on clip song 0.50"),
        "{changes:?}"
    );
    let described = text(&dir, &["describe", "p.json"]);
    assert!(described.contains("\n  bar_1  0.50"), "{described}");
    assert!(!described.contains("beat_5"), "{described}");
    assert!(
        described.contains("  beat_1..beat_11  11 markers 0.50"),
        "{described}"
    );
    // Cut to them.
    ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "move_clip", "clip": "s4", "start": "@beat_8"}"#,
        ],
    );
    assert!((layout(&dir)[3].1 - 4.0).abs() < 0.02);
    // Again: replaced, not added twice.
    let answer = ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "mark_beats", "clip": "song", "what": "beats", "every": 2}"#,
        ],
    );
    let changes: Vec<&str> = answer["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert!(changes.contains(&"- 5 markers of clip song"), "{changes:?}");
    // A clip without music.
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "snap", "track": "v1", "of": "s1"}"#,
        ],
    );
    assert_eq!(code, 2);
    assert!(
        answer["issues"][0]["message"]
            .as_str()
            .unwrap()
            .contains("plays no media file"),
        "{answer}"
    );
}

#[test]
fn beat_markers_change_nothing_rendered() {
    let dir = workspace("beats-render");
    write_clicks(&dir.join("clicks.wav"), 48_000, 2, 12.0);
    std::fs::write(dir.join("p.json"), MONTAGE).unwrap();
    let render = |output: &str| ok(&dir, &["render", "p.json", "-o", output]);
    let first = render("one.mp4");
    assert!(first["encoded_frames"].as_i64().unwrap() > 0);
    ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "mark_beats", "clip": "song", "what": "beats"}"#,
        ],
    );
    ok(&dir, &["beats", "p.json", "--clip", "song"]);
    // Every piece is found in the cache: the keys did not change.
    let again = render("two.mp4");
    assert_eq!(again["encoded_frames"], 0, "{again}");
    assert_eq!(
        std::fs::read(dir.join("one.mp4")).unwrap(),
        std::fs::read(dir.join("two.mp4")).unwrap()
    );
}

/// A mono 48 kHz WAV file: a tone for 1 s, 2 s of silence, a tone for 1 s.
fn write_pause(path: &Path) {
    let rate = 48_000;
    let samples: Vec<i16> = (0..4 * rate)
        .map(|i| {
            let t = i as f64 / rate as f64;
            match (1.0..3.0).contains(&t) {
                true => 0,
                false => ((t * 440.0 * std::f64::consts::TAU).sin() * 0.5 * 32767.0) as i16,
            }
        })
        .collect();
    write_wav(path, rate, 1, &samples);
}

#[test]
fn cut_silences_cuts_the_pause_tried_first_with_dry_run() {
    let dir = workspace("silences-edit");
    write_pause(&dir.join("talk.wav"));
    std::fs::write(
        dir.join("p.json"),
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 20},
          "assets": {"talk": {"path": "talk.wav"}},
          "tracks": [{"id": "a1", "kind": "audio", "clips": [
            {"id": "talk", "asset": "talk", "start": 0, "duration": 4}]}]}"#,
    )
    .unwrap();
    let before = std::fs::read_to_string(dir.join("p.json")).unwrap();
    let op = r#"{"op": "cut_silences"}"#;
    let tried = ok(&dir, &["edit", "p.json", op, "--dry-run"]);
    assert_eq!(tried["saved"], false);
    assert_eq!(std::fs::read_to_string(dir.join("p.json")).unwrap(), before);
    let note = tried["notes"].as_array().unwrap().last().unwrap().clone();
    // 1-3 is silent: 0.15 s of it is left at each side.
    let cut: f64 = note
        .as_str()
        .unwrap()
        .strip_prefix("cut 1 silence, ")
        .and_then(|rest| rest.strip_suffix('s'))
        .unwrap_or_else(|| panic!("{note}"))
        .parse()
        .unwrap();
    assert!((1.6..=1.75).contains(&cut), "{note}");
    // Found once, kept beside the file.
    assert!(dir.join(".dukcut/analysis").is_dir());

    let applied = ok(&dir, &["edit", "p.json", op]);
    assert_eq!(applied["saved"], true);
    assert_eq!(applied["notes"].as_array().unwrap().last(), Some(&note));
    let seconds = applied["summary"]["duration"].as_f64().unwrap();
    assert!((seconds - (4.0 - cut)).abs() < 0.06, "{applied}");

    // Nothing left to cut: an invalid edit, nothing written.
    let after = std::fs::read_to_string(dir.join("p.json")).unwrap();
    let (code, answer) = run(&dir, &["edit", "p.json", op]);
    assert_eq!(code, 2, "{answer}");
    assert!(answer.to_string().contains("no silence to cut"), "{answer}");
    assert_eq!(std::fs::read_to_string(dir.join("p.json")).unwrap(), after);
}
