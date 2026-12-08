//! End-to-end checks of compositions: clips that play a timeline of their
//! own as one unit, drawn for the size they are shown at.

use crate::common;

use std::path::Path;

use common::picture::beside;
use common::project::load_with_compositions;
use common::{media::make_source, options, workspace};
use dukcut_core::edit::{Op, apply};
use dukcut_engine::image::Image;
use dukcut_engine::mix::Master;
use dukcut_engine::{RenderOptions, stills};

/// A project on green, with `compositions` and `tracks`.
fn project(dir: &Path, assets: &str, compositions: &str, tracks: &str) -> dukcut_core::Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": "#00ff00"}},
            "assets": {{{assets}}}, "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"##
    );
    std::fs::write(dir.join("project.json"), json).unwrap();
    dukcut_engine::load(&dir.join("project.json")).unwrap()
}

fn pixel(timeline: &dukcut_core::Timeline, frame: i64, x: u32, y: u32) -> [u8; 3] {
    stills::frame(timeline, frame, None).unwrap().pixel(x, y)
}

fn near(found: [u8; 3], expected: [u8; 3], tolerance: i32) -> bool {
    found
        .iter()
        .zip(expected)
        .all(|(&a, b)| (a as i32 - b as i32).abs() <= tolerance)
}

/// A red card, 160×90 in the middle, with a white square of 80×44 on it.
const BADGE: &str = r##""badge": {"tracks": [
    {"id": "b_card", "kind": "video", "clips": [
        {"id": "card", "shape": {"size": [0.5, 0.5], "color": "#ff0000"}, "start": 0, "duration": 2}]},
    {"id": "b_mark", "kind": "video", "clips": [
        {"id": "mark", "shape": {"size": [0.25, 0.25], "color": "#ffffff"}, "start": 0, "duration": 2}]}]}"##;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];

#[test]
fn a_composition_fades_moves_and_turns_as_one_picture() {
    let dir = workspace("nesting-as-one");
    let timeline = project(
        &dir,
        "",
        BADGE,
        r#"{"id": "v", "kind": "video", "clips": [
               {"id": "plain", "composition": "badge", "start": 0, "duration": 1},
               {"id": "faint", "composition": "badge", "start": 1, "duration": 1, "opacity": 0.5},
               {"id": "small", "composition": "badge", "start": 2, "duration": 1, "scale": 0.5, "position": [0.5, 0.5]},
               {"id": "turned", "composition": "badge", "start": 3, "duration": 1, "rotation": 90},
               {"id": "fading", "composition": "badge", "start": 4, "duration": 2, "fade_out": 2},
               {"id": "part", "composition": "badge", "start": 6, "duration": 1, "crop": [0.5, 0, 0.5, 1], "fit": "stretch"}]}"#,
    );
    let at = |frame: i64, x: u32, y: u32| pixel(&timeline, frame, x, y);
    let check = |what: &str, frame: i64, (x, y): (u32, u32), expected: [u8; 3]| {
        let found = at(frame, x, y);
        assert!(
            near(found, expected, 8),
            "{what}: {found:?} vs {expected:?}"
        );
    };

    check("the mark, as it is", 10, (160, 90), WHITE);
    check("the card around it", 10, (100, 90), RED);
    check("nothing outside", 10, (40, 90), GREEN);

    // Half of the whole group over the green: where the mark hides the
    // card, no red comes through, as it would if each faded on its own.
    check("half the mark", 40, (160, 90), [128, 255, 128]);
    check("half the card", 40, (100, 90), [128, 128, 0]);
    check("nothing outside", 40, (40, 90), GREEN);

    // At half size around (240, 135): the card is 80×45, the mark 40×22.
    check("the small mark", 70, (240, 135), WHITE);
    check("the small card", 70, (205, 135), RED);
    check("where it was", 70, (160, 90), GREEN);
    check("past the small card", 70, (240, 100), GREEN);

    // A quarter turn about the center: the card stands 90 wide, 160 tall.
    check("the turned card, above", 100, (160, 20), RED);
    check("beside the turned card", 100, (100, 90), GREEN);
    check("the turned mark", 100, (160, 90), WHITE);

    // Fading out over its two seconds: a quarter of the way at frame 135.
    let left = 1.0 - 15.5 / 60.0;
    let mixed = |over: [u8; 3]| over.map(|c: u8| (c as f64 * left).round() as u8);
    check(
        "the mark, fading",
        135,
        (160, 90),
        [mixed(WHITE)[0], 255, mixed(WHITE)[2]],
    );
    check(
        "the card, fading",
        135,
        (100, 90),
        [mixed(RED)[0], 255 - mixed(RED)[0], 0],
    );

    // Its right half stretched over the canvas: the card's right edge,
    // at 240 of 320, lands at 160.
    check("the cropped mark", 190, (40, 90), WHITE);
    check("the cropped card", 190, (120, 90), RED);
    check("past the cropped card", 190, (200, 90), GREEN);
}

