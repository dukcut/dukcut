//! `dukcut bench`: the standard project, and where a render says its time
//! went.

use std::time::Duration;

use dukcut_engine::{RenderOptions, RenderStats, bench};

use crate::common::{options, workspace};

/// Renders the standard project, made small, to a file of `extension`.
fn bench_standard(name: &str, extension: &str) -> (dukcut_core::Timeline, RenderStats) {
    let dir = workspace(name);
    let project = bench::standard_project(&dir, 160, 90).unwrap();
    let timeline = dukcut_engine::load(&project).unwrap();
    let render = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let output = dir.join(format!("out.{extension}"));
    let stats = dukcut_engine::render(&timeline, &output, &render).unwrap();
    (timeline, stats)
}

/// How many frames each clip was drawn on, by id.
fn drawn(timeline: &dukcut_core::Timeline, stats: &RenderStats) -> Vec<(String, i64)> {
    let mut drawn = Vec::new();
    for (track, times) in timeline.tracks.iter().zip(&stats.timings.clips) {
        for (clip, time) in track.clips.iter().zip(times) {
            if clip.changes_picture() {
                drawn.push((clip.id.clone(), time.frames));
            }
        }
    }
    drawn
}

#[test]
fn the_standard_project_renders_and_says_where_its_time_went() {
    let (timeline, stats) = bench_standard("bench_pieces", "mp4");
    assert_eq!((timeline.frames, stats.frames), (300, 300));
    // Every clip changes what it shows, so nothing is copied.
    assert_eq!(stats.copied, 0);
    let timings = &stats.timings;
    for (stage, time) in [
        ("decode", timings.decode),
        ("compose", timings.compose),
        ("encode", timings.encode),
        ("audio", timings.audio),
        ("assemble", timings.assemble),
    ] {
        assert!(time > Duration::ZERO, "no time spent in {stage}");
    }
    // A clip is drawn on its own frames and on the half second of the
    // dissolve on its other side.
    assert_eq!(
        drawn(&timeline, &stats),
        [
            ("graded".to_string(), 165),
            ("push_in".to_string(), 165),
            ("box".to_string(), 240),
        ]
    );
    // Drawing the clips is part of decoding and drawing the frames.
    let clips: Duration = timings.clips.iter().flatten().map(|clip| clip.time).sum();
    assert!(clips <= timings.decode + timings.compose);
}

#[test]
fn a_render_in_one_pass_times_its_stages_too() {
    let (timeline, stats) = bench_standard("bench_one_pass", "mkv");
    // Written in one pass: no workers, no pieces.
    assert_eq!((stats.workers, stats.pieces), (0, 0));
    let timings = &stats.timings;
    assert!(timings.decode > Duration::ZERO && timings.compose > Duration::ZERO);
    assert!(timings.encode > Duration::ZERO && timings.audio > Duration::ZERO);
    // Nothing is planned or put together from pieces.
    assert_eq!(
        (timings.prepare, timings.assemble),
        (Duration::ZERO, Duration::ZERO)
    );
    assert_eq!(drawn(&timeline, &stats)[2], ("box".to_string(), 240));
}

#[test]
fn the_background_is_timed_apart_from_the_clip_drawn_over_it() {
    // A background gradient that moves is drawn again on every frame, by
    // the first clip drawn: here a dot, which used to be blamed for it.
    let dir = workspace("bench_background");
    let project = dir.join("project.json");
    std::fs::write(
        &project,
        r##"{"version": 1, "output": {"width": 640, "height": 360, "fps": 10,
            "background": {"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 90}],
                "stops": ["#0f1029", "#2a1a5e", "#0c3b5e"]}},
            "tracks": [{"id": "d", "kind": "video", "clips": [
                {"id": "dot", "shape": {"size": [0.01, 0.01]}, "start": 0, "duration": 1}]}]}"##,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&project).unwrap();
    let render = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let stats = dukcut_engine::render(&timeline, &dir.join("out.mp4"), &render).unwrap();
    let timings = &stats.timings;
    let (dot, background) = (timings.clips[0][0], timings.background);
    assert_eq!((dot.frames, background.frames), (10, 10));
    // A whole 640×360 picture a frame against a dot a few pixels wide.
    assert!(dot.time < background.time, "{dot:?} {background:?}");
    assert!(dot.time + background.time <= timings.decode + timings.compose);
}
