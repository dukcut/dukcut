//! Variants: the project drawn whole into another canvas, cropped where
//! `focus` says or letterboxed, changed by its own operations; and export
//! presets, whose settings reach the cache keys.

use crate::common;

use std::path::{Path, PathBuf};

use common::media::tone;
use common::sound::loudness;
use common::{options, workspace};
use dukcut_core::Timeline;
use dukcut_engine::{RenderOptions, preset, stills};

/// A 64x36 picture, red on the left half (track `left`), blue on the
/// right (track `right`), with a small white square in the middle (track
/// `badge`), and a tone on track `music`; one second at 10 fps.
fn write(dir: &Path, variants: &str) -> PathBuf {
    tone(&dir.join("tone.wav"), 1.0, 440.0, |_| 0.1);
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 10}},
            "assets": {{"tone": {{"path": "tone.wav"}}}},
            "tracks": [
                {{"id": "left", "kind": "video", "clips": [{{"id": "l", "start": 0, "duration": 1,
                    "shape": {{"size": [0.5, 1], "color": "#ff0000"}}, "position": [-0.5, 0]}}]}},
                {{"id": "right", "kind": "video", "clips": [{{"id": "r", "start": 0, "duration": 1,
                    "shape": {{"size": [0.5, 1], "color": "#0000ff"}}, "position": [0.5, 0]}}]}},
                {{"id": "badge", "kind": "video", "clips": [{{"id": "b", "start": 0, "duration": 1,
                    "shape": {{"size": [0.25, 0.25]}}}}]}},
                {{"id": "music", "kind": "audio", "clips": [{{"id": "m", "asset": "tone", "start": 0, "duration": 1}}]}}
            ]{variants}}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

fn variant(path: &Path, name: &str) -> Timeline {
    dukcut_engine::load_variant(path, Some(name)).unwrap()
}

/// Which of red, blue, green, white or black the pixel is.
fn hue(timeline: &Timeline, x: u32, y: u32) -> &'static str {
    let [r, g, b] = stills::frame(timeline, 5, None).unwrap().pixel(x, y);
    match (r > 160, g > 160, b > 160) {
        (true, true, true) => "white",
        (true, false, false) => "red",
        (false, false, true) => "blue",
        (false, true, false) => "green",
        _ if r < 40 && g < 40 && b < 40 => "black",
        _ => "mixed",
    }
}

const FITS: &str = r##", "variants": {
    "middle": {"width": 36, "height": 64},
    "left": {"width": 36, "height": 64, "focus": [0, 0.5]},
    "right": {"width": 36, "height": 64, "focus": [1, 0.5]},
    "boxed": {"width": 36, "height": 64, "fit": "contain", "background": "#00ff00"},
    "vertical": {"width": 36, "height": 64, "overlay": ["badge"], "ops": [
        {"op": "remove_track", "id": "right"},
        {"op": "set", "clip": "b", "fields": {"position": [0, 0.75]}}]},
    "broken": {"width": 36, "height": 64, "ops": [{"op": "remove_track", "id": "nope"}]}
}"##;

#[test]
fn a_variant_fits_the_picture_as_it_says() {
    let dir = workspace("variants-fit");
    let path = write(&dir, FITS);

    // Cover, centred: the middle 36 of 114 pixels, red then blue.
    let middle = variant(&path, "middle");
    assert_eq!((middle.width, middle.height), (36, 64));
    assert_eq!([hue(&middle, 3, 32), hue(&middle, 32, 32)], ["red", "blue"]);
    // The white square is in the middle, as large as the picture is fitted.
    assert_eq!(hue(&middle, 18, 32), "white");
    // Focus on an edge keeps that edge in view.
    let left = variant(&path, "left");
    assert_eq!([hue(&left, 1, 32), hue(&left, 34, 32)], ["red", "red"]);
    let right = variant(&path, "right");
    assert_eq!([hue(&right, 1, 32), hue(&right, 34, 32)], ["blue", "blue"]);
    // Contain: the whole picture, 36x20, with the background around it.
    let boxed = variant(&path, "boxed");
    assert_eq!(
        [
            hue(&boxed, 18, 4),
            hue(&boxed, 3, 32),
            hue(&boxed, 32, 32),
            hue(&boxed, 18, 60)
        ],
        ["green", "red", "blue", "green"]
    );
}