#[test]
fn a_composition_drawn_apart_looks_like_its_clips_drawn_in_place() {
    let dir = workspace("nesting-apart");
    // Soft edges, a see-through clip over another, a turn and a shadow.
    let inside = r##""mix": {"tracks": [
        {"id": "m1", "kind": "video", "clips": [
            {"id": "disc", "shape": {"kind": "ellipse", "size": [0.6, 0.8], "color": "#ff0000"}, "start": 0, "duration": 2}]},
        {"id": "m2", "kind": "video", "clips": [
            {"id": "veil", "shape": {"size": [0.5, 0.3], "color": "#0000ff", "radius": 0.05}, "start": 0, "duration": 2,
             "opacity": 0.5, "rotation": 20, "position": [0.2, 0.1], "shadow": {"blur": 0.03, "offset": [0.02, 0.04]}}]},
        {"id": "m3", "kind": "video", "clips": [
            {"id": "one", "shape": {"size": [0.3, 0.3], "color": "#ffffff"}, "start": 0, "duration": 1, "position": [-0.5, -0.4]},
            {"id": "two", "shape": {"kind": "ellipse", "size": [0.3, 0.3], "color": "#ffff00"}, "start": 1, "duration": 1,
             "position": [-0.5, -0.4], "transition": {"kind": "dissolve", "duration": 0.5}}]}]}"##;
    // Opacity 0.999 is as good as opaque, but only a clip that is exactly
    // as it is draws its composition straight onto the canvas.
    let timeline = project(
        &dir,
        "",
        inside,
        r#"{"id": "v", "kind": "video", "clips": [
               {"id": "straight", "composition": "mix", "start": 0, "duration": 2},
               {"id": "apart", "composition": "mix", "start": 2, "duration": 2, "opacity": 0.999}]}"#,
    );
    for frame in [10, 30, 50] {
        let straight = stills::frame(&timeline, frame, None).unwrap();
        let apart = stills::frame(&timeline, frame + 60, None).unwrap();
        let off = straight
            .pixels
            .chunks(3)
            .zip(apart.pixels.chunks(3))
            .filter(|(a, b)| {
                a.iter()
                    .zip(*b)
                    .any(|(a, b)| (*a as i32 - *b as i32).abs() > 6)
            })
            .count();
        // Everything matches but the line of pixels along some edges:
        // color is kept at half resolution, and an edge that falls between
        // two color samples is shared out one way as a layer of its own
        // size and another as part of a picture the size of the canvas.
        assert!(off < 320 * 180 / 100, "frame {frame}: {off} pixels differ");
        assert!(
            straight.pixels.iter().any(|&value| value > 200),
            "something is drawn"
        );
    }
}

