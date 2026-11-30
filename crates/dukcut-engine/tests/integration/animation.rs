//! Animated GIF, PNG and WebP, looping clips, and numbered image
//! sequences: each plays as video, frame by frame at its own times, with
//! its transparency.
//!
//! Pictures are 64×36 (shown at 320×180): the left half clear, the right
//! half a flat colour that changes from frame to frame, over a blue
//! background.

use std::path::{Path, PathBuf};

use dukcut_core::{Issue, Timeline};
use dukcut_engine::RenderOptions;
use dukcut_media::VideoFrame;
use dukcut_media::testing::{Tags, Video, write_animated_webp, write_video_at_times};

use crate::common::{self, options, workspace};

const RED: [i32; 3] = [255, 0, 0];
const GREEN: [i32; 3] = [0, 255, 0];
const WHITE: [i32; 3] = [255, 255, 255];
const BLUE: [i32; 3] = [0, 0, 255];
const COLOURS: [[i32; 3]; 3] = [RED, GREEN, WHITE];

/// RGBA of frame `n` with the colour `colour`: clear on the left half.
fn rgba(colour: [i32; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 * 36 * 4);
    for _y in 0..36 {
        for x in 0..64 {
            match x < 32 {
                true => out.extend([0, 0, 0, 0]),
                false => out.extend([colour[0] as u8, colour[1] as u8, colour[2] as u8, 255]),
            }
        }
    }
    out
}

/// Lasting 0.1, 0.3 and 0.3 s: 0.7 s in all.
const TIMES: [i64; 3] = [0, 10, 40];

/// The three frames as an animated GIF, or `false` without the encoder.
fn gif(path: &Path) -> bool {
    let video = Video {
        encoder: "gif",
        format: "pal8",
        width: 64,
        height: 36,
        frames: 3,
        gop: 1,
        tags: Tags::default(),
    };
    write_video_at_times(path, &video, 100, &TIMES, |n, frame: &mut VideoFrame| {
        // Entry 0 is clear, 1 the frame's colour (0xAARRGGBB, native order).
        let [r, g, b] = COLOURS[n as usize].map(|c| c as u32);
        // ffmpeg-next counts the palette as no plane of its own.
        let palette =
            unsafe { std::slice::from_raw_parts_mut((*frame.as_mut_ptr()).data[1], 1024) };
        palette.fill(0);
        palette[4..8].copy_from_slice(&(0xff00_0000 | r << 16 | g << 8 | b).to_ne_bytes());
        let stride = frame.stride(0);
        for y in 0..36 {
            for x in 0..64 {
                frame.data_mut(0)[y * stride + x] = (x >= 32) as u8;
            }
        }
    })
    .unwrap()
}

/// The three frames as an APNG, or `false` without the encoder.
fn apng(path: &Path) -> bool {
    let video = Video {
        encoder: "apng",
        format: "rgba",
        width: 64,
        height: 36,
        frames: 3,
        gop: 1,
        tags: Tags::default(),
    };
    write_video_at_times(path, &video, 100, &TIMES, |n, frame: &mut VideoFrame| {
        let picture = rgba(COLOURS[n as usize]);
        let stride = frame.stride(0);
        for y in 0..36 {
            frame.data_mut(0)[y * stride..][..64 * 4]
                .copy_from_slice(&picture[y * 64 * 4..][..64 * 4]);
        }
    })
    .unwrap()
}

fn webp(path: &Path) -> bool {
    let frames: Vec<(Vec<u8>, u32)> = COLOURS
        .iter()
        .zip([100, 300, 300])
        .map(|(&colour, millis)| (rgba(colour), millis))
        .collect();
    write_animated_webp(path, 64, 36, &frames).unwrap();
    true
}