#[test]
fn a_variants_operations_and_overlay_change_only_the_variant() {
    let dir = workspace("variants-ops");
    let path = write(&dir, FITS);
    let vertical = variant(&path, "vertical");
    // The right track is gone there, and the square is drawn on the
    // vertical canvas at its own size, near the bottom.
    assert_eq!(hue(&vertical, 32, 20), "black");
    assert_eq!(hue(&vertical, 3, 20), "red");
    assert_eq!(hue(&vertical, 18, 56), "white");
    assert_eq!(
        hue(&vertical, 24, 32),
        "black",
        "not in the middle any more"
    );
    // The project itself is as it was.
    let main = dukcut_engine::load(&path).unwrap();
    assert_eq!(
        [hue(&main, 50, 4), hue(&main, 32, 18), hue(&main, 10, 4)],
        ["blue", "white", "red"]
    );
    // An operation that fails says where.
    let issues = dukcut_engine::load_variant(&path, Some("broken")).unwrap_err();
    assert_eq!(issues[0].path, "/variants/broken/ops/0");
    let unknown = dukcut_engine::load_variant(&path, Some("square")).unwrap_err();
    assert_eq!(unknown[0].code, "unknown_variant");
    assert!(unknown[0].hint.as_ref().unwrap().contains("boxed, broken"));
}

#[test]
fn variants_and_presets_render_pieces_and_sound_of_their_own() {
    let dir = workspace("variants-render");
    let plain = write(&workspace("variants-render-plain"), "");
    let path = write(&dir, FITS);
    let fresh = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    // The main render does not change with a variants block beside it.
    let (one, two) = (dir.join("one.mp4"), dir.join("two.mp4"));
    dukcut_engine::render(&dukcut_engine::load(&plain).unwrap(), &one, &fresh).unwrap();
    dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &two, &fresh).unwrap();
    assert!(std::fs::read(&one).unwrap() == std::fs::read(&two).unwrap());

    let cached = RenderOptions {
        cache: Some(dir.join("cache")),
        ..fresh
    };
    let out = dir.join("out.mp4");
    let main = dukcut_engine::load(&path).unwrap();
    assert_eq!(
        dukcut_engine::render(&main, &out, &cached).unwrap().cached,
        0
    );
    let quiet = loudness(&out, 0.2, 0.5);
    // A variant shows another picture: none of its pieces is the main one's.
    let vertical = variant(&path, "middle");
    let stats = dukcut_engine::render(&vertical, &out, &cached).unwrap();
    assert_eq!((stats.frames, stats.cached), (10, 0));
    assert!(
        (loudness(&out, 0.2, 0.5) - quiet).abs() < 0.01,
        "same sound"
    );
    assert_eq!(
        dukcut_engine::render(&vertical, &out, &cached)
            .unwrap()
            .cached,
        10
    );

    // A preset encodes at its own quality, and brings the sound to its
    // loudness target: neither comes from the cache of the plain render.
    let tiktok = preset::find("tiktok").unwrap();
    let encode = tiktok.encode(&out, &options()).unwrap();
    assert_eq!(encode.crf, Some(8), "an explicit quality wins");
    let encode = tiktok
        .encode(
            &out,
            &dukcut_engine::EncodeOptions {
                crf: None,
                ..options()
            },
        )
        .unwrap();
    assert_eq!(encode.crf, Some(20));
    let mut targeted = main.clone();
    tiktok.apply(&mut targeted);
    let with = RenderOptions {
        encode,
        ..cached.clone()
    };
    assert_eq!(
        dukcut_engine::render(&targeted, &out, &with)
            .unwrap()
            .cached,
        0
    );
    assert!(
        loudness(&out, 0.2, 0.5) > quiet * 1.5,
        "brought up to -14 LUFS"
    );
    assert!(tiktok.encode(&dir.join("out.webm"), &options()).is_err());
}

#[test]
fn check_for_a_preset_reports_its_limits() {
    use dukcut_engine::check::{CheckOptions, inspect};
    let dir = workspace("variants-check");
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 64, "height": 36, "fps": 10},
            "tracks": [{"id": "v", "kind": "video", "clips": [{"id": "s", "start": 0,
                "duration": 200, "shape": {"size": [1, 1]}}]}],
            "variants": {"vertical": {"width": 36, "height": 64}}}"#,
    )
    .unwrap();
    let codes = |timeline: &Timeline, preset: &str| -> Vec<&'static str> {
        let options = CheckOptions {
            pictures: false,
            audio: false,
            preset: preset::find(preset),
            ..Default::default()
        };
        let mut codes: Vec<&str> = inspect(timeline, &options)
            .unwrap()
            .findings
            .iter()
            .map(|finding| finding.code)
            .filter(|code| code.starts_with("preset_"))
            .collect();
        codes.sort();
        codes
    };
    let main = dukcut_engine::load(&path).unwrap();
    assert_eq!(codes(&main, "shorts"), ["preset_aspect", "preset_duration"]);
    assert_eq!(codes(&main, "youtube"), Vec::<&str>::new());
    assert_eq!(
        codes(&variant(&path, "vertical"), "shorts"),
        ["preset_duration"]
    );
}