/// The gray a source frame of luma `luma` shows as.
fn gray(luma: f64) -> [u8; 3] {
    [((luma - 16.0) * 255.0 / 219.0).round() as u8; 3]
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

#[test]
fn a_composition_plays_its_own_time_and_sound() {
    let dir = workspace("nesting-time");
    // Frame n has luma 40 + n and a tone of amplitude 0.5.
    make_source(&dir.join("a.mp4"), 30, 120, 40, 1);
    let reel = r#""reel": {"tracks": [{"id": "r", "kind": "video", "clips": [
        {"id": "r1", "asset": "a", "start": 0, "in": 1, "duration": 2}]}]}"#;
    let timeline = project(
        &dir,
        r#""a": {"path": "a.mp4"}"#,
        reel,
        r#"{"id": "v", "kind": "video", "clips": [
               {"id": "p", "composition": "reel", "start": 1, "in": 0.5, "duration": 1, "gain_db": -6.0206}]}"#,
    );
    // Output frame 40 is 10 frames into p, which starts 15 frames into the
    // reel, whose clip starts 30 frames into the source: frame 55.
    let found = pixel(&timeline, 40, 160, 90);
    assert!(near(found, gray(95.0), 4), "{found:?}");
    let before = pixel(&timeline, 20, 160, 90);
    assert!(near(before, GREEN, 4), "{before:?}");

    let mut master = Master::new(&timeline).unwrap();
    let mut levels = Vec::new();
    for frame in 0..timeline.frames {
        levels.push(rms(master.mix(frame).unwrap()));
    }
    assert!(
        levels[..30].iter().all(|level| *level < 1e-4),
        "silent before"
    );
    // A tone of amplitude 0.5 at half gain.
    let heard = levels[35..55].iter().sum::<f32>() / 20.0;
    assert!(
        (heard - 0.5 / 2f32.sqrt() / 2.0).abs() < 0.02,
        "level {heard}"
    );

    // It takes part in a transition like any clip, playing on into what
    // the composition holds past its end.
    let timeline = project(
        &dir,
        r#""a": {"path": "a.mp4"}"#,
        reel,
        r#"{"id": "v", "kind": "video", "clips": [
               {"id": "p", "composition": "reel", "start": 0, "in": 0.5, "duration": 1},
               {"id": "m", "asset": "a", "start": 1, "in": 1, "duration": 1,
                "transition": {"kind": "dissolve", "duration": 0.5}}]}"#,
    );
    // Half way, at frame 30: p shows source frame 75, m source frame 30.
    let found = pixel(&timeline, 30, 160, 90);
    assert!(near(found, gray((115.0 + 70.0) / 2.0), 5), "{found:?}");
    // Without enough of the composition after its end, it says so.
    let json = std::fs::read_to_string(dir.join("project.json"))
        .unwrap()
        .replace(r#""in": 0.5, "duration": 1}"#, r#""in": 1, "duration": 1}"#);
    std::fs::write(dir.join("short.json"), json).unwrap();
    let issues = dukcut_engine::load(&dir.join("short.json")).unwrap_err();
    assert_eq!(issues[0].code, "transition_handles", "{issues:?}");
}

#[test]
fn renders_reuse_pieces_of_a_composition_until_what_it_shows_changes() {
    let dir = workspace("nesting-cache");
    let path = dir.join("project.json");
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
            "compositions": {{{BADGE}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
                {{"id": "base", "shape": {{"size": [1, 1], "color": "#202020"}}, "start": 0, "duration": 8}}]}},
              {{"id": "top", "kind": "video", "clips": [
                {{"id": "first", "composition": "badge", "start": 0, "duration": 2}},
                {{"id": "second", "composition": "badge", "start": 4, "duration": 2, "opacity": 0.5}}]}}]}}"##
    );
    std::fs::write(&path, json).unwrap();
    let output = dir.join("out.mp4");
    let cached = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render =
        || dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, &cached).unwrap();
    let edit = |ops: &str| {
        let mut project = dukcut_engine::read(&path).unwrap();
        for op in serde_json::from_str::<Vec<Op>>(ops).unwrap() {
            apply(&mut project, &op).unwrap();
        }
        std::fs::write(&path, project.to_json()).unwrap();
    };

    assert_eq!((render().frames, render().cached), (240, 240));
    // Moving a clip that plays it changes where its pieces go, not them.
    edit(r#"[{"op": "move_clip", "clip": "second", "start": 6}]"#);
    assert_eq!(render().cached, 240);
    // A clip inside it is edited like any other, and every piece that
    // shows the composition is then made again: 2 s each of first and second.
    edit(
        r##"[{"op": "set", "clip": "mark", "fields": {"shape": {"size": [0.25, 0.25], "color": "#0000ff"}}}]"##,
    );
    assert_eq!(render().cached, 240 - 120);
    let timeline = dukcut_engine::load(&path).unwrap();
    let found = pixel(&timeline, 10, 160, 90);
    assert!(near(found, [0, 0, 255], 8), "{found:?}");
}

