//! `matte` and `luma_key`: a clip shown only through what another track
//! draws (its alpha or its brightness, inverted, moving, inside a
//! composition), dark or bright parts keyed out with a clean soft edge and
//! no dark fringe, and the copy plan, the piece cache and `changed_frames`
//! kept honest.

use crate::common;

use std::path::Path;

use common::{has_font, options, workspace};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, Writer};

/// A 64×36 project at 30 fps with `background` (`"transparent"` or a
/// color), its compositions and tracks.
fn load(dir: &Path, name: &str, background: &str, compositions: &str, tracks: &str) -> Timeline {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30, "background": "{background}"}},
            "assets": {{"shot": {{"path": "shot.mp4"}}}},
            "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"#
    );
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// How opaque each pixel of frame `frame` of a transparent timeline is.
fn alpha(timeline: &Timeline, frame: i64) -> Vec<u8> {
    stills::frame(timeline, frame, None).unwrap().alpha.unwrap()
}

/// The largest difference between two planes.
fn apart(a: &[u8], b: impl IntoIterator<Item = u8>) -> i32 {
    a.iter()
        .zip(b)
        .map(|(&a, b)| (a as i32 - b as i32).abs())
        .max()
        .unwrap()
}

/// A full-canvas shape: `fill` is its `color` or `gradient` field.
fn card(id: &str, fill: &str, start: f64, more: &str) -> String {
    format!(
        r#"{{"id": "{id}", "shape": {{"size": [1, 1], {fill}}}, "start": {start}, "duration": 1{more}}}"#
    )
}

const WHITE: &str = r##""color": "#ffffff""##;
const GREEN: &str = r##""color": "#00ff00""##;
const RAMP: &str = r##""gradient": {"angle": 90, "stops": ["#000000", "#ffffff"]}"##;

#[test]
fn text_shows_a_clip_through_its_letters_and_is_not_drawn_itself() {
    if !has_font() {
        return;
    }
    let dir = workspace("matte_text");
    let text = |id: &str| {
        format!(
            r##"{{"id": "{id}", "text": {{"content": "HI", "size": 0.8, "color": "#ff0000"}}, "start": 0, "duration": 1}}"##
        )
    };
    let alone = load(
        &dir,
        "alone",
        "transparent",
        "",
        &format!(
            r#"{{"id": "words", "kind": "video", "clips": [{}]}}"#,
            text("t")
        ),
    );
    let matted = |invert: bool| {
        load(
            &dir,
            &format!("matted_{invert}"),
            "transparent",
            "",
            &format!(
                r#"{{"id": "fill", "kind": "video", "clips": [{}]}},
                   {{"id": "words", "kind": "video", "clips": [{}]}}"#,
                card(
                    "inside",
                    GREEN,
                    0.0,
                    &format!(r#", "matte": {{"track": "words", "invert": {invert}}}"#)
                ),
                text("t")
            ),
        )
    };
    let ink = alpha(&alone, 10);
    assert!(ink.contains(&255) && ink.contains(&0));
    assert!(
        ink.iter().filter(|&&a| a > 0 && a < 255).count() > 20,
        "the letters have soft edges"
    );
    let through = matted(false);
    let shown = stills::frame(&through, 10, None).unwrap();
    // Exactly the letters' coverage, soft edges included.
    assert!(apart(shown.alpha.as_ref().unwrap(), ink.iter().copied()) <= 1);
    // Green wherever it shows, even where only partly: no red letter
    // drawn, and no fringe of another color at the edges.
    for (at, &a) in shown.alpha.as_ref().unwrap().iter().enumerate() {
        if a >= 64 {
            let [r, g, b] = shown.pixel(at as u32 % 64, at as u32 / 64);
            assert!(r < 24 && g > 230 && b < 24, "{:?} at {at}", [r, g, b]);
        }
    }
    let hole = alpha(&matted(true), 10);
    assert!(apart(&hole, ink.iter().map(|&a| 255 - a)) <= 1, "inverted");
}

#[test]
fn a_luma_matte_follows_brightness_moves_and_works_in_compositions() {
    let dir = workspace("matte_luma");
    let reference = load(
        &dir,
        "reference",
        "#000000",
        "",
        &format!(
            r#"{{"id": "ramp", "kind": "video", "clips": [{}]}}"#,
            card("r", RAMP, 0.0, "")
        ),
    );
    let brightness: Vec<u8> = {
        let image = stills::frame(&reference, 0, None).unwrap();
        (0..64 * 36)
            .map(|at| image.pixel(at % 64, at / 64)[0])
            .collect()
    };
    assert!(brightness[0] < 8 && brightness[63] > 247, "a ramp");

    // In the composition, a ramp-shaped window onto white, as above.
    let window = format!(
        r#""window": {{"tracks": [
            {{"id": "in_fill", "kind": "video", "clips": [{}]}},
            {{"id": "in_ramp", "kind": "video", "clips": [{}]}}]}}"#,
        card(
            "in_white",
            WHITE,
            0.0,
            r#", "matte": {"track": "in_ramp", "from": "luma"}"#
        ),
        card("in_r", RAMP, 0.0, ""),
    );
    let bar = r##"{"id": "bar", "shape": {"size": [0.25, 1], "color": "#808080"}, "start": 1, "duration": 1,
        "position": [{"t": 0, "v": [-0.75, 0]}, {"t": 1, "v": [0.75, 0]}]}"##;
    let timeline = load(
        &dir,
        "matted",
        "transparent",
        &window,
        &format!(
            r#"{{"id": "fill", "kind": "video", "clips": [{}, {}]}},
               {{"id": "lit", "kind": "video", "clips": [{}]}},
               {{"id": "moving", "kind": "video", "clips": [{}]}},
               {{"id": "nested", "kind": "video", "clips": [
                   {{"id": "as_is", "composition": "window", "start": 2, "duration": 1}},
                   {{"id": "half", "composition": "window", "start": 3, "duration": 1, "scale": 0.5}}]}},
               {{"id": "hole", "kind": "video", "clips": [{}]}},
               {{"id": "ramp_again", "kind": "video", "clips": [{}]}}"#,
            card(
                "white",
                WHITE,
                0.0,
                r#", "matte": {"track": "lit", "from": "luma"}"#
            ),
            card("slit", WHITE, 1.0, r#", "matte": {"track": "moving"}"#),
            card("r", RAMP, 0.0, ""),
            bar,
            card(
                "holed",
                WHITE,
                4.0,
                r#", "matte": {"track": "ramp_again", "from": "luma", "invert": true}"#
            ),
            card("r2", RAMP, 4.0, ""),
        ),
    );
    // The ramp's brightness becomes the white card's opacity, and the
    // ramp itself is not drawn.
    assert!(apart(&alpha(&timeline, 0), brightness.iter().copied()) <= 1);
    assert!(
        apart(&alpha(&timeline, 135), brightness.iter().map(|&b| 255 - b)) <= 1,
        "inverted"
    );
    // A gray bar's coverage lets all through, wherever it has moved to.
    let row = |frame: i64| -> Vec<u8> { alpha(&timeline, frame)[18 * 64..19 * 64].to_vec() };
    let (first, last) = (row(30), row(59));
    assert_eq!((first[4], first[60]), (255, 0), "{first:?}");
    assert_eq!((last[4], last[60]), (0, 255), "{last:?}");
    // Inside a composition, drawn straight onto the canvas or apart.
    assert!(apart(&alpha(&timeline, 75), brightness.iter().copied()) <= 1);
    let half = alpha(&timeline, 105);
    assert_eq!(half[2 * 64 + 2], 0, "outside the half-size picture");
    assert!(
        (half[18 * 64 + 32] as i32 - 128).abs() < 12,
        "its middle is mid gray: {}",
        half[18 * 64 + 32]
    );
}

