//! End-to-end checks of what clips can look and sound like: fades,
//! animation, still images with transparency, and text.

use crate::common;

use std::path::Path;

use common::{
    RATE,
    media::{make_clip, make_source},
    options,
    project::load_with_assets,
    workspace,
};
use dukcut_core::{FrameRate, Time};
use dukcut_engine::check::{CheckOptions, check};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{AudioReader, VideoReader};

const FPS: FrameRate = FrameRate { num: 30, den: 1 };

/// Luma of the rendered file at a pixel of one output frame.
fn luma(reader: &mut VideoReader, frame: i64, x: usize, y: usize) -> i32 {
    let picture = reader.frame_at(FPS.frame_time(frame)).unwrap();
    picture.data(0)[y * picture.stride(0) + x] as i32
}

fn loudness(path: &Path, from: f64, seconds: f64) -> f32 {
    let mut reader = AudioReader::open(path, RATE, Time::from_secs_f64(from)).unwrap();
    let mut samples = vec![0f32; (seconds * RATE as f64) as usize * 2];
    reader.read(&mut samples).unwrap();
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn fades_and_animation_shape_picture_and_sound() {
    let dir = workspace("fades");
    // A flat bright picture (luma 216 = 200 above black) with a steady tone.
    make_clip(&dir.join("a.mp4"), 30, 120, &options(), |_| 216, |_| 0.5);
    let timeline = load_with_assets(
        &dir,
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v1", "kind": "video", "clips": [
               {"id": "faded", "asset": "a", "start": 0, "duration": 2, "fade_in": 1, "fade_out": 0.5},
               {"id": "moving", "asset": "a", "start": 2, "duration": 2, "scale": 0.25, "mute": true,
                "position": [{"t": 0, "v": [-0.5, 0], "ease": "hold"}, {"t": 1, "v": [0.5, 0]}, {"t": 1.5, "v": [0.5, 0.5]}],
                "opacity": [{"t": 0, "v": 1}, {"t": 2, "v": 0.5}]}]}"#,
    );
    let output = dir.join("out.mp4");
    let stats = dukcut_engine::render(
        &timeline,
        &output,
        &RenderOptions {
            encode: options(),
            ..Default::default()
        },
    )
    .unwrap();
    // Nothing is steady here except the middle of the faded clip, a single
    // group of pictures cut at both ends: no frame can be copied.
    assert_eq!(stats.copied, 0);

    let mut reader = VideoReader::open(&output).unwrap();
    let near = |found: i32, expected: f64| (found as f64 - expected).abs() <= 3.0;
    // Over black (16), a picture 200 above it at opacity k shows 16 + 200k.
    let fade_in = |frame: i64| 16.0 + 200.0 * (frame as f64 + 0.5) / 30.0;
    for frame in [0, 7, 15, 29] {
        let found = luma(&mut reader, frame, 160, 90);
        assert!(
            near(found, fade_in(frame)),
            "fade in, frame {frame}: {found} vs {}",
            fade_in(frame)
        );
    }
    assert!(
        near(luma(&mut reader, 40, 160, 90), 216.0),
        "fully visible between the fades"
    );
    assert!(
        near(luma(&mut reader, 52, 160, 90), 16.0 + 200.0 * 7.5 / 15.0),
        "halfway through the fade out"
    );

    // The small moving picture: 80×45, centered at x=80 then jumping to x=240
    // when the held key ends, then sliding down.
    assert!(
        near(luma(&mut reader, 60, 80, 90), 216.0) && near(luma(&mut reader, 60, 240, 90), 16.0),
        "starts on the left"
    );
    assert!(
        near(
            luma(&mut reader, 89, 80, 90),
            16.0 + 200.0 * (1.0 - 0.5 * 29.0 / 60.0)
        ),
        "held in place while its opacity drops"
    );
    assert!(
        near(luma(&mut reader, 90, 240, 90), 16.0 + 200.0 * 0.75)
            && near(luma(&mut reader, 90, 80, 90), 16.0),
        "jumps to the right"
    );
    assert!(
        near(
            luma(&mut reader, 119, 240, 135),
            16.0 + 200.0 * (1.0 - 0.5 * 59.0 / 60.0)
        ),
        "ends lower down"
    );
    assert!(
        near(luma(&mut reader, 119, 240, 60), 16.0),
        "having left where it was"
    );

    // Sound follows the fades: silent start, full level in the middle.
    let full = loudness(&output, 1.1, 0.3);
    assert!((full - 0.35).abs() < 0.03, "full level {full}");
    let early = loudness(&output, 0.2, 0.2);
    assert!(
        (early / full - 0.3).abs() < 0.08,
        "0.3 s into a 1 s fade in: {}",
        early / full
    );
    assert!(
        loudness(&output, 2.2, 0.5) < 0.01,
        "the muted clip is silent"
    );
}

