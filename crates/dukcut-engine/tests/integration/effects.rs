//! Color correction and effects on clips: what each does to the picture,
//! on media, text and shapes, and that they keep the copy plan and the
//! piece cache honest.

use crate::common;

use std::path::Path;

use common::{
    RATE, media::make_clip, options, picture::assert_near, project::load_with_assets, workspace,
};
use dukcut_core::{FrameRate, Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader, Writer};

/// The R'G'B' at `(x, y)` of output frame `frame`.
fn colour(timeline: &Timeline, frame: i64, (x, y): (u32, u32)) -> [i32; 3] {
    stills::frame(timeline, frame, None)
        .unwrap()
        .pixel(x, y)
        .map(i32::from)
}

/// A 320×180 source, black on the left half and white on the right.
fn make_halves(path: &Path, frames: u32) {
    let mut writer = Writer::create(
        path,
        320,
        180,
        FrameRate::new(30, 1),
        Some(RATE),
        &options(),
    )
    .unwrap();
    for _ in 0..frames {
        writer
            .write_video(|[y, u, v], strides| {
                for row in y.chunks_mut(strides[0]).take(180) {
                    row[..160].fill(16);
                    row[160..320].fill(235);
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
        writer
            .write_audio(&vec![0.0; (RATE / 30 * 2) as usize])
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn grade_changes_colours_and_can_be_animated() {
    let dir = workspace("grade");
    let timeline = load_with_assets(
        &dir,
        "",
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "mono", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 1,
             "grade": {"saturation": 0}},
            {"id": "lift", "shape": {"size": [1, 1], "color": "#404040"}, "start": 1, "duration": 1,
             "grade": {"brightness": 0.25}},
            {"id": "warm", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 2, "duration": 1,
             "grade": {"temperature": 0.5}},
            {"id": "fading", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 3, "duration": 2,
             "grade": {"saturation": [{"t": 0, "v": 1}, {"t": 1, "v": 0}]}},
            {"id": "turned", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 5, "duration": 1,
             "grade": {"hue": 180}}]}"##,
    );
    let middle = (160, 90);
    // Red's luma is 0.2126 of white.
    assert_near(
        colour(&timeline, 15, middle),
        [55, 55, 55],
        "black and white",
    );
    assert_near(colour(&timeline, 45, middle), [128, 128, 128], "brightness");
    let [r, g, b] = colour(&timeline, 75, middle);
    assert!(
        r >= 250 && g > b + 15 && b < 235,
        "warmer white: {r} {g} {b}"
    );
    assert_near(colour(&timeline, 90, middle), [255, 0, 0], "the first key");
    assert_near(
        colour(&timeline, 135, middle),
        [55, 55, 55],
        "after the last",
    );
    // Half a turn keeps luma and points chroma the other way: cyan-ish.
    let [r, g, b] = colour(&timeline, 165, middle);
    assert!(r < 10 && g > 60 && b > 60, "opposite of red: {r} {g} {b}");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("saturation 0") && overview.contains("saturation animated"),
        "{overview}"
    );
}

#[test]
fn blur_keeps_the_edges_of_opaque_pictures_and_softens_outlines() {
    let dir = workspace("blur");
    make_halves(&dir.join("halves.mp4"), 30);
    make_clip(&dir.join("white.mp4"), 30, 30, &options(), |_| 235, |_| 0.0);
    let timeline = load_with_assets(
        &dir,
        r#""halves": {"path": "halves.mp4"}, "white": {"path": "white.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "soft", "asset": "halves", "start": 0, "duration": 1, "effects": {"blur": 0.05}},
            {"id": "small", "asset": "white", "start": 1, "duration": 1, "scale": 0.5, "effects": {"blur": 0.05}},
            {"id": "box", "shape": {"size": [0.5, 0.5]}, "start": 2, "duration": 1, "effects": {"blur": 0.05}}]}"##,
    );
    let luma = |frame: i64, x: u32| colour(&timeline, frame, (x, 90))[0];

    // The edge between the halves turns into a ramp; the picture's own
    // edges keep their colour.
    assert!(luma(15, 0) <= 2 && luma(15, 319) >= 253);
    let ramp: Vec<i32> = (148..172).map(|x| luma(15, x)).collect();
    assert!(ramp.windows(2).all(|pair| pair[0] <= pair[1]), "{ramp:?}");
    assert!(luma(15, 152) > 2 && luma(15, 167) < 253, "{ramp:?}");

    // A smaller opaque picture stays a sharp rectangle (80 to 240).
    assert!(luma(45, 81) >= 250, "inside the edge: {}", luma(45, 81));
    assert!(luma(45, 78) <= 2, "outside it: {}", luma(45, 78));

    // A shape's outline softens and spreads past it.
    assert!(luma(75, 160) >= 250);
    assert!(
        (100..156).contains(&luma(75, 80)),
        "on the edge: {}",
        luma(75, 80)
    );
    assert!(luma(75, 76) > 10, "past it: {}", luma(75, 76));
    assert!(luma(75, 40) <= 2);
}

