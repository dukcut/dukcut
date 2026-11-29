//! Clips with `frames: flow`: a moving square, slowed down, shows once
//! and moves on evenly between source frames, where `blend` shows two
//! faded copies; frames on source frames, fast motion and transparency
//! are as `blend` draws them; and the pictures are the same however a
//! render is split, from the cache or not.

use crate::common;

use std::path::Path;

use common::{options, project::load_at_fps, workspace};
use dukcut_core::{FrameRate, Time, Timeline};
use dukcut_engine::image::Image;
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{VideoReader, Writer};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
/// The square: its side, where it starts, and how far it moves on each
/// source frame.
const SIDE: u32 = 40;
const START: (u32, u32) = (40, 70);
const STEP: u32 = 8;
/// Luma above which a pixel is the square's: the square is 175 to 226,
/// the background 16 to 117, so a half-faded copy of the square is under.
const BRIGHT: u8 = 150;

/// The same pseudo-random byte for the same arguments.
fn noise(x: u32, y: u32, salt: u32) -> u32 {
    let mut z = (x as u64) << 32 ^ (y as u64) << 8 ^ salt as u64;
    z = z.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (z >> 56) as u32
}

/// Luma of source frame `n` at `(x, y)`: a still background with detail
/// at several scales, and a textured square moving right.
fn luma(n: u32, x: u32, y: u32) -> u8 {
    let left = START.0 + STEP * n;
    if (left..left + SIDE).contains(&x) && (START.1..START.1 + SIDE).contains(&y) {
        let (sx, sy) = (x - left, y - START.1);
        return tile(sx, sy);
    }
    ground(x, y)
}

/// The square's luma at `(x, y)` of its own.
fn tile(x: u32, y: u32) -> u8 {
    (175 + noise(x / 2, y / 2, 9) / 5) as u8
}

/// The background's luma.
fn ground(x: u32, y: u32) -> u8 {
    (16 + noise(x / 16, y / 16, 1) / 4 + noise(x / 4, y / 4, 2) / 8 + noise(x, y, 3) / 32) as u8
}

