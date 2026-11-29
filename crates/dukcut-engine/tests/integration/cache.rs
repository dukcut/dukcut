//! The piece cache: a second render reuses what did not change.

use crate::common;

use common::{media::make_clip, options, picture::middle_luma, workspace};
use dukcut_core::edit::{Op, apply};
use dukcut_engine::RenderOptions;
use dukcut_media::VideoReader;

#[test]
fn a_second_render_only_encodes_what_changed() {
    let dir = workspace("cache");
    make_clip(
        &dir.join("a.mp4"),
        30,
        300,
        &options(),
        |n| (20 + n / 2) as u8,
        |_| 0.5,
    );
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [
                {"id": "one", "asset": "a", "start": 0, "in": 0, "duration": 4},
                {"id": "two", "asset": "a", "start": 4, "in": 5, "duration": 5}]}]}"#,
    )
    .unwrap();
    let output = dir.join("out.mp4");
    // Encode everything so the numbers below do not depend on stream copy.
    let cached = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |options: &RenderOptions| {
        dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, options).unwrap()
    };

    let first = render(&cached);
    assert_eq!((first.frames, first.cached), (270, 0));
    let second = render(&cached);
    assert_eq!(
        (second.frames, second.cached),
        (270, 270),
        "nothing changed, nothing is encoded"
    );

    // Shorten the first clip: the second one only moves earlier.
    let mut project = dukcut_engine::read(&path).unwrap();
    let op: Op =
        serde_json::from_str(r#"{"op": "trim", "clip": "one", "tail": 0.5, "ripple": true}"#)
            .unwrap();
    apply(&mut project, &op).unwrap();
    std::fs::write(&path, project.to_json()).unwrap();
    let third = render(&cached);
    assert_eq!(third.frames, 255);
    assert_eq!(
        third.frames - third.cached,
        45,
        "only the shortened last piece of the first clip is encoded again"
    );
    // Clip two now starts at frame 105 and still shows source frame 150 there.
    let mut reader = VideoReader::open(&output).unwrap();
    for (frame, source) in [(0, 0), (104, 104), (105, 150), (254, 299)] {
        let found = middle_luma(&mut reader, frame);
        assert!(
            (found - (20 + source / 2)).abs() <= 1,
            "frame {frame}: luma {found}, expected source frame {source}"
        );
    }

    // Different encoder settings are different pieces.
    let other = RenderOptions {
        encode: dukcut_engine::EncodeOptions {
            crf: Some(20),
            ..options()
        },
        ..cached.clone()
    };
    assert_eq!(render(&other).cached, 0);
    // A source that changed on disk is noticed.
    make_clip(
        &dir.join("a.mp4"),
        30,
        300,
        &options(),
        |n| (60 + n / 2) as u8,
        |_| 0.5,
    );
    assert_eq!(render(&cached).cached, 0);

    // A limit of zero empties the cache after the render.
    render(&RenderOptions {
        cache_limit: 0,
        ..cached.clone()
    });
    assert_eq!(std::fs::read_dir(dir.join("cache")).unwrap().count(), 0);
    // Without a cache, nothing is left behind next to the output.
    render(&RenderOptions {
        cache: None,
        ..cached
    });
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy().contains(".parts"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

/// Writes `seconds` of silence where the render keeps the sound, encoded
/// as the render encodes it.
fn silence(path: &std::path::Path, seconds: f64) {
    let mut writer =
        dukcut_media::AudioWriter::create(path, 48_000, &dukcut_engine::EncodeOptions::default())
            .unwrap();
    writer
        .write(&vec![0.0; (seconds * 48_000.0) as usize * 2])
        .unwrap();
    writer.finish().unwrap();
}

/// The decoded sound of an MP4 file's bytes.
fn audio_of(bytes: &[u8], dir: &std::path::Path) -> Vec<f32> {
    let path = dir.join("decoded.mp4");
    std::fs::write(&path, bytes).unwrap();
    let mut reader =
        dukcut_media::AudioReader::open(&path, 48_000, dukcut_core::Time::ZERO).unwrap();
    let mut all = Vec::new();
    let mut chunk = vec![0f32; 9600];
    loop {
        let read = reader.read(&mut chunk).unwrap();
        all.extend_from_slice(&chunk[..read * 2]);
        if read < 4800 {
            return all;
        }
    }
}

#[test]
fn the_sound_is_encoded_again_only_when_something_audible_changes() {
    let dir = workspace("cache-sound");
    make_clip(
        &dir.join("a.mp4"),
        30,
        120,
        &options(),
        |n| (40 + n) as u8,
        |n| 0.2 + 0.6 * (n % 30) as f32 / 30.0,
    );
    let path = dir.join("project.json");
    let project = |gain: f64, caption: &str, marker: f64| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "loudness": -16}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "one", "asset": "a", "start": 0, "duration": 2, "gain_db": {gain}}},
                        {{"id": "two", "asset": "a", "start": 2, "in": 2, "duration": 2,
                          "markers": [{{"id": "here", "at": {marker}}}]}}]}},
                      {{"id": "t", "kind": "video", "clips": [
                        {{"id": "cap", "text": {{"content": "{caption}"}}, "start": 1, "duration": 1}}]}}]}}"#
            ),
        )
        .unwrap();
    };
    let output = dir.join("out.mp4");
    let cache = dir.join("cache");
    let _ = std::fs::remove_dir_all(&cache);
    let render = |cached: bool| {
        let options = RenderOptions {
            encode: options(),
            reencode_all: true,
            cache: cached.then(|| cache.clone()),
            ..Default::default()
        };
        dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, &options).unwrap();
        std::fs::read(&output).unwrap()
    };
    let kept = || -> Vec<std::path::PathBuf> {
        let mut found: Vec<_> = std::fs::read_dir(&cache)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.extension().is_some_and(|e| e == "m4a"))
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        found
    };

    project(0.0, "Hello", 0.5);
    let fresh = render(false);
    assert!(kept().is_empty(), "nothing is kept without a cache");
    assert_eq!(render(true), fresh, "keeping the sound changes nothing");
    assert_eq!(kept().len(), 1);
    assert_eq!(render(true), fresh, "the kept sound, byte for byte");
    let heard = audio_of(&fresh, &dir);
    assert!(heard.iter().any(|sample| sample.abs() > 0.1));
    // Copied in, the sound is what an audio-only render of it holds,
    // sample for sample, where it starts and how long it lasts included.
    let alone = dir.join("alone.m4a");
    dukcut_engine::render(
        &dukcut_engine::load(&path).unwrap(),
        &alone,
        &RenderOptions::default(),
    )
    .unwrap();
    assert_eq!(audio_of(&std::fs::read(&alone).unwrap(), &dir), heard);

    // What is kept is what plays, as long as nothing audible changes:
    // silence in its place is heard, through a caption and a marker that
    // changed.
    let file = kept().remove(0);
    silence(&file, 4.0);
    let silent = audio_of(&render(true), &dir);
    assert!(silent.iter().all(|sample| sample.abs() < 1e-3));
    project(0.0, "Goodbye", 0.7);
    let still = render(true);
    assert_eq!(
        kept(),
        std::slice::from_ref(&file),
        "the caption and the marker are not heard"
    );
    assert_eq!(audio_of(&still, &dir), silent, "the kept sound plays on");

    // A damaged one is encoded again.
    std::fs::write(&file, b"not a sound file").unwrap();
    project(0.0, "Hello", 0.5);
    assert_eq!(render(true), fresh, "damaged");

    // A gain is heard: encoded again, as a render without the cache does.
    project(-6.0, "Goodbye", 0.7);
    let louder = render(true);
    assert_eq!(kept().len(), 2);
    assert_eq!(louder, render(false));
    assert_ne!(audio_of(&louder, &dir), heard);
}