#[test]
fn sharpen_and_vignette() {
    let dir = workspace("vignette");
    make_halves(&dir.join("halves.mp4"), 60);
    let timeline = load_with_assets(
        &dir,
        r#""halves": {"path": "halves.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "crisp", "asset": "halves", "start": 0, "duration": 1, "grade": {"brightness": 0.2, "contrast": 0.5},
             "effects": {"sharpen": 1}},
            {"id": "dark", "shape": {"size": [1, 1]}, "start": 1, "duration": 1, "effects": {"vignette": 1}}]}"##,
    );
    let luma = |frame: i64, (x, y): (u32, u32)| colour(&timeline, frame, (x, y))[0];
    // Sharpening overshoots on each side of the edge.
    let (dark, light) = (luma(15, (100, 90)), luma(15, (220, 90)));
    assert!(
        luma(15, (159, 90)) < dark - 5,
        "{dark} {}",
        luma(15, (159, 90))
    );
    assert!(
        luma(15, (160, 90)) > light + 5,
        "{light} {}",
        luma(15, (160, 90))
    );

    assert!(luma(45, (160, 90)) >= 250, "the middle stays");
    assert!(luma(45, (1, 1)) < 30, "the corners go dark");
    assert!(luma(45, (160, 1)) > luma(45, (1, 1)));
}