/// Writes `project.json` at 30 fps on blue, with `assets` and `clips` on
/// one video track.
fn write(dir: &Path, assets: &str, clips: &str) -> PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#0000ff"}},
            "assets": {{{assets}}}, "tracks": [{{"id": "v", "kind": "video", "clips": [{clips}]}}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

fn load(dir: &Path, assets: &str, clips: &str) -> Result<Timeline, Vec<Issue>> {
    dukcut_engine::load(&write(dir, assets, clips))
}

fn codes(issues: &[Issue]) -> Vec<&str> {
    issues.iter().map(|issue| issue.code).collect()
}

/// The colour shown on the right half and on the left (clear) half.
fn halves(timeline: &Timeline, frame: i64) -> ([i32; 3], [i32; 3]) {
    (
        common::picture::colour_at(timeline, frame, 260, 90),
        common::picture::colour_at(timeline, frame, 60, 90),
    )
}

#[test]
fn animated_gif_png_and_webp_play_their_delays_with_alpha_and_loop() {
    let dir = workspace("animation-formats");
    let mut tried = 0;
    for (name, write) in [
        ("a.gif", gif as fn(&Path) -> bool),
        ("a.apng", apng),
        ("a.webp", webp),
    ] {
        if !write(&dir.join(name)) {
            eprintln!("skipped {name}: this FFmpeg cannot write it");
            continue;
        }
        tried += 1;
        let info = dukcut_media::probe(dir.join(name)).unwrap();
        let video = info.video.as_ref().unwrap();
        assert!(!info.still, "{name}");
        assert!(
            (info.duration.as_secs_f64() - 0.7).abs() < 0.011,
            "{name}: {}",
            info.duration
        );
        assert!(video.alpha, "{name}");
        // Timed frame by frame by design: not reported as a variable rate.
        assert!(!video.variable_frame_rate, "{name}");

        let asset = format!(r#""s": {{"path": "{name}"}}"#);
        // Two seconds of a 0.7 s animation read past its end, unless it loops.
        let issues = load(
            &dir,
            &asset,
            r#"{"id": "c", "asset": "s", "start": 0, "duration": 2}"#,
        )
        .unwrap_err();
        assert_eq!(codes(&issues), ["source_overrun"], "{name}");
        let timeline = load(
            &dir,
            &asset,
            r#"{"id": "c", "asset": "s", "start": 0, "duration": 2, "loop": true}"#,
        )
        .unwrap();
        // Output frame, and the animation's frame it shows: 0.1 s red,
        // 0.3 s green, 0.3 s white, then again from red.
        for (frame, shown) in [
            (1, 0),
            (6, 1),
            (15, 2),
            (22, 0),
            (27, 1),
            (43, 0),
            (55, 2),
            (59, 2),
        ] {
            let (right, left) = halves(&timeline, frame);
            common::picture::assert_near(right, COLOURS[shown], &format!("{name} frame {frame}"));
            common::picture::assert_near(left, BLUE, &format!("{name} frame {frame}, clear half"));
        }
        let described = dukcut_core::describe::clip(&timeline, "c").unwrap();
        assert!(described.contains("looped"), "{described}");
    }
    assert!(tried >= 2, "the WebP and at least the GIF are written");

    // One frame is a still picture, which lasts as long as its clip.
    let video = Video {
        encoder: "gif",
        format: "pal8",
        width: 64,
        height: 36,
        frames: 1,
        gop: 1,
        tags: Tags::default(),
    };
    if write_video_at_times(&dir.join("one.gif"), &video, 100, &[0], |_, _| {}).unwrap() {
        assert!(dukcut_media::probe(dir.join("one.gif")).unwrap().still);
    }

    // A file that says it is an animated WebP but holds none.
    let mut broken = std::fs::read(dir.join("a.webp")).unwrap();
    broken.truncate(40);
    std::fs::write(dir.join("broken.webp"), broken).unwrap();
    let issues = load(
        &dir,
        r#""s": {"path": "broken.webp"}"#,
        r#"{"id": "c", "asset": "s", "start": 0, "duration": 1}"#,
    )
    .unwrap_err();
    assert_eq!(codes(&issues), ["animation_undecodable"]);
    assert!(issues[0].hint.is_some());
}

#[test]
fn a_looping_video_repeats_silently_forwards_and_backwards_and_is_never_copied() {
    let dir = workspace("animation-loop");
    // 1 s at 30 fps: frame n has luma 20 + 6n, with a tone.
    common::media::make_source(&dir.join("a.mp4"), 30, 30, 20, 6);
    let path = common::project::write_with_compositions(
        &dir,
        "",
        r#"{"id": "v", "kind": "video", "clips": [
            {"id": "on", "asset": "a", "start": 0, "duration": 2.5, "loop": true},
            {"id": "back", "asset": "a", "start": 2.5, "duration": 2, "speed": -1, "loop": true}]}"#,
    );
    let json = std::fs::read_to_string(&path).unwrap().replace(
        r#""compositions": {}"#,
        r#""assets": {"a": {"path": "a.mp4"}}"#,
    );
    std::fs::write(&path, json).unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();
    assert!(
        timeline.tracks[0]
            .clips
            .iter()
            .all(|clip| !clip.plays_audio())
    );

    let output = dir.join("out.mp4");
    let stats = dukcut_engine::render(
        &timeline,
        &output,
        &RenderOptions {
            encode: options(),
            cache: Some(dir.join(".dukcut/cache")),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(stats.copied, 0, "no run of packets shows the jump back");
    let mut reader = dukcut_media::VideoReader::open(&output).unwrap();
    // Forwards, frame f shows source frame f mod 30; backwards, from the
    // top of its 2 s down, source frame 29 - (f mod 30).
    let mut expected: Vec<(i64, i64)> = [0, 29, 30, 44, 74].map(|f| (f, f % 30)).to_vec();
    expected.extend([0, 15, 29, 30, 59].map(|f| (75 + f, 29 - f % 30)));
    for (frame, source) in expected {
        let found = common::picture::middle_luma(&mut reader, frame);
        assert!(
            (found - (20 + 6 * source as i32)).abs() <= 2,
            "frame {frame}: luma {found}, expected source frame {source}"
        );
    }
    assert!(
        dukcut_media::probe(&output).unwrap().audio.is_none(),
        "a loop is silent"
    );

    // Only moving pictures loop.
    let issues = load(
        &dir,
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "t", "text": {"content": "hi"}, "start": 0, "duration": 1, "loop": true},
           {"id": "late", "asset": "a", "start": 1, "in": 1.5, "duration": 1, "loop": true}"#,
    )
    .unwrap_err();
    assert_eq!(codes(&issues), ["invalid_value", "invalid_value"]);
    assert!(issues.iter().all(|issue| issue.path.ends_with("/loop")));
}

/// Writes frame `colour` of a sequence as `path`, `width` wide.
fn png(path: &Path, colour: [i32; 3], width: u32) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, width, 36);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut picture = rgba(colour);
    if width != 64 {
        picture = vec![255; width as usize * 36 * 4];
    }
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&picture)
        .unwrap();
}