/// A silent source at `fps` of `frames` frames of [`luma`].
fn make_square(path: &Path, fps: FrameRate, frames: u32) {
    let mut writer = Writer::create(path, WIDTH, HEIGHT, fps, None, &options()).unwrap();
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                for (i, value) in y.iter_mut().enumerate() {
                    *value = luma(n, i as u32 % WIDTH, i as u32 / WIDTH);
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// The luma of an R'G'B' pixel of a gray picture.
fn gray(image: &Image, x: u32, y: u32) -> u8 {
    image.pixel(x, y)[1]
}

/// Where the square is in a picture: the mean column of its pixels, and
/// how many there are (`SIDE²` when it shows once, whole).
fn square(image: &Image) -> (f64, usize) {
    let (mut sum, mut count) = (0u64, 0usize);
    for y in START.1 - 5..START.1 + SIDE + 5 {
        for x in 0..WIDTH {
            if gray(image, x, y) > BRIGHT {
                sum += x as u64;
                count += 1;
            }
        }
    }
    (sum as f64 / count.max(1) as f64, count)
}

/// Where the square's mean column is at source time `time`, `period` a
/// source frame long.
fn expected(time: Time, period: Time) -> f64 {
    let frames = time.0 as f64 / period.0 as f64;
    START.0 as f64 + (SIDE as f64 - 1.0) / 2.0 + STEP as f64 * frames
}

/// How far, on average, the luma of the rows around the square in
/// `image` is from the picture with the square at column `left`.
fn off(image: &Image, left: u32) -> f64 {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in START.1 - 4..START.1 + SIDE + 4 {
        for x in 0..WIDTH {
            let want =
                match (left..left + SIDE).contains(&x) && (START.1..START.1 + SIDE).contains(&y) {
                    true => tile(x - left, y - START.1) as f64,
                    false => ground(x, y) as f64,
                };
            let found = 16.0 + gray(image, x, y) as f64 * 219.0 / 255.0;
            sum += (found - want).abs();
            count += 1.0;
        }
    }
    sum / count
}

fn draw(timeline: &Timeline, frame: i64) -> Image {
    stills::frame(timeline, frame, None).unwrap()
}

/// Checks that each output frame of clip `index` on the first track shows
/// the square once, whole, where its source time puts it.
#[track_caller]
fn assert_follows(
    timeline: &Timeline,
    index: usize,
    frames: std::ops::Range<i64>,
    period: Time,
    what: &str,
) {
    let clip = &timeline.tracks[0].clips[index];
    for n in frames {
        let (at, count) = square(&draw(timeline, n));
        let want = expected(clip.source_frame_span(n, timeline.fps).0, period);
        assert!(
            (at - want).abs() < 0.75,
            "{what}: frame {n} shows the square at {at:.2}, expected {want:.2}"
        );
        let whole = (SIDE * SIDE) as f64;
        assert!(
            (count as f64 - whole).abs() < whole * 0.08,
            "{what}: frame {n} shows {count} pixels of the square, not {whole}"
        );
    }
}

fn tracks(clips: &str) -> String {
    format!(r#"{{"id": "v", "kind": "video", "clips": [{clips}]}}"#)
}

#[test]
fn slow_motion_moves_the_square_on_evenly_and_shows_it_once() {
    let dir = workspace("flow-slow");
    let fps = FrameRate::new(30, 1);
    make_square(&dir.join("a.mp4"), fps, 24);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let clips = |frames: &str| {
        tracks(&format!(
            r#"{{"id": "half", "asset": "a", "start": 0, "duration": 1, "speed": 0.5{frames}}},
               {{"id": "quarter", "asset": "a", "start": 1, "in": 0.5, "duration": 1, "speed": 0.25{frames}}}"#
        ))
    };
    let flow = load_at_fps(&dir, "30", assets, &clips(r#", "frames": "flow""#));
    let period = fps.frame_time(1);
    assert_follows(&flow, 0, 0..30, period, "half");
    assert_follows(&flow, 1, 30..60, period, "quarter");
    // Moments on source frames are those frames as they are; halfway
    // between them, the cross-fade shows the square twice, faded where the
    // copies do not overlap.
    let nearest = load_at_fps(&dir, "30", assets, &clips(""));
    let blend = load_at_fps(&dir, "30", assets, &clips(r#", "frames": "blend""#));
    let (mut on, mut halfway) = (0, 0);
    for n in 0..60 {
        let clip = &flow.tracks[0].clips[(n >= 30) as usize];
        let into = clip.source_frame_span(n, fps).0.0 % period.0;
        if into == 0 {
            on += 1;
            assert!(
                draw(&flow, n).pixels == draw(&nearest, n).pixels,
                "frame {n}"
            );
        } else if into == period.0 / 2 {
            halfway += 1;
            // Halfway, the square is a whole number of pixels along: the
            // picture is known exactly.
            let left =
                expected(clip.source_frame_span(n, fps).0, period) - (SIDE as f64 - 1.0) / 2.0;
            let [flowed, faded] =
                [&flow, &blend].map(|timeline| off(&draw(timeline, n), left as u32));
            assert!(
                flowed < 2.0 && flowed * 4.0 < faded,
                "frame {n}: flow is {flowed:.2} off, blend {faded:.2}"
            );
        }
    }
    assert_eq!((on, halfway), (15 + 8, 15 + 7));
}

#[test]
fn fast_motion_and_frames_on_source_frames_are_as_blend_draws_them() {
    let dir = workspace("flow-fast");
    let fps = FrameRate::new(30, 1);
    make_square(&dir.join("a.mp4"), fps, 24);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let clips = |frames: &str| {
        tracks(&format!(
            r#"{{"id": "fast", "asset": "a", "start": 0, "duration": 0.25, "speed": 2.5{frames}}},
               {{"id": "plain", "asset": "a", "start": 0.25, "in": 0.1, "duration": 0.25{frames}}}"#
        ))
    };
    let flow = load_at_fps(&dir, "30", assets, &clips(r#", "frames": "flow""#));
    let blend = load_at_fps(&dir, "30", assets, &clips(r#", "frames": "blend""#));
    for n in 0..flow.frames {
        assert!(draw(&flow, n).pixels == draw(&blend, n).pixels, "frame {n}");
    }
}

#[test]
fn backwards_the_pictures_are_those_forwards_in_reverse() {
    let dir = workspace("flow-backwards");
    let fps = FrameRate::new(30, 1);
    make_square(&dir.join("a.mp4"), fps, 24);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let timeline = load_at_fps(
        &dir,
        "30",
        assets,
        &tracks(
            r#"{"id": "on", "asset": "a", "start": 0, "in": 0.1, "duration": 1, "speed": 0.5, "frames": "flow"},
               {"id": "back", "asset": "a", "start": 1, "in": 0.1, "duration": 1, "speed": -0.5, "frames": "flow"}"#,
        ),
    );
    let period = fps.frame_time(1);
    assert_follows(&timeline, 1, 30..60, period, "backwards");
    // A moment the backward clip shows is the same picture, to the bit,
    // as the forward clip's at that moment: the same two source frames,
    // the same weights.
    let [on, back] = [0, 1].map(|i| &timeline.tracks[0].clips[i]);
    let mut matched = 0;
    for n in 30..60 {
        let moment = back.source_frame_span(n, fps).0;
        let Some(m) = (0..30).find(|&m| on.source_frame_span(m, fps).0 == moment) else {
            continue;
        };
        matched += 1;
        assert!(
            draw(&timeline, n).pixels == draw(&timeline, m).pixels,
            "frame {n} and {m}"
        );
    }
    assert!(matched >= 25, "{matched} moments in common");
}

#[test]
fn a_ramp_through_slow_speeds_follows_the_square() {
    let dir = workspace("flow-ramp");
    let fps = FrameRate::new(30, 1);
    make_square(&dir.join("a.mp4"), fps, 24);
    let timeline = load_at_fps(
        &dir,
        "30",
        r#""a": {"path": "a.mp4"}"#,
        &tracks(
            r#"{"id": "ramp", "asset": "a", "start": 0, "duration": 2, "frames": "flow",
                "speed": [{"t": 0, "v": 1}, {"t": 0.6, "v": 0.2}, {"t": 1.4, "v": 0.2}, {"t": 2, "v": 0.6}]}"#,
        ),
    );
    assert_follows(&timeline, 0, 0..timeline.frames, fps.frame_time(1), "ramp");
}

#[test]
fn a_source_with_fewer_frames_per_second_is_filled_in_by_its_motion() {
    let dir = workspace("flow-24");
    make_square(&dir.join("a.mp4"), FrameRate::new(24, 1), 24);
    let timeline = load_at_fps(
        &dir,
        "30",
        r#""a": {"path": "a.mp4"}"#,
        &tracks(r#"{"id": "film", "asset": "a", "start": 0, "duration": 0.9, "frames": "flow"}"#),
    );
    // Four output frames out of five fall between source frames.
    assert_follows(
        &timeline,
        0,
        0..27,
        FrameRate::new(24, 1).frame_time(1),
        "24 to 30",
    );
}

#[test]
fn transparency_is_cross_faded_as_blend_does() {
    use dukcut_media::testing::{Tags, Video, write_video};
    let dir = workspace("flow-alpha");
    let video = Video {
        encoder: "ffv1",
        format: "yuva420p",
        width: WIDTH,
        height: HEIGHT,
        frames: 12,
        gop: 1,
        tags: Tags::default(),
    };
    let written = write_video(&dir.join("a.mkv"), &video, |n, frame| {
        for plane in 0..4 {
            let stride = frame.stride(plane);
            let (w, h) = match plane {
                1 | 2 => (WIDTH / 2, HEIGHT / 2),
                _ => (WIDTH, HEIGHT),
            };
            let data = frame.data_mut(plane);
            for y in 0..h {
                for x in 0..w {
                    data[y as usize * stride + x as usize] = match plane {
                        0 => luma(n, x, y),
                        3 => 180,
                        _ => 128,
                    };
                }
            }
        }
    })
    .unwrap();
    if !written {
        eprintln!("skipped: this FFmpeg cannot encode FFV1");
        return;
    }
    let clip = |frames: &str| {
        tracks(&format!(
            r#"{{"id": "see", "asset": "a", "start": 0, "duration": 0.5, "speed": 0.25{frames}}}"#
        ))
    };
    let assets = r#""a": {"path": "a.mkv"}"#;
    let flow = load_at_fps(&dir, "30", assets, &clip(r#", "frames": "flow""#));
    let blend = load_at_fps(&dir, "30", assets, &clip(r#", "frames": "blend""#));
    for n in 0..flow.frames {
        assert!(draw(&flow, n).pixels == draw(&blend, n).pixels, "frame {n}");
    }
}

#[test]
fn inside_a_composition_and_a_transition_the_clips_follow_their_motion() {
    let dir = workspace("flow-nested");
    let fps = FrameRate::new(30, 1);
    make_square(&dir.join("a.mp4"), fps, 24);
    let json = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
        "assets": {"a": {"path": "a.mp4"}},
        "compositions": {"slow": {"tracks": [{"id": "inner", "kind": "video", "clips": [
            {"id": "x", "asset": "a", "start": 0, "duration": 1, "speed": 0.5, "frames": "flow"}]}]}},
        "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "direct", "asset": "a", "start": 0, "duration": 1, "speed": 0.5, "frames": "flow"},
            {"id": "after", "asset": "a", "start": 1, "in": 0.2, "duration": 1, "speed": 0.25, "frames": "flow",
             "transition": {"kind": "dissolve", "duration": 0.4}},
            {"id": "nested", "composition": "slow", "start": 2, "duration": 1}]}]}"#;
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();
    // The composition shows what the clip shows on its own, before the
    // dissolve.
    for n in 0..24 {
        assert!(
            draw(&timeline, n).pixels == draw(&timeline, n + 60).pixels,
            "frame {n}"
        );
    }
    // Through the dissolve, each side is its own moment of the square,
    // whole: where the two squares overlap, the picture is the square.
    let [direct, after] = [0, 1].map(|i| &timeline.tracks[0].clips[i]);
    let period = fps.frame_time(1);
    for n in 24..36 {
        let image = draw(&timeline, n);
        let [one, two] =
            [direct, after].map(|clip| expected(clip.source_frame_span(n, fps).0, period));
        let (left, right) = (one.max(two), one.min(two) + SIDE as f64 - 1.0);
        let y = START.1 + SIDE / 2;
        for x in (left - (SIDE as f64 - 1.0) / 2.0).ceil() as u32 + 1
            ..(right - (SIDE as f64 - 1.0) / 2.0) as u32
        {
            assert!(gray(&image, x, y) > BRIGHT, "frame {n}: ({x}, {y})");
        }
    }
}

/// Decodes every frame of a rendered file.
fn decoded(path: &Path, fps: FrameRate, count: i64) -> Vec<Vec<u8>> {
    let mut reader = VideoReader::open(path).unwrap();
    (0..count)
        .map(|n| {
            let picture = reader.frame_at(fps.frame_time(n)).unwrap();
            let stride = picture.stride(0);
            (0..HEIGHT as usize)
                .flat_map(|y| picture.data(0)[y * stride..][..WIDTH as usize].to_vec())
                .collect()
        })
        .collect()
}

#[test]
fn ranges_pieces_and_the_cache_give_the_same_pictures() {
    let dir = workspace("flow-pieces");
    let fps = FrameRate::new(30, 1);
    make_square(&dir.join("a.mp4"), fps, 24);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let clips = |frames: &str| {
        tracks(&format!(
            r#"{{"id": "slow", "asset": "a", "start": 0, "in": 0.05, "duration": 2.5, "speed": 0.25{frames}}},
               {{"id": "back", "asset": "a", "start": 2.5, "in": 0.1, "duration": 1.5, "speed": -0.4{frames}}}"#
        ))
    };
    let timeline = load_at_fps(&dir, "30", assets, &clips(r#", "frames": "flow""#));
    let cache = dir.join("cache");
    // Lossless, so pictures compare to the bit.
    let encode = dukcut_engine::EncodeOptions {
        crf: Some(0),
        ..options()
    };
    let render = |timeline: &Timeline,
                  name: &str,
                  frames: Option<std::ops::Range<i64>>,
                  cache: Option<&Path>| {
        let options = RenderOptions {
            encode: encode.clone(),
            frames: frames.clone(),
            cache: cache.map(Path::to_path_buf),
            ..Default::default()
        };
        let output = dir.join(name);
        let stats = dukcut_engine::render(timeline, &output, &options).unwrap();
        let count = frames.map_or(timeline.frames, |range| range.end - range.start);
        (stats, decoded(&output, fps, count))
    };
    let (first, full) = render(&timeline, "full.mp4", None, Some(&cache));
    assert_eq!(first.cached, 0);
    let (second, again) = render(&timeline, "again.mp4", None, Some(&cache));
    assert_eq!(
        second.cached, timeline.frames,
        "a second render is all from the cache"
    );
    assert!(again == full);
    for range in [7..23, 59..61, 70..110] {
        let (_, part) = render(&timeline, "part.mp4", Some(range.clone()), None);
        assert!(
            part[..] == full[range.start as usize..range.end as usize],
            "range {range:?}"
        );
    }
    // The same clips blended are other pieces.
    let blend = load_at_fps(&dir, "30", assets, &clips(r#", "frames": "blend""#));
    let (stats, _) = render(&blend, "blend.mp4", None, Some(&cache));
    assert_eq!(stats.cached, 0, "flow and blend have their own pieces");
}