#[test]
fn graded_clips_are_not_copied_and_changes_reach_the_cache() {
    let dir = workspace("grade_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |grade: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3{grade}}}]}}]}}"#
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
    let middle = |output: &Path| {
        let mut reader = VideoReader::open(output).unwrap();
        let picture = reader
            .frame_at(FrameRate::new(30, 1).frame_time(45))
            .unwrap();
        picture.data(0)[90 * picture.stride(0) + 160] as i32
    };

    let plain = dukcut_engine::render(&write(""), &output, &options).unwrap();
    assert!(plain.copied > 0, "an untouched clip is copied");
    assert!((middle(&output) - 100).abs() <= 2);

    // A neutral grade changes nothing, so it is still copied.
    let neutral = write(r#", "grade": {"saturation": 1}, "effects": {}"#);
    let again = dukcut_engine::render(&neutral, &output, &options).unwrap();
    assert_eq!(again.copied, plain.copied);

    let brighter = dukcut_engine::render(
        &write(r#", "grade": {"brightness": 0.1}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!((brighter.copied, brighter.cached), (0, 0));
    // 21.9 code values brighter.
    assert!((middle(&output) - 122).abs() <= 2, "{}", middle(&output));

    let more = dukcut_engine::render(
        &write(r#", "grade": {"brightness": 0.2}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!(more.cached, 0, "another grade is another picture");
    assert!((middle(&output) - 144).abs() <= 2, "{}", middle(&output));
    let same = dukcut_engine::render(
        &write(r#", "grade": {"brightness": 0.2}"#),
        &output,
        &options,
    )
    .unwrap();
    assert_eq!(same.cached, same.frames);
}

/// A 320×180 source whose luma at `(x, y)` is `luma(x, y)`, neutral chroma.
fn make_picture(
    path: &Path,
    frames: u32,
    keyframes: Option<u32>,
    luma: impl Fn(usize, usize) -> u8,
) {
    let encode = EncodeOptions {
        keyframe_interval: keyframes,
        ..options()
    };
    let mut writer =
        Writer::create(path, 320, 180, FrameRate::new(30, 1), Some(RATE), &encode).unwrap();
    for _ in 0..frames {
        writer
            .write_video(|[y, u, v], strides| {
                for (row, line) in y.chunks_mut(strides[0]).take(180).enumerate() {
                    for (x, value) in line[..320].iter_mut().enumerate() {
                        *value = luma(x, row);
                    }
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
        writer
            .write_audio(&vec![0.0; (RATE / 30 * 2) as usize])
            .unwrap();
    }
    writer.finish().unwrap();
}

/// A white bar from x = 200 to 219 on black.
fn bar(x: usize, _: usize) -> u8 {
    if (200..220).contains(&x) { 235 } else { 16 }
}

/// Black on the left half, white on the right.
fn halves(x: usize, _: usize) -> u8 {
    if x < 160 { 16 } else { 235 }
}

/// Whether `found` is within 60 of `want` in each component.
fn roughly(found: [i32; 3], want: [i32; 3]) -> bool {
    found.iter().zip(want).all(|(a, b)| (a - b).abs() <= 60)
}

#[test]
fn every_new_effect_changes_footage_and_keeps_its_edges() {
    let dir = workspace("new_effects");
    make_picture(&dir.join("bar.mp4"), 30, None, bar);
    make_picture(&dir.join("halves.mp4"), 30, None, halves);
    let timeline = load_with_assets(
        &dir,
        r#""bar": {"path": "bar.mp4"}, "halves": {"path": "halves.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "lens", "asset": "bar", "start": 0, "duration": 1, "effects": {"lens": 0.5}},
            {"id": "split", "asset": "bar", "start": 1, "duration": 1, "effects": {"rgb_split": {"amount": 0.02}}},
            {"id": "glow", "asset": "bar", "start": 2, "duration": 1,
             "effects": {"glow": {"amount": 1, "threshold": 0.5, "radius": 0.05}}},
            {"id": "streak", "asset": "bar", "start": 3, "duration": 1, "effects": {"directional_blur": {"amount": 0.2}}},
            {"id": "zoom", "asset": "bar", "start": 4, "duration": 1, "effects": {"zoom_blur": {"amount": 0.5}}},
            {"id": "spin", "asset": "halves", "start": 5, "duration": 1, "effects": {"spin_blur": {"angle": 60}}},
            {"id": "streaked", "asset": "halves", "start": 6, "duration": 1, "effects": {"directional_blur": {"amount": 0.2}}},
            {"id": "zoomed", "asset": "halves", "start": 7, "duration": 1, "effects": {"zoom_blur": {"amount": 0.5}}},
            {"id": "glowing", "asset": "halves", "start": 8, "duration": 1, "effects": {"glow": {}, "lens": -0.4}}]}"##,
    );
    let shots: Vec<_> = (0..9)
        .map(|second| stills::frame(&timeline, second * 30 + 15, None).ok())
        .collect();
    let at = |second: usize, x: u32, y: u32| {
        let shot = shots[second].as_ref().expect("a frame of the timeline");
        shot.pixel(x, y).map(i32::from)
    };
    let luma = |second: usize, x: u32, y: u32| at(second, x, y)[0];

    // A bulge pushes the bar, 50 pixels right of the middle, outward.
    assert!(luma(0, 210, 90) <= 10, "{}", luma(0, 210, 90));
    let brightest = (160..320).max_by_key(|&x| luma(0, x, 90)).unwrap();
    assert!((225..290).contains(&brightest), "{brightest}");
    assert!(luma(0, 1, 1) <= 10, "the corners stay where they are");

    // Red moves 3.6 pixels right, blue as far left.
    assert!(roughly(at(1, 221, 90), [255, 0, 0]), "{:?}", at(1, 221, 90));
    assert!(roughly(at(1, 197, 90), [0, 0, 255]), "{:?}", at(1, 197, 90));
    assert!(
        roughly(at(1, 210, 90), [255, 255, 255]),
        "{:?}",
        at(1, 210, 90)
    );
    assert!(luma(1, 100, 90) <= 5);

    // The bar gives off light; far from it, black stays black.
    assert!(luma(2, 222, 90) > 50, "{}", luma(2, 222, 90));
    assert!(luma(2, 222, 90) > luma(2, 226, 90) && luma(2, 226, 90) > 10);
    assert!(luma(2, 40, 90) <= 5);

    // A 36 pixel streak across: the bar spreads both ways.
    let (left, right) = (luma(3, 194, 90), luma(3, 225, 90));
    assert!(
        (30..220).contains(&left) && (30..220).contains(&right),
        "{left} {right}"
    );
    assert!(luma(3, 180, 90) <= 5 && luma(3, 240, 90) <= 5);

    // A zoom blur streaks outward from the middle, not inward.
    assert!(luma(4, 240, 90) > 30, "{}", luma(4, 240, 90));
    assert!(luma(4, 190, 90) <= 5, "{}", luma(4, 190, 90));

    // A spin blur sweeps the top of the edge between the halves, and the
    // middle of each half stays.
    let top = luma(5, 160, 8);
    assert!((40..220).contains(&top), "{top}");
    assert!(luma(5, 110, 90) <= 5 && luma(5, 210, 90) >= 250);

    // Opaque footage keeps its edges: nothing dark creeps in from outside.
    for second in [6, 7] {
        for (x, y, white) in [
            (0, 90, false),
            (319, 90, true),
            (319, 0, true),
            (0, 179, false),
            (319, 179, true),
        ] {
            let value = luma(second, x, y);
            assert!(
                if white { value >= 250 } else { value <= 5 },
                "{second} {x},{y}: {value}"
            );
        }
    }
    // A pinch keeps the frame covered, and white stays white under a glow.
    assert!(luma(8, 319, 0) >= 250 && luma(8, 319, 179) >= 250);
    assert!(luma(8, 0, 0) <= 30 && luma(8, 300, 90) >= 250);
}

#[test]
fn new_effects_spread_past_the_outline_of_shapes_and_text() {
    let dir = workspace("new_effects_outline");
    // A white box from x = 80 to 239 and y = 45 to 134.
    let timeline = load_with_assets(
        &dir,
        "",
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "streak", "shape": {"size": [0.5, 0.5]}, "start": 0, "duration": 1, "effects": {"directional_blur": {"amount": 0.1}}},
            {"id": "glow", "shape": {"size": [0.5, 0.5]}, "start": 1, "duration": 1, "effects": {"glow": {"radius": 0.05, "amount": 1}}},
            {"id": "split", "shape": {"size": [0.5, 0.5]}, "start": 2, "duration": 1, "effects": {"rgb_split": {"amount": 0.02}}},
            {"id": "zoom", "shape": {"size": [0.5, 0.5]}, "start": 3, "duration": 1, "effects": {"zoom_blur": {"amount": 0.5}}},
            {"id": "spin", "shape": {"size": [0.5, 0.5]}, "start": 4, "duration": 1, "effects": {"spin_blur": {"angle": 40}}}]}"##,
    );
    let shots: Vec<_> = (0..9)
        .map(|second| stills::frame(&timeline, second * 30 + 15, None).ok())
        .collect();
    let at = |second: usize, x: u32, y: u32| {
        let shot = shots[second].as_ref().expect("a frame of the timeline");
        shot.pixel(x, y).map(i32::from)
    };
    let luma = |second: usize, x: u32, y: u32| at(second, x, y)[0];
    // Across, not up or down.
    assert!(luma(0, 74, 90) > 20, "{}", luma(0, 74, 90));
    assert!(luma(0, 160, 40) <= 5 && luma(0, 160, 90) >= 250);
    // Light around the box, white inside it.
    assert!(
        luma(1, 76, 90) > 30 && luma(1, 160, 90) >= 250,
        "{}",
        luma(1, 76, 90)
    );
    // Fringes outside the outline: red on the right, blue on the left.
    assert!(roughly(at(2, 241, 90), [255, 0, 0]), "{:?}", at(2, 241, 90));
    assert!(roughly(at(2, 77, 90), [0, 0, 255]), "{:?}", at(2, 77, 90));
    // Streaks out past the edges.
    assert!(luma(3, 250, 90) > 20, "{}", luma(3, 250, 90));
    assert!(luma(3, 160, 90) >= 250);
    // The corners sweep out along arcs: the top right one through (250, 75).
    assert!(
        luma(4, 247, 75) > 10 && luma(4, 160, 90) >= 250,
        "{}",
        luma(4, 247, 75)
    );

    if !common::has_font() {
        return;
    }
    // Text streaked across reaches farther to each side.
    let text = |effects: &str| {
        let timeline = load_with_assets(
            &dir,
            "",
            &format!(
                r##"{{"id": "v", "kind": "video", "clips": [
                    {{"id": "t", "text": {{"content": "IIII", "size": 0.3}}, "start": 0, "duration": 1{effects}}}]}}"##
            ),
        );
        let shot = stills::frame(&timeline, 0, None).unwrap();
        let lit: Vec<u32> = (0..320)
            .filter(|&x| (40..140).any(|y| shot.pixel(x, y)[0] > 40))
            .collect();
        (lit[0], *lit.last().unwrap())
    };
    let (plain, streaked) = (
        text(""),
        text(r#", "effects": {"directional_blur": {"amount": 0.15}}"#),
    );
    assert!(
        streaked.0 + 8 < plain.0 && streaked.1 > plain.1 + 8,
        "{plain:?} {streaked:?}"
    );
}

#[test]
fn adjustment_clips_apply_the_new_effects_to_the_canvas() {
    let dir = workspace("new_effects_adjust");
    make_picture(&dir.join("halves.mp4"), 180, None, halves);
    let timeline = load_with_assets(
        &dir,
        r#""halves": {"path": "halves.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "footage", "asset": "halves", "start": 0, "duration": 6}]},
            {"id": "fx", "kind": "video", "clips": [
            {"id": "lens", "adjustment": {}, "start": 0, "duration": 1, "effects": {"lens": 0.5}},
            {"id": "split", "adjustment": {}, "start": 1, "duration": 1, "effects": {"rgb_split": {"amount": 0.02}}},
            {"id": "glow", "adjustment": {}, "start": 2, "duration": 1, "effects": {"glow": {"amount": 1, "radius": 0.05}}},
            {"id": "streak", "adjustment": {}, "start": 3, "duration": 1, "effects": {"directional_blur": {"amount": 0.2}}},
            {"id": "zoom", "adjustment": {}, "start": 4, "duration": 1, "effects": {"zoom_blur": {"amount": 0.5}}},
            {"id": "spin", "adjustment": {}, "start": 5, "duration": 1, "effects": {"spin_blur": {"angle": 60}}}]}"##,
    );
    let shots: Vec<_> = (0..9)
        .map(|second| stills::frame(&timeline, second * 30 + 15, None).ok())
        .collect();
    let at = |second: usize, x: u32, y: u32| {
        let shot = shots[second].as_ref().expect("a frame of the timeline");
        shot.pixel(x, y).map(i32::from)
    };
    let luma = |second: usize, x: u32, y: u32| at(second, x, y)[0];
    for second in 0..6 {
        // The frame's borders are not darkened, nor lightened.
        for (x, y, white) in [
            (0, 90, false),
            (319, 90, true),
            (319, 0, true),
            (0, 179, false),
            (319, 179, true),
            (0, 0, false),
        ] {
            let value = luma(second, x, y);
            assert!(
                if white { value >= 245 } else { value <= 10 },
                "{second} {x},{y}: {value}"
            );
        }
    }
    // Red moves right and blue left: at the edge from black to white, blue
    // shows before it and cyan, without red, just after.
    assert!(roughly(at(1, 158, 90), [0, 0, 255]), "{:?}", at(1, 158, 90));
    assert!(
        roughly(at(1, 162, 90), [0, 255, 255]),
        "{:?}",
        at(1, 162, 90)
    );
    assert!(luma(2, 155, 90) > 20, "{}", luma(2, 155, 90));
    assert!((30..220).contains(&luma(3, 155, 90)));
    assert!((30..220).contains(&luma(5, 160, 8)), "{}", luma(5, 160, 8));
}

#[test]
fn an_animated_split_fades_shows_in_describe_and_renders_the_same_in_any_range() {
    let dir = workspace("new_effects_animated");
    make_picture(&dir.join("bar.mp4"), 90, None, bar);
    let timeline = load_with_assets(
        &dir,
        r#""bar": {"path": "bar.mp4"}"#,
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "hit", "asset": "bar", "start": 0, "duration": 3,
             "effects": {"rgb_split": {"amount": [{"t": 0, "v": 0.03}, {"t": 1, "v": 0}]},
                         "zoom_blur": {"amount": [{"t": 0, "v": 0}, {"t": 3, "v": 0.5}], "center": [0.2, 0]}}}]}"##,
    );
    let red = |frame: i64| colour(&timeline, frame, (223, 90));
    assert!(roughly(red(0), [255, 0, 0]), "{:?}", red(0));
    // By then the zoom blur has started and spreads the bar gray, but
    // no longer red.
    let [r, g, b] = red(29);
    assert!(
        (r - g).abs() <= 16 && (r - b).abs() <= 16,
        "the hit is over: {:?}",
        red(29)
    );

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("rgb_split")
            && overview.contains("zoom_blur amount animated center 0.2,0"),
        "{overview}"
    );
    let clip = describe::clip(&timeline, "hit").unwrap();
    assert!(
        clip.contains("effects rgb_split amount 0s 0.03, 1s 0"),
        "{clip}"
    );
    assert!(clip.contains("effects zoom_blur amount"), "{clip}");

    let plain = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let full = dir.join("full.mp4");
    dukcut_engine::render(&timeline, &full, &plain).unwrap();
    let part = dir.join("part.mp4");
    let range = 40..70;
    dukcut_engine::render(
        &timeline,
        &part,
        &RenderOptions {
            frames: Some(range.clone()),
            ..plain.clone()
        },
    )
    .unwrap();
    let row = |path: &Path, frame: i64| -> Vec<i32> {
        let mut reader = VideoReader::open(path).unwrap();
        let picture = reader
            .frame_at(FrameRate::new(30, 1).frame_time(frame))
            .unwrap();
        let (data, stride) = (picture.data(0), picture.stride(0));
        (0..320).map(|x| data[90 * stride + x] as i32).collect()
    };
    for frame in range.clone().step_by(7) {
        let (a, b) = (row(&full, frame), row(&part, frame - range.start));
        let off = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).max().unwrap();
        assert!(off <= 3, "frame {frame}: off by {off}");
    }
}