#[test]
fn an_image_sequence_plays_at_its_rate_and_renders_again_when_a_frame_changes() {
    let dir = workspace("animation-sequence");
    std::fs::create_dir(dir.join("seq")).unwrap();
    // Files 3 to 6: red, green, white, red.
    for (n, colour) in [RED, GREEN, WHITE, RED].into_iter().enumerate() {
        png(&dir.join(format!("seq/s_{:04}.png", n + 3)), colour, 64);
    }
    let info = dukcut_media::probe(dir.join("seq/s_%04d.png")).unwrap();
    let sequence = info.sequence.as_ref().unwrap();
    assert_eq!((sequence.first, sequence.frames, info.still), (3, 4, false));
    assert!(info.video.as_ref().unwrap().alpha);

    // At 10 fps each file is 3 output frames, and the four last 0.4 s.
    let asset = r#""s": {"path": "seq/s_%04d.png", "fps": 10}"#;
    let clip = r#"{"id": "c", "asset": "s", "start": 0, "duration": 0.4}"#;
    let timeline = load(&dir, asset, clip).unwrap();
    for (frame, colour) in [(0, RED), (4, GREEN), (7, WHITE), (11, RED)] {
        let (right, left) = halves(&timeline, frame);
        common::picture::assert_near(right, colour, &format!("frame {frame}"));
        common::picture::assert_near(left, BLUE, &format!("frame {frame}, clear half"));
    }
    let long = r#"{"id": "c", "asset": "s", "start": 0, "duration": 0.5}"#;
    assert_eq!(
        codes(&load(&dir, asset, long).unwrap_err()),
        ["source_overrun"]
    );

    let render = || {
        let timeline = load(&dir, asset, clip).unwrap();
        let options = RenderOptions {
            encode: options(),
            cache: Some(dir.join(".dukcut/cache")),
            ..Default::default()
        };
        dukcut_engine::render(&timeline, &dir.join("out.mp4"), &options).unwrap()
    };
    assert_eq!(render().cached, 0);
    assert_eq!(render().cached, 12, "nothing changed");
    // Replacing one file renders again.
    std::thread::sleep(std::time::Duration::from_millis(20));
    png(&dir.join("seq/s_0004.png"), WHITE, 64);
    assert_eq!(render().cached, 0, "a frame changed");
    let timeline = load(&dir, asset, clip).unwrap();
    common::picture::assert_near(halves(&timeline, 4).0, WHITE, "the new frame");

    // A frame of another size, and a missing one, are named.
    png(&dir.join("seq/s_0007.png"), WHITE, 32);
    let issues = load(&dir, asset, clip).unwrap_err();
    assert_eq!(codes(&issues), ["sequence_unreadable"]);
    assert!(
        issues[0].message.contains("s_0007.png"),
        "{}",
        issues[0].message
    );
    std::fs::remove_file(dir.join("seq/s_0005.png")).unwrap();
    let issues = load(&dir, asset, clip).unwrap_err();
    assert_eq!(codes(&issues), ["sequence_gap"]);
    assert_eq!(issues[0].path, "/assets/s/path");
    assert!(
        issues[0].message.contains("s_0005.png is missing"),
        "{}",
        issues[0].message
    );
    assert!(issues[0].hint.is_some());

    // fps is for sequences only.
    let issues = load(&dir, r#""s": {"path": "seq/s_0003.png", "fps": 10}"#, clip).unwrap_err();
    assert_eq!(codes(&issues), ["invalid_value"]);
    assert_eq!(issues[0].path, "/assets/s/fps");
}