#[test]
fn a_steady_clip_is_still_copied_outside_its_fades() {
    let dir = workspace("fade_copy");
    // Keyframes every 10 frames give whole groups between the fades.
    let source = dukcut_engine::EncodeOptions {
        keyframe_interval: Some(10),
        ..options()
    };
    make_clip(
        &dir.join("a.mp4"),
        30,
        90,
        &source,
        |n| (40 + n) as u8,
        |_| 0.5,
    );
    let timeline = load_with_assets(
        &dir,
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v1", "kind": "video", "clips": [{"id": "c", "asset": "a", "start": 0, "duration": 3, "fade_in": 0.5, "fade_out": 0.5}]}"#,
    );
    let output = dir.join("out.mp4");
    let stats = dukcut_engine::render(
        &timeline,
        &output,
        &RenderOptions {
            encode: options(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        stats.copied, 50,
        "frames 20 to 70: the groups that avoid both fades"
    );
    let mut reader = VideoReader::open(&output).unwrap();
    assert!(
        (luma(&mut reader, 45, 160, 90) - 85).abs() <= 1,
        "a copied frame"
    );
    assert!(
        luma(&mut reader, 2, 160, 90) < 25,
        "the fade in is still rendered"
    );

    // A turn or a shadow changes every frame, so nothing is copied.
    for look in [
        r#""rotation": 0.5"#,
        r#""rotation": [{"t": 0, "v": 0}, {"t": 3, "v": 0}]"#,
        r#""shadow": {}"#,
    ] {
        let timeline = load_with_assets(
            &dir,
            r#""a": {"path": "a.mp4"}"#,
            &format!(
                r#"{{"id": "v1", "kind": "video", "clips": [{{"id": "c", "asset": "a", "start": 0, "duration": 3, {look}}}]}}"#
            ),
        );
        let stats = dukcut_engine::render(
            &timeline,
            &output,
            &RenderOptions {
                encode: options(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(stats.copied, 0, "{look}");
    }
}

#[test]
fn stills_keep_their_transparency() {
    let dir = workspace("stills_alpha");
    make_source(&dir.join("a.mp4"), 30, 30, 40, 0);
    // A 64×64 picture: opaque white left half, fully transparent right half.
    let file = std::fs::File::create(dir.join("logo.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 64, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|i| {
            if i % 64 < 32 {
                [255, 255, 255, 255]
            } else {
                [255, 0, 0, 0]
            }
        })
        .collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();

    let timeline = load_with_assets(
        &dir,
        r#""a": {"path": "a.mp4"}, "logo": {"path": "logo.png"}"#,
        r#"{"id": "v1", "kind": "video", "clips": [{"id": "base", "asset": "a", "start": 0, "duration": 1, "mute": true}]},
           {"id": "v2", "kind": "video", "clips": [{"id": "logo", "asset": "logo", "start": 0, "duration": 1, "in": 0.5}]}"#,
    );
    // The clip outlasts the image's nominal duration: stills have none.
    let logo = timeline.tracks[1].clips[0].media().unwrap();
    assert!(logo.still && logo.picture == Some((64, 64)));

    // Contain-fit makes the square 180 px tall, spanning x 70..250.
    let picture = stills::frame(&timeline, 20, None).unwrap();
    assert!(
        picture.pixel(110, 90).iter().all(|&c| c > 245),
        "opaque half is white: {:?}",
        picture.pixel(110, 90)
    );
    let through = picture.pixel(210, 90);
    assert!(
        through.iter().all(|&c| (c as i32 - 28).abs() <= 4),
        "transparent half shows the clip below: {through:?}"
    );
    assert_eq!(
        picture.pixel(20, 90),
        through,
        "as does the area outside the image"
    );
}

#[test]
fn text_is_drawn_and_checked_against_the_edges() {
    if !dukcut_render::text::has_system_font() {
        eprintln!("skipped: no system font installed");
        return;
    }
    let dir = workspace("text");
    let timeline = |position: &str| {
        load_with_assets(
            &dir,
            "",
            &format!(
                r##"{{"id": "v1", "kind": "video", "clips": [
                       {{"id": "title", "text": {{"content": "HELLO", "size": 0.3, "background": "#ff0000", "background_opacity": 1}},
                        "start": 0, "duration": 1, "position": {position}, "fade_in": 0.5}}]}}"##
            ),
        )
    };
    let centered = timeline("[0, 0]");
    let picture = stills::frame(&centered, 20, None).unwrap();
    let count = |wanted: fn([u8; 3]) -> bool| {
        (0..180)
            .flat_map(|y| (0..320).map(move |x| (x, y)))
            .filter(|&(x, y)| wanted(picture.pixel(x, y)))
            .count()
    };
    let white = count(|[r, g, b]| r > 200 && g > 200 && b > 200);
    let red = count(|[r, g, b]| r > 200 && g < 60 && b < 60);
    assert!(white > 800, "letters are drawn in white: {white} pixels");
    assert!(red > white, "on their red box: {red} pixels");
    assert_eq!(
        picture.pixel(5, 5),
        [0, 0, 0],
        "and nothing else is touched"
    );
    // Half way through the fade the box is half as bright.
    let fading = stills::frame(&centered, 7, None).unwrap();
    let [r, _, _] = fading.pixel(160, 50);
    assert!((100..160).contains(&r), "box at half opacity: red {r}");

    let quick = CheckOptions {
        pictures: false,
        audio: false,
        frames: None,
        ..Default::default()
    };
    assert_eq!(check(&centered, &quick).unwrap(), []);
    let codes = |position: &str| {
        check(&timeline(position), &quick)
            .unwrap()
            .iter()
            .map(|finding| finding.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(codes("[0.9, 0]"), ["text_clipped"]);
    // Sliding the text down, it is first fine, then outside the title-safe
    // margin, then too close to the edge, then cut off.
    let mut seen: Vec<Vec<&str>> = (0..100)
        .map(|step| codes(&format!("[0, {}]", step as f64 / 100.0)))
        .collect();
    seen.dedup();
    assert_eq!(
        seen,
        [
            vec![],
            vec!["unsafe_area"],
            vec!["text_near_edge"],
            vec!["text_clipped"]
        ]
    );
    // An animated position is judged at its worst keyframe.
    assert_eq!(
        codes(r#"[{"t": 0, "v": [0, 0]}, {"t": 1, "v": [0, 0.99]}]"#),
        ["text_clipped"]
    );
    // A turned text is judged by the upright box around it: standing on
    // end, the wide title no longer fits the picture's height.
    let turned = |rotation: &str| {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}}, "assets": {{}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [
                    {{"id": "title", "text": {{"content": "HELLO", "size": 0.4}}, "start": 0, "duration": 1, "rotation": {rotation}}}]}}]}}"#
        );
        std::fs::write(dir.join("turned.json"), json).unwrap();
        let timeline = dukcut_engine::load(&dir.join("turned.json")).unwrap();
        check(&timeline, &quick)
            .unwrap()
            .iter()
            .map(|finding| finding.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(turned("180"), Vec::<&str>::new());
    assert_eq!(turned("90"), ["text_clipped"]);
    assert_eq!(
        turned(r#"[{"t": 0, "v": 0}, {"t": 1, "v": 180}]"#),
        ["text_clipped"],
        "an animated turn is judged on its way between keys"
    );
}

#[test]
fn shapes_are_drawn_where_they_are_placed() {
    let dir = workspace("shapes");
    let timeline = load_with_assets(
        &dir,
        "",
        r##"{"id": "back", "kind": "video", "clips": [
               {"id": "band", "shape": {"size": [1, 0.5], "color": "#ffffff"}, "start": 0, "duration": 1, "position": [0, 0.5]}]},
           {"id": "front", "kind": "video", "clips": [
               {"id": "disc", "shape": {"kind": "ellipse", "size": [0.25, 0.4444], "color": "#000000"}, "start": 0, "duration": 1,
                "position": [0, 0.5], "opacity": 0.5}]}"##,
    );
    let picture = stills::frame(&timeline, 0, None).unwrap();
    let red = |x: u32, y: u32| picture.pixel(x, y)[0] as i32;
    // Top half: background. Bottom half: the white band, with a half-opaque
    // black disc 80 pixels across in its middle.
    assert!(red(160, 40) < 8, "{}", red(160, 40));
    assert!(red(20, 135) > 247, "{}", red(20, 135));
    assert!((red(160, 135) - 128).abs() < 8, "{}", red(160, 135));
    assert!((red(190, 135) - 128).abs() < 8, "{}", red(190, 135));
    assert!(red(210, 135) > 247, "{}", red(210, 135));
    // The disc is round: its corner of the bounding box stays white.
    assert!(red(125, 100) > 247, "{}", red(125, 100));

    let problems = {
        let json = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30}, "assets": {},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "flat", "shape": {"size": [0, 1]}, "start": 0, "duration": 1},
                {"id": "both", "shape": {"size": [1, 1]}, "text": {"content": "x"}, "start": 1, "duration": 1}]}]}"#;
        std::fs::write(dir.join("bad.json"), json).unwrap();
        dukcut_engine::load(&dir.join("bad.json")).unwrap_err()
    };
    let codes: Vec<&str> = problems.iter().map(|issue| issue.code).collect();
    assert_eq!(codes, ["invalid_value", "invalid_clip"]);
}