#[test]
fn a_variant_is_drawn_sharp_only_when_asked() {
    // A disc on a 16:9 canvas in a 9:16 variant, which enlarges the
    // project 1.78 times: by default the project is drawn at its own size
    // and enlarged, its edge soft, and check says so; asked to be sharp,
    // it is drawn for the size it is shown at.
    let dir = workspace("variant-sharp");
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 10},
            "tracks": [{"id": "v", "kind": "video", "clips": [{"id": "disc", "start": 0, "duration": 1,
                "shape": {"kind": "ellipse", "size": [0.25, 0.4], "color": "#ffffff"}}]}],
            "variants": {"tall": {"width": 180, "height": 320}}}"##,
    )
    .unwrap();
    let soft = variant(&path, "tall");
    let mut sharp = soft.clone();
    for clip in &mut sharp.tracks[0].clips {
        if let dukcut_core::Source::Composition(nested) = &mut clip.source {
            assert!(nested.fitted && !nested.sharp);
            nested.sharp = true;
        }
    }
    // Pixels neither black nor white: the width of the disc's edge.
    let edge = |timeline: &Timeline| {
        let picture = stills::frame(timeline, 5, None).unwrap();
        (0..180)
            .flat_map(|x| (0..320).map(move |y| (x, y)))
            .filter(|&(x, y)| (30..=225).contains(&picture.pixel(x, y)[1]))
            .count()
    };
    let (soft_edge, sharp_edge) = (edge(&soft), edge(&sharp));
    assert!(
        sharp_edge * 3 < soft_edge * 2,
        "{sharp_edge} edge pixels sharp, {soft_edge} soft"
    );
    let upscaled = |timeline: &Timeline| {
        let options = dukcut_engine::check::CheckOptions {
            only: Some(vec![dukcut_core::project::CheckRule::Upscaled]),
            pictures: false,
            audio: false,
            ..Default::default()
        };
        dukcut_engine::check::inspect(timeline, &options)
            .unwrap()
            .findings
    };
    let (found, none) = (upscaled(&soft), upscaled(&sharp));
    assert_eq!((found.len(), none.len()), (1, 0));
    assert!(
        found[0].message.contains("with the variant's fit")
            && found[0].hint.contains("DUKCUT_SHARP_VARIANTS=1"),
        "{}: {}",
        found[0].message,
        found[0].hint
    );

    // An inner composition scaled down inside a cover variant is still
    // enlarged by the variant's fit; a contain variant that shrinks the
    // project does not blame the variant's fit for an inner composition's
    // own scale.
    let nested_path = dir.join("nested.json");
    std::fs::write(
        &nested_path,
        r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 10},
            "compositions": {"card": {"tracks": [{"id": "c", "kind": "video", "clips": [
                {"id": "dot", "start": 0, "duration": 1, "shape": {"size": [0.2, 0.2]}}]}]}},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "small", "composition": "card", "start": 0, "duration": 1, "scale": 0.8},
                {"id": "huge", "composition": "card", "start": 1, "duration": 1, "scale": 6}]}],
            "variants": {
                "cover": {"width": 180, "height": 320},
                "contain": {"width": 180, "height": 320, "fit": "contain"}}}"##,
    )
    .unwrap();
    let cover = upscaled(&variant(&nested_path, "cover"));
    assert_eq!(cover.len(), 2, "{cover:?}");
    assert!(
        cover[0].message.contains("1.78× with the variant's fit"),
        "{}",
        cover[0].message
    );
    let contain = upscaled(&variant(&nested_path, "contain"));
    assert_eq!(contain.len(), 1, "{contain:?}");
    assert!(
        contain[0].message.contains("with the composition it is in")
            && !contain[0].hint.contains("DUKCUT_SHARP_VARIANTS"),
        "{}: {}",
        contain[0].message,
        contain[0].hint
    );
}