#[test]
fn a_luma_key_gives_a_soft_edge_and_no_dark_fringe() {
    let dir = workspace("luma_key");
    let compositions = format!(
        r##""ramp": {{"tracks": [{{"id": "in_ramp", "kind": "video", "clips": [{}]}}]}},
           "spark": {{"tracks": [{{"id": "in_spark", "kind": "video", "clips": [{}]}}]}}"##,
        card("r", RAMP, 0.0, ""),
        card(
            "s",
            r##""gradient": {"kind": "radial", "radius": 0.4, "stops": ["#ffd890", "#000000"]}"##,
            0.0,
            ""
        ),
    );
    let reference = load(
        &dir,
        "reference",
        "#000000",
        &compositions,
        r#"{"id": "k", "kind": "video", "clips": [{"id": "plays", "composition": "ramp", "start": 0, "duration": 1}]}"#,
    );
    let ramp = stills::frame(&reference, 0, None).unwrap();
    let level = |x: u32| ramp.pixel(x, 18)[0] as f64 / 255.0;
    let keyed = load(
        &dir,
        "keyed",
        "transparent",
        &compositions,
        r#"{"id": "k", "kind": "video", "clips": [
            {"id": "bright", "composition": "ramp", "start": 0, "duration": 1,
             "luma_key": {"threshold": 0.25, "softness": 0.5, "unmultiply": false}},
            {"id": "dark", "composition": "ramp", "start": 1, "duration": 1,
             "luma_key": {"keep": "dark", "threshold": 0.25, "softness": 0.5, "unmultiply": false}}]}"#,
    );
    let expected = |away: f64| ((away - 0.25) / 0.5).clamp(0.0, 1.0) * 255.0;
    for (frame, away) in [
        (0, &(|x| level(x)) as &dyn Fn(u32) -> f64),
        (30, &|x| 1.0 - level(x)),
    ] {
        let image = stills::frame(&keyed, frame, None).unwrap();
        let alpha = image.alpha.as_ref().unwrap();
        for x in 0..64 {
            let found = alpha[18 * 64 + x as usize] as f64;
            assert!(
                (found - expected(away(x))).abs() <= 2.0,
                "frame {frame} x {x}: {found} for {}",
                expected(away(x))
            );
            // Without unmultiplying, what shows keeps its own colors.
            if found >= 64.0 {
                let (shown, own) = (image.pixel(x, 18)[0] as i32, ramp.pixel(x, 18)[0] as i32);
                assert!((shown - own).abs() <= 4, "x {x}: {shown} for {own}");
            }
        }
    }

    // A warm spark keyed from black over a light background only ever
    // makes it brighter once unmultiplied; without, its edge is a dark
    // ring.
    let over = load(
        &dir,
        "over",
        "#c8c8c8",
        &compositions,
        r#"{"id": "k", "kind": "video", "clips": [
            {"id": "clean", "composition": "spark", "start": 0, "duration": 1, "luma_key": {"threshold": 0, "softness": 1}},
            {"id": "fringed", "composition": "spark", "start": 1, "duration": 1,
             "luma_key": {"threshold": 0, "softness": 1, "unmultiply": false}}]}"#,
    );
    let darkest = |frame: i64| {
        let image = stills::frame(&over, frame, None).unwrap();
        (0..64 * 36)
            .map(|at| {
                let [r, g, b] = image.pixel(at % 64, at / 64).map(f64::from);
                (0.2126 * r + 0.7152 * g + 0.0722 * b).round() as i32
            })
            .min()
            .unwrap()
    };
    assert!(darkest(0) >= 197, "no fringe: {}", darkest(0));
    assert!(darkest(30) < 185, "a fringe without: {}", darkest(30));
    let middle = stills::frame(&over, 0, None).unwrap().pixel(32, 18);
    assert!(
        middle[0] > 245 && middle[2] > 130,
        "the spark's core: {middle:?}"
    );
}