#[test]
fn new_effects_are_never_copied_and_reach_the_cache() {
    let dir = workspace("new_effects_cache");
    make_clip(
        &dir.join("a.mp4"),
        30,
        90,
        &EncodeOptions {
            keyframe_interval: Some(30),
            ..options()
        },
        |_| 200,
        |_| 0.5,
    );
    let path = dir.join("project.json");
    let write = |effects: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3{effects}}}]}}]}}"#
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
    let middle = |output: &Path| {
        let mut reader = VideoReader::open(output).unwrap();
        let picture = reader
            .frame_at(FrameRate::new(30, 1).frame_time(45))
            .unwrap();
        picture.data(0)[90 * picture.stride(0) + 160] as i32
    };
    let plain = dukcut_engine::render(&write(""), &output, &options).unwrap();
    assert!(plain.copied > 0);
    let off = write(r#", "effects": {"glow": {"amount": 0}, "spin_blur": {"angle": 0}}"#);
    assert_eq!(
        dukcut_engine::render(&off, &output, &options)
            .unwrap()
            .copied,
        plain.copied,
        "off is off"
    );

    let soft = write(r#", "effects": {"glow": {"amount": 0.5}}"#);
    let first = dukcut_engine::render(&soft, &output, &options).unwrap();
    assert_eq!((first.copied, first.cached), (0, 0));
    let softly = middle(&output);
    assert!(softly > 205, "{softly}");
    let strong = write(r#", "effects": {"glow": {"amount": 0.9}}"#);
    assert_eq!(dukcut_core::diff::changed_frames(&soft, &strong), [0..90]);
    let again = dukcut_engine::render(&strong, &output, &options).unwrap();
    assert_eq!(again.cached, 0, "another glow is another picture");
    assert!(middle(&output) > softly);
    let same = dukcut_engine::render(&strong, &output, &options).unwrap();
    assert_eq!(same.cached, same.frames);
    for effects in [
        r#", "effects": {"lens": 0.2}"#,
        r#", "effects": {"zoom_blur": {"center": [0.1, 0]}}"#,
        r#", "effects": {"directional_blur": {"angle": 45}}"#,
    ] {
        let changed = write(effects);
        assert_eq!(
            dukcut_core::diff::changed_frames(&strong, &changed),
            [0..90],
            "{effects}"
        );
        let stats = dukcut_engine::render(&changed, &output, &options).unwrap();
        assert_eq!((stats.copied, stats.cached), (0, 0), "{effects}");
    }
}

#[test]
fn a_lens_never_cuts_text() {
    if !common::has_font() {
        return;
    }
    let dir = workspace("new_effects_lens_text");
    // The letters lit on a 640×200 canvas: their number and the box round them.
    let lit = |effects: &str| {
        let json = format!(
            r##"{{"version": 1, "output": {{"width": 640, "height": 200, "fps": 30, "background": "#000000"}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [
                    {{"id": "t", "text": {{"content": "VICTORY", "size": 0.5, "color": "#ffffff"}},
                     "start": 0, "duration": 1{effects}}}]}}]}}"##
        );
        let path = dir.join("project.json");
        std::fs::write(&path, json).unwrap();
        let timeline = dukcut_engine::load(&path).unwrap();
        let shot = stills::frame(&timeline, 0, None).unwrap();
        let (mut count, mut left, mut right, mut top, mut bottom) = (0, 640, 0, 200, 0);
        for y in 0..200 {
            for x in 0..640 {
                if shot.pixel(x, y)[0] > 60 {
                    count += 1;
                    (left, right) = (left.min(x), right.max(x));
                    (top, bottom) = (top.min(y), bottom.max(y));
                }
            }
        }
        (count, [left, right, top, bottom])
    };
    let (plain, [left, right, top, bottom]) = lit("");
    for amount in [0.3, 0.6, -0.5] {
        let (count, [l, r, t, b]) = lit(&format!(r#", "effects": {{"lens": {amount}}}"#));
        assert!(
            count * 2 > plain && count < plain * 4,
            "{amount}: {plain} → {count}"
        );
        if amount > 0.0 {
            // The middle swells past where the letters were: above, below.
            assert!(
                t + 2 < top && b > bottom + 2,
                "{amount}: {top}..{bottom} → {t}..{b}"
            );
        } else {
            // A pinch draws the word in toward its corners, which stay:
            // the V and the Y come a little nearer, whole, and nothing
            // spreads past where the letters were.
            assert!(
                l >= left && l <= left + 20 && r <= right && r + 20 >= right,
                "{amount}: {left}..{right} → {l}..{r}"
            );
        }
    }
}