#[test]
fn lines_arrows_and_paths_are_drawn_where_they_are_placed() {
    let dir = workspace("lines");
    // On a 320×180 canvas: a line 18 px thick across the middle half, the
    // same line moved down a quarter of the canvas, an arrow pointing down
    // on the right, and a triangle that keeps its proportions in its box.
    let timeline = load_with_assets(
        &dir,
        "",
        r##"{"id": "v", "kind": "video", "clips": [
               {"id": "line", "shape": {"kind": "line", "points": [[-0.5, 0], [0.5, 0]], "width": 0.1}, "start": 0, "duration": 1},
               {"id": "moved", "shape": {"kind": "line", "points": [[-0.5, 0], [0.5, 0]], "width": 0.1}, "start": 1, "duration": 1,
                "position": [0, 0.5]},
               {"id": "arrow", "shape": {"kind": "arrow", "points": [[0.5, -0.5], [0.5, 0.5]], "width": 0.05,
                "outline": 0.012, "outline_color": "#ffffff", "color": "#000000"}, "start": 2, "duration": 1},
               {"id": "corner", "shape": {"kind": "path", "size": [0.5, 0.5], "path": "M0 0 L10 0 L0 10 Z"}, "start": 3, "duration": 1},
               {"id": "ring", "shape": {"kind": "path", "size": [1, 0.5], "fill_rule": "evenodd",
                "path": "M0 12a12 12 0 1 0 24 0a12 12 0 1 0 -24 0z M6 12a6 6 0 1 0 12 0a6 6 0 1 0 -12 0z"},
                "start": 4, "duration": 1, "position": [0.5, 0]}]}"##,
    );
    let red = |frame: i64, x: u32, y: u32| {
        stills::frame(&timeline, frame, None).unwrap().pixel(x, y)[0] as i32
    };
    let (lit, dark) = (|v: i32| v > 247, |v: i32| v < 8);
    // The line: rows 81 to 99, from x 80 to 240 plus a round end on each side.
    assert!(lit(red(0, 160, 90)) && lit(red(0, 160, 83)) && lit(red(0, 160, 97)));
    assert!(dark(red(0, 160, 78)) && dark(red(0, 160, 101)));
    assert!(lit(red(0, 74, 90)) && dark(red(0, 68, 90)));
    assert!(lit(red(0, 245, 90)) && dark(red(0, 251, 90)));
    assert!(dark(red(0, 72, 82)), "the ends are round");
    // `position` moves it from where its points are.
    assert!(dark(red(30, 160, 90)) && lit(red(30, 160, 135)));
    // The arrow: a 9 px line down x = 240 with a white border about 2 px
    // wide, and a head 27 px long and 27 px across that ends at y = 135.
    assert!(dark(red(60, 240, 80)) && lit(red(60, 236, 80)) && lit(red(60, 243, 80)));
    assert!(dark(red(60, 232, 80)) && dark(red(60, 248, 80)));
    assert!(dark(red(60, 240, 115)), "{}", red(60, 240, 115));
    assert!(lit(red(60, 231, 109)) && lit(red(60, 249, 109)));
    assert!(dark(red(60, 240, 138)) && dark(red(60, 252, 125)));
    // The triangle is 90 px on each side, in the middle of the canvas.
    assert!(lit(red(90, 120, 50)) && lit(red(90, 195, 48)) && lit(red(90, 118, 125)));
    assert!(dark(red(90, 200, 130)) && dark(red(90, 110, 90)) && dark(red(90, 170, 100)));
    // The ring: a disc 90 px across centered on (240, 90) with a hole half as wide.
    assert!(lit(red(120, 240, 55)) && lit(red(120, 205, 90)) && lit(red(120, 275, 90)));
    assert!(dark(red(120, 240, 90)) && dark(red(120, 225, 90)) && dark(red(120, 190, 90)));
}

