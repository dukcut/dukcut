//! HEVC and AV1 rendered in pieces: encoded apart, cached, and joined by
//! copying their packets, as H.264 is.
//!
//! Each test renders five seconds of 64×64 frames whose brightness counts
//! the source frame, cut so the pieces have seams in the middle of a clip
//! and at the cut, then decodes the joined file frame by frame. Encoders
//! this build lacks are skipped, saying so.

use std::path::Path;

use dukcut_core::FrameRate;
use dukcut_core::edit::{Op, apply};
use dukcut_engine::{EncodeOptions, RenderOptions, VideoCodec};
use dukcut_media::{VideoReader, Writer};

use crate::common;

use common::{media::make_clip, options, workspace};

/// Source frame `n` (10 per second) has this brightness.
fn luma(n: i64) -> i32 {
    16 + 4 * n as i32
}

/// Every frame's middle luma, in order, decoding from the start.
fn lumas(path: &Path) -> Vec<i32> {
    let mut reader = VideoReader::open(path).unwrap();
    let mut found = Vec::new();
    while let Some((_, picture)) = reader.next_frame().unwrap() {
        found.push(picture.data(0)[32 * picture.stride(0) + 32] as i32);
    }
    found
}

fn joins(codec: VideoCodec, encoder: &str) {
    if codec.encoder() != Some(encoder) {
        eprintln!("SKIPPED: this FFmpeg build has no {encoder} encoder");
        return;
    }
    let dir = workspace(&format!("joins-{codec}"));
    // An H.264 source that could be stream-copied into an H.264 output.
    make_clip(
        &dir.join("a.mp4"),
        10,
        60,
        &options(),
        |n| luma(n as i64) as u8,
        |_| 0.5,
    );
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 64, "height": 64, "fps": 10},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [
                {"id": "v", "kind": "video", "clips": [
                    {"id": "one", "asset": "a", "start": 0, "in": 0, "duration": 2.5},
                    {"id": "two", "asset": "a", "start": 2.5, "in": 3, "duration": 2.5}]},
                {"id": "m", "kind": "audio", "clips": [
                    {"id": "s", "asset": "a", "start": 0, "in": 0, "duration": 4.5}]}]}"#,
    )
    .unwrap();
    let encode = EncodeOptions {
        codec: Some(codec),
        preset: Some("ultrafast".into()),
        ..Default::default()
    };
    let render = |output: &Path, workers, cache: bool| {
        let options = RenderOptions {
            encode: encode.clone(),
            workers: Some(workers),
            cache: cache.then(|| dir.join("cache")),
            ..Default::default()
        };
        dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), output, &options).unwrap()
    };

    // Pieces of 0..20, 20..25, 25..45 and 45..50, nothing copied from the
    // H.264 source.
    let joined = dir.join("joined.mp4");
    let stats = render(&joined, 4, true);
    assert_eq!(
        (stats.frames, stats.copied, stats.cached, stats.pieces),
        (50, 0, 0, 4)
    );
    let info = dukcut_media::probe(&joined).unwrap();
    assert_eq!(info.video.unwrap().codec, codec.name());
    assert_eq!(info.audio.unwrap().codec, "aac");

    // Every frame, in order, shows the source frame it should, and matches
    // the same project written in one pass (Matroska is not joined).
    let expected: Vec<i32> = (0..50)
        .map(|f| luma(if f < 25 { f } else { f + 5 }))
        .collect();
    let one_pass = dir.join("one-pass.mkv");
    assert_eq!(render(&one_pass, 4, false).pieces, 0);
    for (name, found) in [("joined", lumas(&joined)), ("one pass", lumas(&one_pass))] {
        assert_eq!(found.len(), 50, "{name}: frame count");
        for (frame, (found, expected)) in found.iter().zip(&expected).enumerate() {
            assert!(
                (found - expected).abs() <= 1,
                "{name} frame {frame}: luma {found}, expected {expected}"
            );
        }
    }
    // Seeking lands right just after each seam.
    let mut reader = VideoReader::open(&joined).unwrap();
    for frame in [21, 26, 46] {
        let picture = reader
            .frame_at(FrameRate::new(10, 1).frame_time(frame))
            .unwrap();
        let found = picture.data(0)[32 * picture.stride(0) + 32] as i32;
        assert!(
            (found - expected[frame as usize]).abs() <= 1,
            "seek to {frame}: luma {found}"
        );
    }

    // Pieces have the same bytes however they are shared out.
    let alone = dir.join("alone.mp4");
    render(&alone, 1, false);
    assert!(
        std::fs::read(&alone).unwrap() == std::fs::read(&joined).unwrap(),
        "one worker and four wrote different files"
    );

    // A ripple trim of the first clip re-encodes only its shortened piece.
    let mut project = dukcut_engine::read(&path).unwrap();
    let op: Op =
        serde_json::from_str(r#"{"op": "trim", "clip": "one", "tail": 0.3, "ripple": true}"#)
            .unwrap();
    apply(&mut project, &op).unwrap();
    std::fs::write(&path, project.to_json()).unwrap();
    let stats = render(&joined, 4, true);
    assert_eq!((stats.frames, stats.cached, stats.pieces), (47, 45, 1));
    let found = lumas(&joined);
    assert_eq!(found.len(), 47);
    for (frame, found) in found.iter().enumerate() {
        let frame = frame as i64;
        let expected = luma(if frame < 22 { frame } else { frame + 8 });
        assert!(
            (found - expected).abs() <= 1,
            "after the trim, frame {frame}: luma {found}, expected {expected}"
        );
    }

    // A piece encoded otherwise (here at another size) has another header,
    // and is refused rather than joined.
    let other = dir.join("other.mp4");
    let mut writer =
        Writer::create_piece(&other, 128, 64, FrameRate::new(10, 1), &encode, None).unwrap();
    for _ in 0..3 {
        writer
            .write_video(|[y, u, v], _| {
                y.fill(100);
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
    let target = Writer::create_for_copy(
        dir.join("target.mp4"),
        64,
        64,
        FrameRate::new(10, 1),
        None,
        &encode,
        &Default::default(),
        0,
        &Default::default(),
    )
    .unwrap();
    let piece = dukcut_media::CopySource::open_piece(&other).unwrap();
    let error = target.check_piece(&piece).unwrap_err().to_string();
    assert!(error.contains("header of its own"), "{error}");
}

#[test]
fn hevc_pieces_join_into_one_stream() {
    joins(VideoCodec::Hevc, "libx265");
}

#[test]
fn av1_pieces_join_into_one_stream() {
    joins(VideoCodec::Av1, "libsvtav1");
}

/// Writes a piece of `frames` grey frames.
fn piece(path: &Path, encode: &EncodeOptions, frames: usize) {
    let mut writer =
        Writer::create_piece(path, 64, 64, FrameRate::new(10, 1), encode, None).unwrap();
    for _ in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                y.fill(100);
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// x265 3.5 sets the decode times of a stream shorter than its reorder
/// delay from memory it never wrote, so a short piece would differ from
/// one render to the next, and could make the joined file undecodable.
#[test]
fn short_hevc_pieces_have_steady_decode_times() {
    if VideoCodec::Hevc.encoder() != Some("libx265") {
        eprintln!("SKIPPED: this FFmpeg build has no libx265 encoder");
        return;
    }
    let dir = workspace("joins-short-hevc");
    let encode = EncodeOptions {
        codec: Some(VideoCodec::Hevc),
        preset: Some("ultrafast".into()),
        threads: Some(1),
        ..Default::default()
    };
    for frames in 1..=3 {
        let path = dir.join(format!("{frames}.mp4"));
        piece(&path, &encode, frames);
        let mut source = dukcut_media::CopySource::open_piece(&path).unwrap();
        let mut found = Vec::new();
        while let Some(packet) = source.next_packet().unwrap() {
            found.push(packet.dts());
        }
        // Counted back from the start by x265's delay of two frames (MP4
        // counts 10 frames a second in 1/10240 s).
        let expected: Vec<_> = (0..frames as i64).map(|n| Some((n - 2) * 1024)).collect();
        assert_eq!(found, expected, "{frames} frames");
        let mut source = dukcut_media::CopySource::open_piece(&path).unwrap();
        assert!(source.lead(FrameRate::new(10, 1)).unwrap() <= 2);
    }
}

/// SVT-AV1 1.7 frees a table of its own, shared by the whole process,
/// whenever an encoder closes: encoders opened and closed on several
/// threads at once crashed the process until the writer took them in turn.
#[test]
fn av1_pieces_can_be_encoded_on_many_threads() {
    if VideoCodec::Av1.encoder() != Some("libsvtav1") {
        eprintln!("SKIPPED: this FFmpeg build has no libsvtav1 encoder");
        return;
    }
    let dir = workspace("joins-threads-av1");
    let encode = EncodeOptions {
        codec: Some(VideoCodec::Av1),
        preset: Some("ultrafast".into()),
        threads: Some(1),
        ..Default::default()
    };
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let (dir, encode) = (&dir, &encode);
            scope.spawn(move || {
                for round in 0..10 {
                    piece(&dir.join(format!("{thread}-{round}.mp4")), encode, 3);
                }
            });
        }
    });
}