#[test]
fn params_change_the_words_each_clip_shows() {
    let dir = workspace("nesting-params");
    let title = r##""title": {"params": {"words": "MMMM"}, "tracks": [{"id": "t", "kind": "video", "clips": [
        {"id": "words", "text": {"content": "${words}", "size": 0.3, "color": "#ffffff"}, "start": 0, "duration": 1}]}]}"##;
    let timeline = project(
        &dir,
        "",
        title,
        r#"{"id": "v", "kind": "video", "clips": [
               {"id": "own", "composition": "title", "start": 0, "duration": 1},
               {"id": "same", "composition": "title", "start": 1, "duration": 1, "params": {"words": "MMMM"}},
               {"id": "other", "composition": "title", "start": 2, "duration": 1, "params": {"words": "I"}}]}"#,
    );
    let white = |frame: i64| {
        let picture = stills::frame(&timeline, frame, None).unwrap();
        picture
            .pixels
            .chunks(picture.pixels.len() / (320 * 180))
            .filter(|pixel| pixel.iter().take(3).all(|&c| c > 200))
            .count()
    };
    let (own, same, other) = (white(10), white(40), white(70));
    assert!(
        own > 1000,
        "the composition's own words: {own} white pixels"
    );
    assert_eq!(own, same);
    assert!(
        other > 50 && other * 3 < own,
        "one thin letter: {other} vs {own}"
    );
}

#[test]
fn a_composition_takes_a_mask_and_plays_svg_assets() {
    let dir = workspace("nesting-mask-svg");
    std::fs::write(
        dir.join("blue.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18"><rect width="32" height="18" fill="#0000ff"/></svg>"##,
    )
    .unwrap();
    let timeline = project(
        &dir,
        r#""blue": {"path": "blue.svg"}"#,
        &format!(
            r#"{BADGE}, "sign": {{"tracks": [{{"id": "s", "kind": "video", "clips": [
                {{"id": "s1", "asset": "blue", "start": 0, "duration": 1, "scale": 0.5}}]}}]}}"#
        ),
        r#"{"id": "v", "kind": "video", "clips": [
               {"id": "left", "composition": "badge", "start": 0, "duration": 1,
                "mask": {"size": [0.5, 1], "position": [-0.5, 0]}},
               {"id": "svg", "composition": "sign", "start": 1, "duration": 1}]}"#,
    );
    let check = |what: &str, frame: i64, (x, y): (u32, u32), expected: [u8; 3]| {
        let found = pixel(&timeline, frame, x, y);
        assert!(
            near(found, expected, 8),
            "{what}: {found:?} vs {expected:?}"
        );
    };
    // The mask keeps the left half of the whole group: card and mark alike.
    check("the card's left", 10, (100, 90), RED);
    check("the mark's left", 10, (140, 90), WHITE);
    check("the mark's right is cut", 10, (180, 90), GREEN);
    check("the card's right is cut", 10, (220, 90), GREEN);
    // The SVG inside a composition is drawn like one on the timeline.
    check("the svg", 40, (160, 90), [0, 0, 255]);
    check("around the svg", 40, (40, 20), GREEN);
}

#[test]
fn text_in_a_composition_scaled_up_is_about_as_sharp_as_text_written_that_large() {
    if !common::has_font() {
        return;
    }
    // On the left "Ag" written at 0.3; on the right at 0.1 in a
    // composition at scale 3, and below in one at scale 2 inside one at
    // 1.5. Each is drawn on a canvas twice as large, as much as its budget
    // allows, the inner one within what the outer leaves, and enlarged 1.5
    // times more, so its edges are 2 to 2.5 times as wide; enlarged 3
    // times, they were 4 times as wide and 7 levels apart.
    let dir = workspace("nesting-scaled-up");
    let compositions = r#""card": {"tracks": [{"id": "c", "kind": "video", "clips": [
            {"id": "ag", "text": {"content": "Ag", "size": 0.1, "font": "DejaVu Sans Bold"}, "start": 0, "duration": 1}]}]},
        "pair": {"tracks": [{"id": "p", "kind": "video", "clips": [
            {"id": "inner", "composition": "card", "start": 0, "duration": 1, "scale": 2}]}]}"#;
    let clip = |id: &str, what: &str, position: [f64; 2]| {
        format!(
            r#"{{"id": "{id}", "kind": "video", "clips": [{{"id": "{id}_c", "start": 0, "duration": 1,
                {what}, "position": [{}, {}]}}]}}"#,
            position[0], position[1]
        )
    };
    let written = r#""text": {"content": "Ag", "size": 0.3, "font": "DejaVu Sans Bold"}"#;
    let tracks = [
        clip("written", written, [-0.5, -0.5]),
        clip(
            "zoomed",
            r#""composition": "card", "scale": 3"#,
            [0.5, -0.5],
        ),
        clip("written_too", written, [-0.5, 0.5]),
        clip(
            "nested",
            r#""composition": "pair", "scale": 1.5"#,
            [0.5, 0.5],
        ),
    ];
    let timeline = load_with_compositions(&dir, compositions, &tracks.join(","));
    let image = stills::frame(&timeline, 0, None).unwrap();
    for (name, rows) in [("zoomed", 0..90), ("nested", 90..180)] {
        let (written, scaled, apart) = beside(&image, 0..160, rows, 160);
        assert!(
            scaled * 10 < written * 30 && apart < 5.0,
            "{name}: {scaled} partly covered pixels scaled, {written} written that large, {apart} apart"
        );
    }
}