#[test]
fn a_mask_can_grow_from_nothing() {
    // White on black: an ellipse that grows from no size at all shows
    // nothing at first, not even a dot; inverted, it hides nothing.
    let dir = workspace("mask-reveal");
    let timeline = load_with_assets(
        &dir,
        "",
        r##"{"id": "v", "kind": "video", "clips": [
            {"id": "grow", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 0, "duration": 1,
             "mask": {"kind": "ellipse", "size": [{"t": 0, "v": [0, 0]}, {"t": 1, "v": [1, 1]}]}},
            {"id": "hole", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 1, "duration": 1,
             "mask": {"kind": "ellipse", "size": [0, 0], "invert": true}}]}"##,
    );
    let first = stills::frame(&timeline, 0, None).unwrap();
    let brightest = (0..320)
        .flat_map(|x| (0..180).map(move |y| (x, y)))
        .map(|(x, y)| first.pixel(x, y)[0])
        .max();
    assert_eq!(brightest, Some(0));
    let grown = stills::frame(&timeline, 15, None).unwrap();
    assert!(grown.pixel(160, 90)[0] > 250);
    let hole = stills::frame(&timeline, 30, None).unwrap();
    assert!(hole.pixel(160, 90)[0] > 250);
}

#[test]
fn a_mask_cuts_a_clip_to_a_shape() {
    let dir = workspace("masks");
    make_clip(&dir.join("a.mp4"), 30, 30, &options(), |_| 235, |_| 0.0);
    let mask = |mask: &str, start: u32| {
        format!(
            r#"{{"id": "m{start}", "asset": "a", "start": {start}, "duration": 1, "in": 0, "mask": {mask}}}"#
        )
    };
    let clips = [
        // An ellipse half as wide and tall as the picture, in its middle.
        mask(r#"{"kind": "ellipse", "size": [0.5, 0.5]}"#, 0),
        // The same, cutting a hole.
        mask(
            r#"{"kind": "ellipse", "size": [0.5, 0.5], "invert": true}"#,
            1,
        ),
        // The left half, with a 36 px soft edge down the middle.
        mask(
            r#"{"size": [0.5, 2], "position": [-0.5, 0], "feather": 0.2}"#,
            2,
        ),
        // A triangle in the top-left half of a square in the middle.
        mask(
            r#"{"kind": "path", "path": "M0 0h10L0 10z", "size": [1, 0.5]}"#,
            3,
        ),
    ];
    let timeline = load_with_assets(
        &dir,
        r#""a": {"path": "a.mp4"}"#,
        &format!(
            r##"{{"id": "v", "kind": "video", "clips": [{},
                {{"id": "scaled", "asset": "a", "start": 4, "duration": 1, "scale": 0.5, "position": [0.5, 0.5],
                  "mask": {{"kind": "ellipse"}}}},
                {{"id": "shape", "shape": {{"size": [0.5, 1], "color": "#ffffff"}}, "start": 5, "duration": 1,
                  "mask": {{"size": [1, 0.5], "position": [0, -0.5]}}}},
                {{"id": "moving", "asset": "a", "start": 6, "duration": 1, "in": 0,
                  "mask": {{"kind": "ellipse", "size": [0.25, 0.5],
                           "position": [{{"t": 0, "v": [-0.5, 0]}}, {{"t": 1, "v": [0.5, 0]}}]}}}}]}}"##,
            clips.join(",")
        ),
    );
    let red = |frame: i64, x: u32, y: u32| {
        stills::frame(&timeline, frame, None).unwrap().pixel(x, y)[0] as i32
    };
    let (lit, dark) = (|v: i32| v > 247, |v: i32| v < 8);
    // The ellipse is 160×90 about (160, 90).
    assert!(lit(red(0, 160, 90)) && lit(red(0, 85, 90)) && lit(red(0, 160, 50)));
    assert!(dark(red(0, 75, 90)) && dark(red(0, 160, 40)) && dark(red(0, 90, 55)));
    assert!(dark(red(30, 160, 90)) && dark(red(30, 85, 90)));
    assert!(lit(red(30, 75, 90)) && lit(red(30, 10, 10)));
    // The soft edge goes from opaque to clear over 36 px about x = 160.
    assert!(lit(red(60, 135, 90)) && dark(red(60, 185, 90)));
    let (before, middle, after) = (red(60, 150, 90), red(60, 160, 90), red(60, 170, 90));
    assert!((middle - 128).abs() < 12, "{middle}");
    assert!(
        before > middle + 40 && middle > after + 40,
        "{before} {after}"
    );
    assert!(lit(red(60, 135, 5)), "it is soft only where the edge is");
    // The triangle spans x 115 to 205 and y 45 to 135.
    assert!(lit(red(90, 120, 50)) && dark(red(90, 200, 130)) && dark(red(90, 100, 50)));
    // A mask follows its clip: here a 160×90 picture about (240, 135).
    assert!(lit(red(120, 240, 135)) && lit(red(120, 165, 135)) && dark(red(120, 165, 95)));
    assert!(dark(red(120, 80, 45)));
    // A shape is masked in its own box: the top half of a 160×180 bar.
    assert!(lit(red(150, 160, 45)) && dark(red(150, 160, 135)) && dark(red(150, 40, 45)));

    // An animated mask moves over its clip: from the left to the right.
    assert!(lit(red(180, 80, 90)) && dark(red(180, 240, 90)));
    assert!(lit(red(195, 160, 90)) && dark(red(195, 80, 90)));
    assert!(lit(red(209, 236, 90)) && dark(red(209, 160, 90)));

    // A masked clip is drawn, never copied from its source.
    let output = dir.join("out.mp4");
    let stats = dukcut_engine::render(
        &timeline,
        &output,
        &RenderOptions {
            encode: options(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(stats.copied, 0);
    let mut reader = VideoReader::open(&output).unwrap();
    assert!(luma(&mut reader, 15, 160, 90) > 225);
    assert!(luma(&mut reader, 15, 40, 90) < 24);
}

#[test]
fn an_svg_file_is_an_asset_drawn_sharp_at_the_canvas_size() {
    let dir = workspace("svg");
    // 32×18 units: a white left half, and a ring on the right that is
    // stroked, which only a whole SVG can be.
    std::fs::write(
        dir.join("logo.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18" viewBox="0 0 32 18">
            <rect width="16" height="18" fill="#ffffff"/>
            <circle cx="24" cy="9" r="6" fill="none" stroke="#ffffff" stroke-width="2"/></svg>"##,
    )
    .unwrap();
    let tracks = r#"{"id": "v", "kind": "video", "clips": [
        {"id": "full", "asset": "logo", "start": 0, "duration": 1},
        {"id": "small", "asset": "logo", "start": 1, "duration": 1, "scale": 0.5, "position": [0.5, 0.5]}]}"#;
    let timeline = load_with_assets(&dir, r#""logo": {"path": "logo.svg"}"#, tracks);
    let red = |frame: i64, x: u32, y: u32| {
        stills::frame(&timeline, frame, None).unwrap().pixel(x, y)[0] as i32
    };
    let (lit, dark) = (|v: i32| v > 247, |v: i32| v < 8);
    // Ten canvas pixels per unit, with edges as sharp as the canvas allows.
    assert!(lit(red(0, 40, 90)) && lit(red(0, 157, 90)) && dark(red(0, 163, 90)));
    // The ring is 20 px wide about a circle of radius 60 centered on (240, 90),
    // and what it leaves clear shows the background.
    assert!(lit(red(0, 300, 90)) && lit(red(0, 240, 30)) && lit(red(0, 183, 90)));
    assert!(dark(red(0, 240, 90)) && dark(red(0, 285, 90)) && dark(red(0, 170, 10)));
    // It is placed like any picture.
    assert!(lit(red(30, 200, 135)) && dark(red(30, 280, 135)) && dark(red(30, 40, 90)));

    // It is drawn once, and again only when the file changes.
    let drawn = || std::fs::read_dir(dir.join(".dukcut/svg")).unwrap().count();
    assert_eq!(drawn(), 1);
    load_with_assets(&dir, r#""logo": {"path": "logo.svg"}"#, tracks);
    assert_eq!(drawn(), 1);
    std::fs::write(dir.join("logo.svg"), "<svg><rect").unwrap();
    std::fs::write(
        dir.join("project.json"),
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30}, "assets": {"logo": {"path": "logo.svg"}},
            "tracks": [{"id": "v", "kind": "video", "clips": [{"id": "c", "asset": "logo", "start": 0, "duration": 1}]}]}"#,
    )
    .unwrap();
    let problems = dukcut_engine::load(&dir.join("project.json")).unwrap_err();
    assert_eq!(problems[0].code, "asset_unreadable");
    assert!(
        problems[0].message.contains("not a valid SVG"),
        "{}",
        problems[0].message
    );
}

#[test]
fn crop_shows_part_of_a_picture_and_radius_rounds_its_corners() {
    let dir = workspace("crop");
    // A 64×64 opaque picture: white left half, black right half.
    let file = std::fs::File::create(dir.join("halves.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 64, 64);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|i| if i % 64 < 32 { [255; 3] } else { [0; 3] })
        .collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#808080"},
        "assets": {"halves": {"path": "halves.png"}}, "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "left", "asset": "halves", "start": 0, "duration": 1, "crop": [0, 0, 0.5, 1], "fit": "stretch"},
            {"id": "right", "asset": "halves", "start": 1, "duration": 1, "crop": [0.5, 0, 0.5, 1], "fit": "stretch"},
            {"id": "round", "asset": "halves", "start": 2, "duration": 1, "crop": [0, 0, 0.5, 1], "radius": 0.25}]}]}"##;
    std::fs::write(dir.join("project.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let red = |frame: i64, x: u32, y: u32| {
        stills::frame(&timeline, frame, None).unwrap().pixel(x, y)[0] as i32
    };

    // Each half, stretched over the whole canvas.
    assert!(red(10, 5, 5) > 245 && red(10, 315, 175) > 245);
    assert!(red(40, 5, 5) < 10 && red(40, 315, 175) < 10);

    // The left half, 32×64, contain-fits to 90×180 at x 115..205, with
    // corners rounded 45 px: its corner shows the background.
    let round = stills::frame(&timeline, 70, None).unwrap();
    let at = |x: u32, y: u32| round.pixel(x, y)[0] as i32;
    assert!(at(160, 90) > 245, "middle {}", at(160, 90));
    assert!(at(160, 2) > 245, "top edge {}", at(160, 2));
    assert!((at(117, 2) - 128).abs() < 8, "corner {}", at(117, 2));
    assert!((at(100, 90) - 128).abs() < 8, "outside {}", at(100, 90));

    // Animated: the crop jumps from the left half to the right one, the
    // corners go from square to round, and a shape goes from black to white.
    let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#808080"},
        "assets": {"halves": {"path": "halves.png"}}, "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "jump", "asset": "halves", "start": 0, "duration": 1, "fit": "stretch",
             "crop": [{"t": 0, "v": [0, 0, 0.5, 1], "ease": "hold"}, {"t": 0.5, "v": [0.5, 0, 0.5, 1]}]},
            {"id": "pan", "asset": "halves", "start": 1, "duration": 1, "fit": "stretch",
             "crop": [{"t": 0, "v": [0, 0, 0.5, 1]}, {"t": 1, "v": [0.5, 0, 0.5, 1]}]},
            {"id": "round", "asset": "halves", "start": 2, "duration": 1, "crop": [0, 0, 0.5, 1],
             "radius": [{"t": 0, "v": 0}, {"t": 1, "v": 0.25}]},
            {"id": "tint", "shape": {"size": [1, 1], "color": [{"t": 0, "v": "#000000"}, {"t": 1, "v": "#ffffff"}]},
             "start": 3, "duration": 1}]}]}"##;
    std::fs::write(dir.join("moving.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("moving.json")).unwrap();
    let red = |frame: i64, x: u32, y: u32| {
        stills::frame(&timeline, frame, None).unwrap().pixel(x, y)[0] as i32
    };
    assert!(red(14, 160, 90) > 245 && red(15, 160, 90) < 10);
    // Half way through the pan the crop is the middle of the picture: white
    // on its left, black on its right.
    assert!(red(45, 80, 90) > 245 && red(45, 240, 90) < 10);
    assert!(red(31, 240, 90) > 245 && red(59, 80, 90) < 10);
    // The corner at (117, 2) is picture at first and background at the end.
    assert!(red(60, 117, 2) > 245, "square {}", red(60, 117, 2));
    assert!(
        (red(89, 117, 2) - 128).abs() < 8,
        "round {}",
        red(89, 117, 2)
    );
    let tints: Vec<i32> = [90, 105, 119].map(|frame| red(frame, 160, 90)).into();
    assert!(
        tints[0] < 8 && (tints[1] - 128).abs() < 8 && tints[2] > 240,
        "{tints:?}"
    );

    // A render in cached pieces shows the same as a still of each frame.
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    dukcut_engine::render(&timeline, &dir.join("moving.mp4"), &options).unwrap();
    let mut reader = VideoReader::open(dir.join("moving.mp4")).unwrap();
    assert!(luma(&mut reader, 45, 80, 90) > 225 && luma(&mut reader, 45, 240, 90) < 26);
    assert!((luma(&mut reader, 105, 160, 90) - 126).abs() < 10);

    let problems = {
        let json = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30}, "assets": {"halves": {"path": "halves.png"}},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "past", "asset": "halves", "start": 0, "duration": 1, "crop": [0.6, 0, 0.5, 1]},
                {"id": "shaped", "shape": {"size": [1, 1]}, "start": 1, "duration": 1, "radius": 0.1},
                {"id": "wide", "asset": "halves", "start": 2, "duration": 1, "crop": [{"t": 0, "v": [0, 0, 1, 1]}, {"t": 1, "v": [0.5, 0, 1, 1]}]},
                {"id": "sharp", "asset": "halves", "start": 3, "duration": 1, "radius": [{"t": 1, "v": 0}, {"t": 0, "v": 1}]}]}]}"#;
        std::fs::write(dir.join("bad.json"), json).unwrap();
        dukcut_engine::load(&dir.join("bad.json")).unwrap_err()
    };
    let paths: Vec<&str> = problems.iter().map(|issue| issue.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/tracks/0/clips/0/crop",
            "/tracks/0/clips/1/radius",
            "/tracks/0/clips/2/crop",
            "/tracks/0/clips/3/radius"
        ]
    );
}

