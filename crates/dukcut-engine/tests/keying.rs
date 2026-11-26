//! `chroma_key`: a green field is removed and what stands in front of it
//! kept, its edge is soft and only rises, `spill` takes the green cast
//! out, it animates, works on compositions, and keeps the copy plan and
//! the piece cache honest.

mod common;

use std::path::Path;

use common::{options, workspace};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, Writer};
use dukcut_render::cpu::rgb_to_yuv709;

const GREEN: [u8; 3] = [0x00, 0xb1, 0x40];
const SKIN: [u8; 3] = [220, 170, 140];

/// A 320×180 video of `frames` frames whose pixel `(x, y)` has the
/// R'G'B' color `color(x, y)`, chroma taken from the top-left pixel of
/// each 2×2 block.
fn make_picture(
    path: &Path,
    frames: u32,
    options: &EncodeOptions,
    color: impl Fn(usize, usize) -> [u8; 3],
) {
    let mut writer = Writer::create(path, 320, 180, FrameRate::new(30, 1), None, options).unwrap();
    for _ in 0..frames {
        writer
            .write_video(|[y, u, v], strides| {
                for row in 0..180 {
                    for x in 0..320 {
                        let [luma, cb, cr] = rgb_to_yuv709(color(x, row));
                        y[row * strides[0] + x] = luma;
                        if row % 2 == 0 && x % 2 == 0 {
                            u[row / 2 * strides[1] + x / 2] = cb;
                            v[row / 2 * strides[2] + x / 2] = cr;
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// Green on the left half, skin on the right.
fn screen(x: usize, _: usize) -> [u8; 3] {
    if x < 160 { GREEN } else { SKIN }
}

fn load(dir: &Path, compositions: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#000000"}},
            "assets": {{"shot": {{"path": "shot.mp4"}}, "ramp": {{"path": "ramp.mp4"}}, "cast": {{"path": "cast.mp4"}}}},
            "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn colour_at(timeline: &Timeline, frame: i64, x: u32, y: u32) -> [i32; 3] {
    stills::frame(timeline, frame, None)
        .unwrap()
        .pixel(x, y)
        .map(i32::from)
}

#[track_caller]
fn assert_near(found: [i32; 3], expected: [u8; 3], what: &str) {
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(f, e)| (f - e as i32).abs() <= 4),
        "{what}: {found:?}, expected {expected:?}"
    );
}

const RED: &str =
    r##"{"id": "red", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 3}"##;

#[test]
fn a_key_removes_the_screen_and_keeps_what_is_in_front_of_it() {
    let dir = workspace("key_screen");
    make_picture(&dir.join("shot.mp4"), 120, &options(), screen);
    // From pure green at x 100 to white at x 220, flat on either side.
    make_picture(&dir.join("ramp.mp4"), 120, &options(), |x, _| {
        let t = (x.clamp(100, 220) - 100) as f64 / 120.0;
        GREEN.map(|c| (c as f64 + t * (255.0 - c as f64)).round() as u8)
    });
    let timeline = load(
        &dir,
        "",
        &format!(
            r#"{{"id": "under", "kind": "video", "clips": [{RED}]}},
               {{"id": "over", "kind": "video", "clips": [
                {{"id": "keyed", "asset": "shot", "start": 0, "duration": 1, "chroma_key": {{"spill": 0}}}},
                {{"id": "plain", "asset": "shot", "start": 1, "duration": 1}},
                {{"id": "growing", "asset": "shot", "start": 2, "duration": 1,
                 "chroma_key": {{"tolerance": [{{"t": 0, "v": 0.15}}, {{"t": 1, "v": 0.6}}]}}}}]}},
               {{"id": "alone", "kind": "video", "clips": [
                {{"id": "soft", "asset": "ramp", "start": 3, "duration": 1, "chroma_key": {{"softness": 0.3, "spill": 0}}}}]}}"#
        ),
    );
    assert_near(
        colour_at(&timeline, 15, 40, 90),
        [255, 0, 0],
        "the screen is gone",
    );
    assert_near(colour_at(&timeline, 15, 280, 90), SKIN, "the skin stays");
    assert_near(colour_at(&timeline, 45, 40, 90), GREEN, "without a key");
    // The tolerance grows past the skin's distance from green.
    assert_near(
        colour_at(&timeline, 60, 280, 90),
        SKIN,
        "the ramp's first key",
    );
    assert_near(
        colour_at(&timeline, 89, 280, 90),
        [255, 0, 0],
        "the ramp's last key",
    );

    // Over the black background, the ramp goes from nothing to white: every
    // component only rises, through a soft edge.
    let image = stills::frame(&timeline, 105, None).unwrap();
    let row: Vec<[u8; 3]> = (0..320).map(|x| image.pixel(x, 90)).collect();
    assert_eq!(
        row[40],
        [0, 0, 0],
        "the red track is over; black where the key removed it"
    );
    let rising = |c: usize| {
        row.windows(2)
            .all(|pair| pair[1][c] as i32 >= pair[0][c] as i32 - 1)
    };
    assert!(rising(0) && rising(1) && rising(2), "{row:?}");
    let soft = row.iter().filter(|p| p[1] > 10 && p[1] < 245).count();
    assert!(soft > 10, "a soft edge, {soft} pixels wide");
}

#[test]
fn spill_takes_the_green_cast_out_and_keys_work_on_compositions() {
    let dir = workspace("key_spill");
    // Gray with a green cast, too far from the screen's color to be keyed.
    make_picture(&dir.join("cast.mp4"), 60, &options(), |_, _| {
        [120, 150, 125]
    });
    make_picture(&dir.join("shot.mp4"), 60, &options(), screen);
    let timeline = load(
        &dir,
        r##""shot_inside": {"tracks": [{"id": "in", "kind": "video", "clips": [
            {"id": "inner", "asset": "shot", "start": 0, "duration": 2, "chroma_key": {}}]}]},
          "green_card": {"tracks": [
            {"id": "card", "kind": "video", "clips": [
                {"id": "field", "shape": {"size": [1, 1], "color": "#00b140"}, "start": 0, "duration": 2}]},
            {"id": "card_top", "kind": "video", "clips": [
                {"id": "face", "shape": {"size": [0.2, 0.2], "color": "#dcaa8c"}, "start": 0, "duration": 2}]}]}"##,
        &format!(
            r#"{{"id": "under", "kind": "video", "clips": [{RED}]}},
               {{"id": "over", "kind": "video", "clips": [
                {{"id": "kept", "asset": "cast", "start": 0, "duration": 0.5, "chroma_key": {{"spill": 0}}}},
                {{"id": "cleaned", "asset": "cast", "start": 0.5, "duration": 0.5, "chroma_key": {{"spill": 1}}}},
                {{"id": "nested_key", "composition": "shot_inside", "start": 1, "duration": 1, "scale": 0.5}},
                {{"id": "keyed_group", "composition": "green_card", "start": 2, "duration": 1, "chroma_key": {{}}}}]}}"#
        ),
    );
    let cast = |frame: i64| {
        let [r, g, b] = colour_at(&timeline, frame, 160, 90);
        g - (r + b) / 2
    };
    assert!(cast(5) > 20, "the cast is there: {}", cast(5));
    assert!(
        cast(20) < cast(5) / 3,
        "spill takes it out: {} {}",
        cast(20),
        cast(5)
    );
    // Inside a composition drawn at half size: the left half of the shot
    // is keyed down to the red behind it, the right half is skin.
    assert_near(
        colour_at(&timeline, 45, 120, 90),
        [255, 0, 0],
        "keyed inside",
    );
    assert_near(colour_at(&timeline, 45, 200, 90), SKIN, "kept inside");
    // A composition keyed as a whole.
    assert_near(
        colour_at(&timeline, 75, 20, 20),
        [255, 0, 0],
        "the card's field",
    );
    assert_near(colour_at(&timeline, 75, 160, 90), SKIN, "the face on it");
}

#[test]
fn keyed_clips_are_not_copied_and_their_settings_reach_the_cache() {
    let dir = workspace("key_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_picture(&dir.join("shot.mp4"), 90, &source, screen);
    let path = dir.join("project.json");
    let write = |key: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"shot": {{"path": "shot.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "shot", "start": 0, "duration": 3{key}}}]}}]}}"#
            ),
        )
        .unwrap();
        dukcut_engine::load(&path).unwrap()
    };
    let output = dir.join("out.mp4");
    let options = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |timeline: &Timeline| dukcut_engine::render(timeline, &output, &options).unwrap();
    assert_eq!(render(&write("")).copied, 90);
    let keyed = render(&write(r#", "chroma_key": {}"#));
    assert_eq!((keyed.copied, keyed.cached), (0, 0));
    let again = render(&write(r#", "chroma_key": {}"#));
    assert_eq!(again.cached, again.frames);
    let tighter = render(&write(r#", "chroma_key": {"tolerance": 0.1}"#));
    assert_eq!(tighter.cached, 0, "another tolerance is another picture");
}
