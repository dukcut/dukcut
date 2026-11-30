//! Chapters and tags: written into the file from markers with a `chapter`
//! title and the project's `metadata`, when the file is put together, so
//! changing them re-encodes nothing.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::media::tone;
use common::{options, workspace};
use dukcut_core::edit::{Op, apply};
use dukcut_engine::RenderOptions;
use dukcut_media::{CopySource, Labels};

/// Three seconds at 10 fps, 64x36: red, then blue from 1.5 s, over a tone.
fn write(dir: &Path, extra: &str) -> PathBuf {
    tone(&dir.join("tone.wav"), 3.0, 440.0, |_| 0.1);
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 10}},
            "assets": {{"tone": {{"path": "tone.wav"}}}},
            "tracks": [
                {{"id": "v", "kind": "video", "clips": [
                    {{"id": "red", "start": 0, "duration": 1.5, "shape": {{"size": [1, 1], "color": "#ff0000"}}}},
                    {{"id": "blue", "start": 1.5, "duration": 1.5, "shape": {{"size": [1, 1], "color": "#0000ff"}}}}]}},
                {{"id": "music", "kind": "audio", "clips": [{{"id": "m", "asset": "tone", "start": 0, "duration": 3}}]}}
            ]{extra}}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

const LABELLED: &str = r#", "markers": [
        {"id": "one", "at": 1, "chapter": "Part one"},
        {"id": "two", "at": 2, "chapter": "Part two", "note": "tighten"},
        {"id": "plain", "at": 2.5, "note": "only a note"}],
    "metadata": {"title": "The film", "artist": "Someone", "comment": "About it"},
    "variants": {"vertical": {"width": 36, "height": 64}}"#;

/// The chapters as (start, end, title), seconds to the millisecond MP4
/// keeps them in.
fn chapters(labels: &Labels) -> Vec<(f64, f64, &str)> {
    let ms = |time: dukcut_core::Time| (time.as_secs_f64() * 1000.0).round() / 1000.0;
    (labels.chapters.iter())
        .map(|chapter| (ms(chapter.start), ms(chapter.end), chapter.title.as_str()))
        .collect()
}

fn tag<'l>(labels: &'l Labels, name: &str) -> Option<&'l str> {
    (labels.tags.iter())
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

#[test]
fn chapters_and_tags_reach_the_file_without_encoding_again() {
    let dir = workspace("chapters");
    let path = write(&dir, LABELLED);
    let cached = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |output: &Path, options: &RenderOptions| {
        let timeline = dukcut_engine::load(&path).unwrap();
        dukcut_engine::render(&timeline, output, options).unwrap()
    };
    let expected = [
        (0.0, 1.0, "Intro"),
        (1.0, 2.0, "Part one"),
        (2.0, 3.0, "Part two"),
    ];

    // Assembled from pieces (MP4), and in one pass (Matroska).
    let mp4 = dir.join("out.mp4");
    let first = render(&mp4, &cached);
    assert!(first.pieces > 1);
    let mkv = dir.join("out.mkv");
    render(&mkv, &cached);
    for output in [&mp4, &mkv] {
        let labels = dukcut_media::labels(output).unwrap();
        assert_eq!(chapters(&labels), expected, "{}", output.display());
        assert_eq!(tag(&labels, "title"), Some("The film"));
        assert_eq!(tag(&labels, "artist"), Some("Someone"));
        assert_eq!(tag(&labels, "comment"), Some("About it"));
        // Nothing the project does not say: no date, no copyright.
        assert_eq!(tag(&labels, "date"), None);
        assert_eq!(tag(&labels, "copyright"), None);
    }

    // A new chapter title and a new title re-encode no piece and no sound.
    let mut project = dukcut_engine::read(&path).unwrap();
    for op in [
        r#"{"op": "set_marker", "id": "one", "chapter": "The middle"}"#,
        r#"{"op": "set_project", "fields": {"metadata": {"title": "Renamed"}}}"#,
    ] {
        apply(&mut project, &serde_json::from_str::<Op>(op).unwrap()).unwrap();
    }
    std::fs::write(&path, project.to_json()).unwrap();
    let again = render(&mp4, &cached);
    assert_eq!((again.pieces, again.cached), (0, again.frames));
    assert_eq!(
        again.timings.audio,
        Duration::ZERO,
        "the sound is not mixed again"
    );
    let labels = dukcut_media::labels(&mp4).unwrap();
    assert_eq!(chapters(&labels)[1], (1.0, 2.0, "The middle"));
    assert_eq!(tag(&labels, "title"), Some("Renamed"));
    assert_eq!(tag(&labels, "artist"), None);

    // A range keeps the chapters it covers, from its own start.
    let ranged = dir.join("range.mp4");
    render(
        &ranged,
        &RenderOptions {
            frames: Some(15..25),
            ..cached.clone()
        },
    );
    let labels = dukcut_media::labels(&ranged).unwrap();
    assert_eq!(
        chapters(&labels),
        [(0.0, 0.5, "The middle"), (0.5, 1.0, "Part two")]
    );

    // A variant has the project's chapters.
    let vertical = dukcut_engine::load_variant(&path, Some("vertical")).unwrap();
    let whole = dukcut_engine::load(&path).unwrap();
    assert_eq!(
        dukcut_core::marker::chapters(&vertical, &(0..vertical.frames)),
        dukcut_core::marker::chapters(&whole, &(0..whole.frames))
    );
}

#[test]
fn a_project_without_chapters_or_tags_renders_the_same_bytes() {
    let dir = workspace("chapters_none");
    let render = |extra: &str, name: &str| {
        let path = write(&dir, extra);
        let output = dir.join(name);
        let options = RenderOptions {
            encode: options(),
            ..Default::default()
        };
        dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, &options).unwrap();
        output
    };
    // Markers that are only notes write nothing either.
    let bare = render("", "bare.mp4");
    let noted = render(
        r#", "markers": [{"id": "n", "at": 1, "note": "a note"}], "note": "draft""#,
        "noted.mp4",
    );
    assert_eq!(
        std::fs::read(&bare).unwrap(),
        std::fs::read(&noted).unwrap()
    );
    let labels = dukcut_media::labels(&bare).unwrap();
    assert!(labels.chapters.is_empty());
    let names: Vec<&str> = labels.tags.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "major_brand",
            "minor_version",
            "compatible_brands",
            "encoder"
        ],
        "only what FFmpeg writes of its own"
    );
    // With them, the pictures are the same packets.
    let labelled = render(LABELLED, "labelled.mp4");
    let packets = |path: &Path| {
        let mut source = CopySource::open(path).unwrap().unwrap();
        let mut packets = Vec::new();
        while let Some(packet) = source.next_packet().unwrap() {
            packets.push(packet.data().unwrap_or_default().to_vec());
        }
        packets
    };
    assert_eq!(packets(&bare), packets(&labelled));
}