#[test]
fn rotation_shadow_and_outline_change_the_picture() {
    let dir = workspace("rotation");
    // A 64×32 opaque picture: white left half, black right half.
    let file = std::fs::File::create(dir.join("halves.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 64, 32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (0..64 * 32)
        .flat_map(|i| if i % 64 < 32 { [255; 3] } else { [0; 3] })
        .collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    // Shapes 80 px square on a 320×180 canvas.
    let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#808080"},
        "assets": {"halves": {"path": "halves.png"}}, "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "turned", "asset": "halves", "start": 0, "duration": 1, "scale": 0.5, "rotation": 90},
            {"id": "diamond", "shape": {"size": [0.25, 0.4444], "color": "#ffffff"}, "start": 1, "duration": 1, "rotation": 45},
            {"id": "shaded", "shape": {"size": [0.25, 0.4444], "color": "#ffffff"}, "start": 2, "duration": 1,
             "shadow": {"color": "#ff0000", "opacity": 1, "offset": [0.1, 0.1], "blur": 0}},
            {"id": "framed", "shape": {"size": [0.25, 0.4444], "color": "#ffffff", "radius": 0.05,
             "outline": 0.05, "outline_color": "#0000ff"}, "start": 3, "duration": 1},
            {"id": "ring", "shape": {"kind": "ellipse", "size": [0.25, 0.4444], "color": "#ffffff",
             "outline": 0.05, "outline_color": "#0000ff"}, "start": 4, "duration": 1}]}]}"##;
    std::fs::write(dir.join("project.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let picture = |frame: i64| stills::frame(&timeline, frame, None).unwrap();
    let gray = |[r, g, b]: [u8; 3]| [r, g, b].iter().all(|c| (*c as i32 - 128).abs() < 8);
    let white = |[r, g, b]: [u8; 3]| r > 245 && g > 245 && b > 245;

    // 160×80 placed, then stood up: 80 wide and 160 tall, its left half on top.
    let turned = picture(10);
    assert!(white(turned.pixel(160, 40)) && white(turned.pixel(125, 15)));
    assert!(turned.pixel(160, 140)[0] < 10 && turned.pixel(195, 165)[0] < 10);
    assert!(
        gray(turned.pixel(110, 90)) && gray(turned.pixel(210, 90)),
        "beside it"
    );

    // A square turned 45° leaves the corners of its upright box alone.
    let diamond = picture(40);
    assert!(white(diamond.pixel(160, 90)) && white(diamond.pixel(160, 40)));
    for (x, y) in [(122, 52), (197, 52), (122, 127), (197, 127)] {
        assert!(gray(diamond.pixel(x, y)), "corner ({x}, {y})");
    }

    // The shadow falls 18 px right and down, under the shape.
    let shaded = picture(70);
    assert!(white(shaded.pixel(160, 90)));
    let [r, g, b] = shaded.pixel(205, 120);
    assert!(r > 200 && g < 40 && b < 40, "shadow {r} {g} {b}");
    assert!(gray(shaded.pixel(115, 60)) && gray(shaded.pixel(230, 90)));

    // A 9 px border inside the edge, around a white middle.
    for (frame, x) in [(100, 124), (130, 124)] {
        let framed = picture(frame);
        let [r, g, b] = framed.pixel(x, 90);
        assert!(
            b > 200 && r < 40 && g < 40,
            "frame {frame}: border {r} {g} {b}"
        );
        assert!(white(framed.pixel(160, 90)), "frame {frame}");
        assert!(gray(framed.pixel(118, 90)), "frame {frame}: outside");
    }
}

#[test]
fn anchor_non_uniform_scale_and_negative_flip_transform_pictures_and_adjustments() {
    let dir = workspace("anchor_scale_flip");
    // 64×64 asymmetric picture: red top-left, green top-right, blue bottom-left, white bottom-right.
    let file = std::fs::File::create(dir.join("quads.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 64, 64);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (0..64)
        .flat_map(|y| {
            (0..64).flat_map(move |x| match (x < 32, y < 32) {
                (true, true) => [255, 0, 0],
                (false, true) => [0, 255, 0],
                (true, false) => [0, 0, 255],
                (false, false) => [255, 255, 255],
            })
        })
        .collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();

    // Canvas 320×180, gray background. Base contain-fit of 64×64 is 180×180 at x 70..250, y 0..180.
    // A 0.5×0.5 shape is 160×90 centered at (160, 90): x 80..240, y 45..135.
    let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#808080"},
        "assets": {"quads": {"path": "quads.png"}},
        "tracks": [
            {"id": "v", "kind": "video", "clips": [
                {"id": "pin_bottom", "shape": {"size": [0.5, 0.5], "color": "#ffffff"},
                 "start": 0, "duration": 1, "anchor": [0, 1], "scale": [1, 0.5]},
                {"id": "hinge_left", "shape": {"size": [0.5, 0.5], "color": "#ffffff"},
                 "start": 1, "duration": 1, "anchor": [-1, 0], "rotation": 90},
                {"id": "squash", "shape": {"size": [0.25, 0.5], "color": "#ffffff"},
                 "start": 2, "duration": 1, "scale": [2, 0.5]},
                {"id": "flip_x", "asset": "quads", "start": 3, "duration": 1, "scale": [-1, 1]},
                {"id": "flip_y", "asset": "quads", "start": 4, "duration": 1, "scale": [1, -1]},
                {"id": "card_flip", "asset": "quads", "start": 5, "duration": 1,
                 "scale": [{"t": 0, "v": [1, 1]}, {"t": 1, "v": [-1, 1]}]},
                {"id": "base_for_adj", "asset": "quads", "start": 6, "duration": 1}
            ]},
            {"id": "adj", "kind": "video", "clips": [
                {"id": "adj_flip", "adjustment": {}, "start": 6, "duration": 1, "scale": [-1, 1]}
            ]}
        ]}"##;
    std::fs::write(dir.join("project.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let picture = |frame: i64| stills::frame(&timeline, frame, None).unwrap();
    let gray = |[r, g, b]: [u8; 3]| [r, g, b].iter().all(|c| (*c as i32 - 128).abs() < 10);
    let white = |[r, g, b]: [u8; 3]| r > 240 && g > 240 && b > 240;
    let red = |[r, g, b]: [u8; 3]| r > 210 && g < 40 && b < 40;
    let green = |[r, g, b]: [u8; 3]| g > 210 && r < 40 && b < 40;
    let blue = |[r, g, b]: [u8; 3]| b > 210 && r < 40 && g < 40;

    // 1. anchor [0, 1] with scale [1, 0.5]: bottom stays pinned at y = 135, so y spans 90..135.
    let pinned = picture(5);
    assert!(gray(pinned.pixel(160, 70)), "above halved box");
    assert!(white(pinned.pixel(160, 112)), "inside bottom half");
    assert!(white(pinned.pixel(160, 130)), "near pinned bottom edge");
    assert!(gray(pinned.pixel(160, 142)), "below pinned bottom edge");

    // 2. anchor [-1, 0] (x=80, y=90) with rotation 90° clockwise:
    //    center swings from (160, 90) down to (80, 170), so box covers x 35..125, y 90..180.
    let hinged = picture(35);
    assert!(gray(hinged.pixel(160, 90)), "old center is now empty");
    assert!(gray(hinged.pixel(80, 60)), "above hinge");
    assert!(white(hinged.pixel(80, 140)), "swung below left hinge");

    // 3. Non-uniform scale [2, 0.5] on 80×90 shape -> 160×45 centered at (160, 90): x 80..240, y 67.5..112.5.
    let squashed = picture(65);
    assert!(white(squashed.pixel(95, 90)) && white(squashed.pixel(225, 90)));
    assert!(gray(squashed.pixel(160, 55)) && gray(squashed.pixel(160, 125)));

    // 4. Horizontal flip [-1, 1]: top-left becomes green, top-right red, bottom-left white, bottom-right blue.
    let fx = picture(95);
    assert!(green(fx.pixel(115, 45)), "top-left {:?}", fx.pixel(115, 45));
    assert!(red(fx.pixel(205, 45)), "top-right {:?}", fx.pixel(205, 45));
    assert!(
        white(fx.pixel(115, 135)),
        "bottom-left {:?}",
        fx.pixel(115, 135)
    );
    assert!(
        blue(fx.pixel(205, 135)),
        "bottom-right {:?}",
        fx.pixel(205, 135)
    );

    // 5. Vertical flip [1, -1]: top-left becomes blue, top-right white, bottom-left red, bottom-right green.
    let fy = picture(125);
    assert!(blue(fy.pixel(115, 45)), "top-left {:?}", fy.pixel(115, 45));
    assert!(
        white(fy.pixel(205, 45)),
        "top-right {:?}",
        fy.pixel(205, 45)
    );
    assert!(
        red(fy.pixel(115, 135)),
        "bottom-left {:?}",
        fy.pixel(115, 135)
    );
    assert!(
        green(fy.pixel(205, 135)),
        "bottom-right {:?}",
        fy.pixel(205, 135)
    );

    // 6. Animated card flip from [1, 1] to [-1, 1]: t=0 unflipped, t=0.5 (frame 165) edge-on (gray), t=1 flipped.
    let start_flip = picture(150);
    assert!(red(start_flip.pixel(115, 45)));
    let mid_flip = picture(165);
    assert!(gray(mid_flip.pixel(160, 90)), "zero-width midpoint");
    let end_flip = picture(179);
    assert!(green(end_flip.pixel(120, 45)));

    // 7. Adjustment clip horizontal flip mirrors the base layer beneath it.
    let adj_fx = picture(185);
    assert!(green(adj_fx.pixel(115, 45)));
    assert!(red(adj_fx.pixel(205, 45)));
    assert!(white(adj_fx.pixel(115, 135)));
    assert!(blue(adj_fx.pixel(205, 135)));
}

#[test]
fn svg_layers_keep_the_parent_transform_and_shared_paint() {
    let dir = workspace("svg_layers");
    std::fs::write(dir.join("art.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 18" width="32" height="18">
      <defs><linearGradient id="ice"><stop stop-color="white"/><stop offset="1" stop-color="white"/></linearGradient></defs>
      <rect id="left" width="12" height="18" fill="white"/>
      <g transform="translate(16 0)" fill="url(#ice)">
        <rect id="middle" width="8" height="18"/><rect id="right" x="8" width="8" height="18"/>
      </g></svg>"##).unwrap();
    let assets =
        r#""a":{"path":"art.svg","svg_layer":"middle"},"b":{"path":"art.svg","svg_layer":"left"}"#;
    let tracks = r#"{"id":"video","kind":"video","clips":[
        {"id":"one","asset":"a","start":0,"duration":1},{"id":"two","asset":"b","start":1,"duration":1}]}"#;
    let timeline = load_with_assets(&dir, assets, tracks);
    let first = stills::frame(&timeline, 0, None).unwrap();
    assert!(first.pixel(200, 90)[0] > 245);
    assert!(first.pixel(60, 90)[0] < 10 && first.pixel(280, 90)[0] < 10);
    let second = stills::frame(&timeline, 30, None).unwrap();
    assert!(second.pixel(60, 90)[0] > 245 && second.pixel(200, 90)[0] < 10);
}
