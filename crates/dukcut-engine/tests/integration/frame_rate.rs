//! Sources with a variable frame rate (frames at irregular times, as
//! screen recorders and phones write them): probed as such, shown frame by
//! frame from their own times (so picture keeps to the sound), copied only
//! where whole groups of frames fall on the output's frames, and reported
//! by `dukcut check`.
//!
//! Each source frame is a flat gray of its own, so the gray of an output
//! frame tells which source frame it shows.

use std::path::Path;

use dukcut_core::project::CheckRule;
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_media::VideoReader;
use dukcut_media::testing::{Tags, Video, write_video, write_video_at_times};

use crate::common;

use common::{options, workspace};

/// Ticks per second of the variable source.
const TICKS: i64 = 3000;

/// When each frame of the variable source starts: a second of 30 frames
/// (30 fps on average), the first and last ten every 1/30 s; of the ten
/// between them, five in a burst 1/300 s apart and five every 1/30 s after
/// a pause. Frame `n` is not the one on screen at `n / 30` s there, so a
/// reader that went by frame counts would show other frames.
fn times() -> Vec<i64> {
    let mut times: Vec<i64> = (0..10).map(|n| n * 100).collect();
    times.extend((0..5).map(|n| 1000 + n * 10));
    times.extend((5..10).map(|n| 1000 + n * 100));
    times.extend((0..10).map(|n| 2000 + n * 100));
    times
}

fn luma(n: u32) -> u8 {
    (20 + n * 7 % 200) as u8
}

fn video(frames: u32) -> Video<'static> {
    Video {
        encoder: "libx264",
        format: "yuv420p",
        width: 64,
        height: 36,
        frames,
        gop: 10,
        tags: Tags {
            matrix: Some("bt709"),
            range: Some("tv"),
            primaries: Some("bt709"),
            transfer: Some("bt709"),
        },
    }
}

fn gray(n: u32, frame: &mut dukcut_media::VideoFrame) {
    for (plane, value) in [(0, luma(n)), (1, 128), (2, 128)] {
        frame.data_mut(plane).fill(value);
    }
}

fn variable(path: &Path, ticks: i64, times: &[i64]) {
    let written = write_video_at_times(path, &video(0), ticks as i32, times, gray).unwrap();
    assert!(written, "libx264 is needed");
}

fn vfr(path: &Path) -> bool {
    dukcut_media::probe(path)
        .unwrap()
        .video
        .unwrap()
        .variable_frame_rate
}

#[test]
fn variable_sources_are_probed_as_such_and_rounded_ones_are_not() {
    let dir = workspace("frame-rate-probe");
    // MP4 lists every frame's time in its index; Matroska is read.
    for name in ["a.mp4", "a.mkv"] {
        variable(&dir.join(name), TICKS, &times());
        assert!(vfr(&dir.join(name)), "{name}");
    }
    // 29.97 fps, rounded to milliseconds in Matroska, and a constant 30.
    let ntsc: Vec<i64> = (0..60).map(|n| n * 1001).collect();
    for name in ["ntsc.mp4", "ntsc.mkv"] {
        variable(&dir.join(name), 30000, &ntsc);
        assert!(!vfr(&dir.join(name)), "{name}");
    }
    assert!(write_video(&dir.join("cfr.mp4"), &video(30), gray).unwrap());
    assert!(!vfr(&dir.join("cfr.mp4")));
}

#[test]
fn each_frame_is_shown_from_its_own_time() {
    let dir = workspace("frame-rate-render");
    let times = times();
    variable(&dir.join("vfr.mp4"), TICKS, &times);
    // Steady, in the same time base, so that both can be copied into one
    // file (their parameter sets match).
    let steady: Vec<i64> = (0..30).map(|n| n * 100).collect();
    variable(&dir.join("cfr.mp4"), TICKS, &steady);
    assert!(!vfr(&dir.join("cfr.mp4")));
    let project = dir.join("project.json");
    std::fs::write(
        &project,
        r#"{"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
            "assets": {"v": {"path": "vfr.mp4"}, "c": {"path": "cfr.mp4"}},
            "tracks": [{"id": "t", "kind": "video", "clips": [
                {"id": "plain", "asset": "v", "start": 0, "duration": 1},
                {"id": "steady", "asset": "c", "start": 1, "duration": 1},
                {"id": "back", "asset": "v", "start": 2, "duration": 1, "speed": -1},
                {"id": "slow", "asset": "v", "start": 3, "duration": 1, "in": 0.2, "speed": 0.5},
                {"id": "held", "asset": "v", "start": 4, "duration": 0.5, "in": 0.4, "speed": 0}]}]}"#,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&project).unwrap();

    let output = dir.join("out.mp4");
    let render = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let stats = dukcut_engine::render(&timeline, &output, &render).unwrap();
    // The steady source whole, and of the variable one in `plain` only the
    // groups of frames whose times are those of output frames: the first
    // and last ten.
    assert_eq!((stats.frames, stats.copied), (135, 50));

    // The frame on screen at a moment of the source is the last one
    // that starts at or before it.
    let shown = |at: dukcut_core::Time| {
        let tick =
            (at.0 as i128 * TICKS as i128 / dukcut_core::time::FLICKS_PER_SECOND as i128) as i64;
        times.partition_point(|&time| time <= tick).max(1) as u32 - 1
    };
    let mut reader = VideoReader::open(&output).unwrap();
    for clip in &timeline.tracks[0].clips {
        for frame in clip.start_frame..clip.end_frame {
            let expected = match clip.media().unwrap().asset.as_str() {
                "c" => (frame - clip.start_frame) as u32,
                _ => shown(clip.source_time(frame, timeline.fps)),
            };
            let picture = reader.frame_at(timeline.fps.frame_time(frame)).unwrap();
            let found = picture.data(0)[18 * picture.stride(0) + 32] as i32;
            assert!(
                (found - luma(expected) as i32).abs() <= 3,
                "clip {} frame {frame}: luma {found}, source frame {expected} has {}",
                clip.id,
                luma(expected)
            );
        }
    }

    // Reported for the clips that play it, not for the steady one or
    // the freeze frame, which shows one frame.
    let check = CheckOptions {
        pictures: false,
        audio: false,
        only: Some(vec![CheckRule::VariableFrameRate]),
        ..Default::default()
    };
    let findings = inspect(&timeline, &check).unwrap().findings;
    let clips: Vec<_> = findings
        .iter()
        .map(|f| f.clip.as_deref().unwrap())
        .collect();
    assert_eq!(clips, ["plain", "back", "slow"], "{findings:?}");
    assert!(
        findings[0].message.contains("asset v"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0].hint.contains("-fps_mode cfr -r 30"),
        "{}",
        findings[0].hint
    );
}