/// A 64×36 video of `frames` frames at 30 fps, mid gray, a keyframe every 30.
fn make_shot(path: &Path, frames: u32) {
    let encode = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    let mut writer = Writer::create(path, 64, 36, FrameRate::new(30, 1), None, &encode).unwrap();
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], strides| {
                for row in 0..36 {
                    y[row * strides[0]..][..64].fill(60 + n as u8);
                }
                for row in 0..18 {
                    u[row * strides[1]..][..32].fill(128);
                    v[row * strides[2]..][..32].fill(128);
                }
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn a_matted_clip_is_never_copied_and_its_matte_reaches_the_cache() {
    let dir = workspace("matte_cache");
    make_shot(&dir.join("shot.mp4"), 60);
    let project = |name: &str, matte: &str, size: f64| {
        load(
            &dir,
            name,
            "#000000",
            "",
            &format!(
                r#"{{"id": "v1", "kind": "video", "clips": [
                       {{"id": "c", "asset": "shot", "start": 0, "duration": 2{matte}}}]}},
                   {{"id": "window", "kind": "video", "clips": [
                       {{"id": "w", "shape": {{"size": [{size}, 1]}}, "start": 0, "duration": 2}}]}}"#
            ),
        )
    };
    let plain = load(
        &dir,
        "plain",
        "#000000",
        "",
        r#"{"id": "v1", "kind": "video", "clips": [{"id": "c", "asset": "shot", "start": 0, "duration": 2}]}"#,
    );
    let output = dir.join("out.mp4");
    let options = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |timeline: &Timeline| dukcut_engine::render(timeline, &output, &options).unwrap();
    assert_eq!(render(&plain).copied, 60);
    let matte = r#", "matte": {"track": "window"}"#;
    let narrow = project("narrow", matte, 0.5);
    let first = render(&narrow);
    assert_eq!((first.copied, first.cached), (0, 0));
    assert_eq!(render(&narrow).cached, 60);
    // Only the matte changes, and with it every frame of the clip.
    let wide = project("wide", matte, 0.75);
    assert_eq!(render(&wide).cached, 0);
    assert_eq!(
        dukcut_core::diff::changed_frames(&narrow, &wide),
        vec![0..60]
    );
    // Where the window's track draws nothing, the clip is hidden: check
    // says so.
    let late = load(
        &dir,
        "late",
        "#000000",
        "",
        r#"{"id": "v1", "kind": "video", "clips": [
               {"id": "c", "asset": "shot", "start": 0, "duration": 2, "matte": {"track": "window"}}]},
           {"id": "window", "kind": "video", "clips": [
               {"id": "w", "shape": {"size": [1, 1]}, "start": 1.5, "duration": 0.5}]}"#,
    );
    let quick = dukcut_engine::check::CheckOptions {
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let found: Vec<(&str, f64, f64)> = dukcut_engine::check::check(&late, &quick)
        .unwrap()
        .into_iter()
        .filter(|finding| finding.code == "empty_matte")
        .map(|finding| (finding.code, finding.start, finding.end))
        .collect();
    assert_eq!(found, [("empty_matte", 0.0, 1.5)]);
    // The window's own picture is never drawn: half the frame is black.
    let image = stills::frame(&narrow, 10, None).unwrap();
    assert_eq!(image.pixel(2, 18), [0, 0, 0]);
    assert!(image.pixel(32, 18)[0] > 40);
}