#[test]
fn a_composition_up_to_a_tenth_past_its_size_is_drawn_as_before() {
    // Compositions shown at their size or smaller, at most 10% past it
    // (by scale, crop or both, a composition inside one included), are
    // drawn on a canvas of the output's size, as before they could be
    // drawn larger: the hash of this frame was recorded then.
    if !common::has_font() {
        return;
    }
    let dir = workspace("nesting-as-before");
    let mut picture = Image::new(64, 36, [200, 60, 30]);
    picture.outline([4.0, 4.0, 60.0, 32.0], 3, [255, 255, 255]);
    picture.save_png(&dir.join("p.png")).unwrap();
    let compositions = r##""card": {"tracks": [
            {"id": "k1", "kind": "video", "clips": [
                {"id": "box", "shape": {"size": [0.4, 0.3], "radius": 0.03, "outline": 0.01, "outline_color": "#ffff00",
                 "gradient": {"stops": ["#ff0000", "#0000ff"]}}, "start": 0, "duration": 1, "rotation": 8}]},
            {"id": "k2", "kind": "video", "clips": [
                {"id": "pic", "asset": "p", "start": 0, "duration": 1, "scale": 0.3, "position": [-0.5, 0.4]}]},
            {"id": "k3", "kind": "video", "clips": [
                {"id": "word", "text": {"content": "Ag", "size": 0.12, "font": "DejaVu Sans Bold"}, "start": 0, "duration": 1}]}]},
        "frame": {"tracks": [{"id": "f", "kind": "video", "clips": [
            {"id": "held", "composition": "card", "start": 0, "duration": 1, "scale": 1.05, "rotation": -4}]}]}"##;
    let clip = |id: &str, what: &str, fields: &str| {
        format!(
            r#"{{"id": "{id}", "kind": "video", "clips": [{{"id": "{id}_c", "start": 0, "duration": 1,
                "composition": "{what}"{fields}}}]}}"#
        )
    };
    let tracks = [
        clip(
            "pop",
            "card",
            r#", "scale": 1.1, "position": [-0.5, -0.5], "rotation": 10"#,
        ),
        clip(
            "half",
            "card",
            r#", "scale": 0.5, "position": [0.5, 0.5], "opacity": 0.8"#,
        ),
        clip(
            "cropped",
            "card",
            r#", "crop": [0.05, 0.05, 0.95, 0.95], "scale": 1.04, "position": [0.5, -0.5]"#,
        ),
        clip(
            "moving",
            "frame",
            r#", "scale": 1.05, "position": [{"t": 0, "v": [-0.5, 0.5]}, {"t": 1, "v": [-0.2, 0.5]}],
                "motion_blur": {}"#,
        ),
    ];
    let timeline = project(
        &dir,
        r#""p": {"path": "p.png"}"#,
        compositions,
        &tracks.join(","),
    );
    let image = stills::frame(&timeline, 10, None).unwrap();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in &image.pixels {
        hash = (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_eq!(hash, 0x250e_ae5a_fb6f_42b6, "{hash:#x}");
}

#[test]
fn svg_in_enlarged_composition_is_drawn_sharp() {
    // A crisp SVG star/ring at scale 1 on the left vs the same SVG inside a
    // composition scaled up 3× on the right (and directly scaled 3× below):
    // SVG rasterization scales with the clip and surrounding compositions
    // instead of staying stuck at the output canvas size.
    let dir = workspace("nesting-svg-sharp");
    std::fs::write(
        dir.join("ring.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180">
            <circle cx="160" cy="90" r="24" fill="none" stroke="#ffffff" stroke-width="5"/></svg>"##,
    )
    .unwrap();
    std::fs::write(
        dir.join("big.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180">
            <circle cx="160" cy="90" r="72" fill="none" stroke="#ffffff" stroke-width="15"/></svg>"##,
    )
    .unwrap();
    let compositions = r#""card": {"tracks": [{"id": "c", "kind": "video", "clips": [
            {"id": "icon", "asset": "ring", "start": 0, "duration": 1}]}]}"#;
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
            "assets": {{"ring": {{"path": "ring.svg"}}, "big": {{"path": "big.svg"}}}},
            "compositions": {{{compositions}}},
            "tracks": [
                {{"id": "ref", "kind": "video", "clips": [
                    {{"id": "r1", "asset": "big", "start": 0, "duration": 1, "scale": 0.5, "position": [-0.5, 0]}}]}},
                {{"id": "zoom", "kind": "video", "clips": [
                    {{"id": "z1", "composition": "card", "start": 0, "duration": 1, "scale": 1.5, "position": [0.5, 0]}}]}}]}}"#
    );
    std::fs::write(dir.join("project.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    // Verify the SVG inside the enlarged composition was rasterized larger
    // than the base 320×180 output canvas.
    let dukcut_core::Source::Composition(nested) = &timeline.tracks[1].clips[0].source else {
        unreachable!()
    };
    let dukcut_core::Source::Media(media) = &nested.timeline.tracks[0].clips[0].source else {
        unreachable!()
    };
    assert_eq!(media.picture, Some((640, 360)));
    let image = stills::frame(&timeline, 0, None).unwrap();
    let (written, scaled, apart) = beside(&image, 0..160, 0..180, 160);
    assert!(
        scaled * 10 < written * 16 && apart < 4.0,
        "svg in enlarged composition: {scaled} partly covered pixels vs {written} reference, {apart} apart"
    );
}

#[test]
fn zoomed_composition_window_matches_full_canvas_under_pan_rotation_and_crop() {
    // A zoomed composition with pan, rotation, and crop takes the visible
    // window path; adding a tiny outer shadow forces the full-canvas path
    // with transparent shadow (opacity 0) so the two renders must match.
    let dir = workspace("nesting-window-accuracy");
    let compositions = r##""scene": {"tracks": [
        {"id": "bg1", "kind": "video", "clips": [
            {"id": "quad1", "shape": {"size": [0.5, 0.5], "color": "#ff2020"},
             "position": [-0.5, -0.5], "start": 0, "duration": 1}]},
        {"id": "bg2", "kind": "video", "clips": [
            {"id": "quad2", "shape": {"size": [0.5, 0.5], "color": "#20ff20"},
             "position": [0.5, 0.5], "start": 0, "duration": 1}]},
        {"id": "fg", "kind": "video", "clips": [
            {"id": "dot", "shape": {"kind": "ellipse", "size": [0.25, 0.4], "color": "#3080ff"},
             "position": [0.15, -0.1], "start": 0, "duration": 1}]}]}"##;
    let render = |extra: &str| {
        let tracks = format!(
            r#"{{"id": "v", "kind": "video", "clips": [
                {{"id": "c", "composition": "scene", "start": 0, "duration": 1,
                  "scale": 2.2, "position": [-0.3, 0.2], "rotation": 18,
                  "crop": [0.1, 0.1, 0.85, 0.85]{extra}}}]}}"#
        );
        let timeline = load_with_compositions(&dir, compositions, &tracks);
        stills::frame(&timeline, 0, None).unwrap()
    };
    let windowed = render("");
    // Shadow with opacity 0 draws nothing extra but bypasses windowing.
    let full = render(r#", "shadow": {"opacity": 0, "offset": [0, 0], "blur": 0}"#);
    assert_eq!(windowed.pixels.len(), full.pixels.len());
    let max_diff = windowed
        .pixels
        .iter()
        .zip(&full.pixels)
        .map(|(&a, &b)| a.abs_diff(b))
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 2,
        "windowed zoomed composition differed from full-canvas render by {max_diff}"
    );
}
