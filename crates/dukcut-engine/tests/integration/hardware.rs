//! Hardware video encoders, asked for with `RenderOptions::encoder`.
//!
//! Most machines that run these tests have no GPU, so what is tested
//! everywhere is the way back to software: `auto` with nothing to open
//! renders exactly what a plain render does, from the same cache. A real
//! hardware encode runs only where one opens, and says it was skipped
//! otherwise, as `formats.rs` does for codecs a build lacks.

use std::path::{Path, PathBuf};

use dukcut_core::Timeline;
use dukcut_engine::{EncoderChoice, HARDWARE, RenderOptions, VideoCodec};
use dukcut_media::{VideoReader, probe_hardware};

use crate::common;

use common::{media::make_clip, options, picture::middle_luma, workspace};

/// A second of a source clip that stream copy can take whole, then a card
/// that has to be encoded.
fn project(name: &str) -> (PathBuf, Timeline) {
    let dir = workspace(name);
    // Keyframes every 30 frames, so the first second is a whole group of
    // pictures that stream copy takes.
    let source = dukcut_engine::EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(
        &dir.join("a.mp4"),
        30,
        60,
        &source,
        |n| (40 + 2 * n) as u8,
        |_| 0.5,
    );
    std::fs::write(
        dir.join("project.json"),
        r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "a", "asset": "a", "start": 0, "in": 0, "duration": 1},
                {"id": "card", "start": 1, "duration": 0.5, "shape": {"size": [1, 1], "color": "#808080"}}]}]}"##,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    (dir, timeline)
}

fn render(
    timeline: &Timeline,
    output: &Path,
    options: &RenderOptions,
) -> dukcut_engine::RenderStats {
    dukcut_engine::render(timeline, output, options).unwrap()
}

/// The families whose H.264 encoder works here at the project's size.
fn opening() -> Vec<dukcut_engine::Hardware> {
    HARDWARE
        .into_iter()
        .filter(|h| probe_hardware(VideoCodec::H264, *h, 320, 180).is_ok())
        .collect()
}

#[test]
fn auto_without_hardware_renders_what_software_does_from_the_same_cache() {
    if !opening().is_empty() {
        eprintln!("SKIPPED: a hardware H.264 encoder opens here, so auto does not fall back");
        return;
    }
    let (dir, timeline) = project("hardware_fallback");
    let software = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let first = render(&timeline, &dir.join("software.mp4"), &software);
    assert_eq!(first.encoder, Some("libx264"));
    assert_eq!(first.encoder_note, None, "a plain render says nothing");
    assert!(first.copied > 0, "the source clip is copied");

    let auto = RenderOptions {
        encoder: EncoderChoice::Auto,
        ..software.clone()
    };
    let second = render(&timeline, &dir.join("auto.mp4"), &auto);
    assert_eq!(second.encoder, Some("libx264"));
    let note = second.encoder_note.unwrap();
    assert!(
        note.contains("no hardware encoder for h264 opened") && note.contains("libx264"),
        "{note}"
    );
    // The same pieces, found in the cache, copied beside the same packets.
    assert_eq!(second.copied, first.copied);
    assert_eq!(second.cached, first.frames - first.copied);
    assert_eq!(
        std::fs::read(dir.join("software.mp4")).unwrap(),
        std::fs::read(dir.join("auto.mp4")).unwrap()
    );

    // A family named outright is an error that says what this machine has.
    let named = RenderOptions {
        encoder: EncoderChoice::Hardware(dukcut_engine::Hardware::Nvenc),
        ..software
    };
    let error = dukcut_engine::render(&timeline, &dir.join("nvenc.mp4"), &named)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("--encoder nvenc cannot encode h264")
            && error.contains("no hardware encoder for h264 opens here"),
        "{error}"
    );
    assert!(!dir.join("nvenc.mp4").exists(), "nothing is written");
}

#[test]
fn a_hardware_encoder_that_opens_writes_the_whole_output_in_one_pass() {
    let families = opening();
    if families.is_empty() {
        eprintln!("SKIPPED: no hardware H.264 encoder opens on this machine");
        return;
    }
    let (dir, timeline) = project("hardware_encode");
    for hardware in families {
        let output = dir.join(format!("{hardware}.mp4"));
        let stats = render(
            &timeline,
            &output,
            &RenderOptions {
                encoder: EncoderChoice::Hardware(hardware),
                cache: Some(dir.join("cache")),
                ..Default::default()
            },
        );
        assert_eq!(stats.encoder, hardware.encoder(VideoCodec::H264));
        assert_eq!((stats.copied, stats.cached, stats.pieces), (0, 0, 0));
        assert!(stats.encoder_note.unwrap().contains("in hardware"));
        let mut reader = VideoReader::open(&output).unwrap();
        let mut count = 0;
        while reader.next_frame().unwrap().is_some() {
            count += 1;
        }
        assert_eq!(count, 45, "{hardware}");
        // The source's first frame is luma 40; the card is mid grey.
        let mut reader = VideoReader::open(&output).unwrap();
        let (first, last) = (middle_luma(&mut reader, 0), middle_luma(&mut reader, 44));
        assert!((first - 40).abs() <= 6, "{hardware}: {first}");
        assert!((last - 126).abs() <= 6, "{hardware}: {last}");
    }
}
