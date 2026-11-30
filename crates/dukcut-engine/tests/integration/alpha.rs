//! Transparency: video sources with an alpha channel show what is beneath
//! them where they are clear, with clean edges, and a project with a
//! transparent background renders into files and PNG frames that keep it.
//!
//! Pictures are a red rectangle on a blue background (or over nothing),
//! with its sides on even pixels so 4:2:0 chroma can be exact there.

use std::path::Path;

use dukcut_core::Timeline;
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::testing::{Tags, Video, write_video};

use crate::common;

use common::{options, workspace};

const RED: [i32; 3] = [255, 0, 0];
const BLUE: [i32; 3] = [0, 0, 255];

/// 64×36 QuickTime Animation, opaque red over columns 16..48 and rows
/// 8..28, clear elsewhere; clear pixels are white, as some tools leave
/// them, which must never tint the edges.
fn animation(path: &Path) -> bool {
    let video = Video {
        encoder: "qtrle",
        format: "argb",
        width: 64,
        height: 36,
        frames: 3,
        gop: 1,
        tags: Tags::default(),
    };
    write_video(path, &video, |_, frame| {
        let stride = frame.stride(0);
        for y in 0..36 {
            for x in 0..64 {
                let inside = (16..48).contains(&x) && (8..28).contains(&y);
                let pixel = match inside {
                    true => [255, 255, 0, 0],
                    false => [0, 255, 255, 255],
                };
                frame.data_mut(0)[y * stride + x * 4..][..4].copy_from_slice(&pixel);
            }
        }
    })
    .unwrap()
}

fn pixel(timeline: &Timeline, frame: i64, x: u32, y: u32) -> [i32; 3] {
    common::picture::colour_at(timeline, frame, x, y)
}

#[track_caller]
fn assert_near(found: [i32; 3], expected: [i32; 3], what: &str) {
    common::picture::assert_near(found, expected, what);
}

/// Each channel lies between those of red and blue: no darker, brighter or
/// other colour (green would be the white of the clear pixels).
#[track_caller]
fn assert_between_red_and_blue(found: [i32; 3], what: &str) {
    assert!(
        found[1] <= 6 && found.iter().all(|c| (-1..=256).contains(c)),
        "{what}: {found:?}"
    );
    // On the line from red to blue, the red and blue add up to about 255.
    assert!(
        (found[0] + found[2] - 255).abs() <= 24,
        "{what}: {found:?} is darker or brighter than the colours it mixes"
    );
}

#[test]
fn video_with_alpha_shows_what_is_beneath_with_clean_edges() {
    let dir = workspace("alpha-sources");
    if !animation(&dir.join("a.mov")) {
        eprintln!("skipped: no qtrle encoder");
        return;
    }
    let video = dukcut_media::probe(dir.join("a.mov"))
        .unwrap()
        .video
        .unwrap();
    assert!(video.alpha && !video.alpha_undecodable);

    let timeline = blue_background(&dir);
    // At its own size: red inside, blue outside, exact on both sides of
    // an edge on even columns.
    assert_near(pixel(&timeline, 0, 30, 18), RED, "inside");
    assert_near(pixel(&timeline, 0, 4, 4), BLUE, "outside");
    assert_near(pixel(&timeline, 0, 15, 18), BLUE, "left of the edge");
    assert_near(pixel(&timeline, 0, 16, 18), RED, "right of the edge");
    // Scaled or blurred: edges mix red and blue only.
    for frame in [3, 9] {
        for x in 0..64 {
            assert_between_red_and_blue(
                pixel(&timeline, frame, x, 18),
                &format!("frame {frame}, x {x}"),
            );
        }
    }
    // Half opaque: half red over blue inside, blue outside.
    assert_near(pixel(&timeline, 6, 30, 18), [128, 0, 128], "half opaque");
    assert_near(pixel(&timeline, 6, 4, 4), BLUE, "half opaque, outside");
    // The same in a composition, which is drawn apart from what is under it.
    assert_near(pixel(&timeline, 12, 30, 18), [128, 0, 128], "composition");
    assert_near(
        pixel(&timeline, 12, 15, 18),
        BLUE,
        "composition, left of the edge",
    );
    assert_near(
        pixel(&timeline, 12, 16, 18),
        [128, 0, 128],
        "composition, right of the edge",
    );
}

/// The project of [`video_with_alpha_shows_what_is_beneath_with_clean_edges`]
/// on a blue background, with the source in a composition too.
fn blue_background(dir: &Path) -> Timeline {
    let project = r##"{"version": 1,
        "output": {"width": 64, "height": 36, "fps": 30, "background": "#0000ff"},
        "assets": {"a": {"path": "a.mov"}},
        "compositions": {"logo": {"tracks": [{"id": "l", "kind": "video", "clips": [
            {"id": "in", "asset": "a", "start": 0, "duration": 0.1}]}]}},
        "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "plain", "asset": "a", "start": 0, "duration": 0.1},
            {"id": "big", "asset": "a", "start": 0.1, "duration": 0.1, "scale": 1.37},
            {"id": "half", "asset": "a", "start": 0.2, "duration": 0.1, "opacity": 0.5},
            {"id": "blurred", "asset": "a", "start": 0.3, "duration": 0.1, "effects": {"blur": 0.02}},
            {"id": "nested", "composition": "logo", "start": 0.4, "duration": 0.1, "opacity": 0.5}
        ]}]}"##;
    let path = dir.join("blue.json");
    std::fs::write(&path, project).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// A transparent project: a red rectangle over columns 16..48 and rows
/// 10..26, and a line of text, over nothing.
fn overlay(dir: &Path) -> std::path::PathBuf {
    let text = match common::has_font() {
        true => {
            r##", {"id": "t", "kind": "video", "clips": [
            {"id": "title", "text": {"content": "Hi", "size": 0.2, "color": "#ffffff"}, "position": [0, 0.6], "start": 0, "duration": 0.2}]}"##
        }
        false => "",
    };
    let project = format!(
        r##"{{"version": 1,
        "output": {{"width": 64, "height": 36, "fps": 30, "background": "transparent"}},
        "tracks": [{{"id": "v", "kind": "video", "clips": [
            {{"id": "box", "shape": {{"size": [0.5, 0.444444], "color": "#ff0000"}}, "start": 0, "duration": 0.2}}]}}{text}]}}"##
    );
    let path = dir.join("overlay.json");
    std::fs::write(&path, project).unwrap();
    path
}

/// RGBA pixels of a PNG file.
fn read_png(path: &Path) -> (u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    (info.width, pixels)
}

/// Renders the overlay into `name`.
fn render(dir: &Path, name: &str) {
    let overlay = dukcut_engine::load(&overlay(dir)).unwrap();
    let options = RenderOptions {
        encode: options_for(name),
        ..Default::default()
    };
    dukcut_engine::render(&overlay, &dir.join(name), &options).unwrap();
}

/// The overlay rendered into `name` (by [`render`]), played over blue.
fn over_blue(dir: &Path, name: &str) -> Timeline {
    let output = dir.join(name);
    let video = dukcut_media::probe(&output).unwrap().video.unwrap();
    assert!(video.alpha, "{name} keeps the transparency");
    let project = format!(
        r##"{{"version": 1,
        "output": {{"width": 64, "height": 36, "fps": 30, "background": "#0000ff"}},
        "assets": {{"o": {{"path": "{name}"}}}},
        "tracks": [{{"id": "v", "kind": "video", "clips": [
            {{"id": "o", "asset": "o", "start": 0, "duration": 0.2}}]}}]}}"##
    );
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, project).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn options_for(name: &str) -> dukcut_engine::EncodeOptions {
    match name.ends_with(".webm") {
        // Near lossless.
        true => dukcut_engine::EncodeOptions {
            crf: Some(4),
            ..options()
        },
        false => Default::default(),
    }
}

#[track_caller]
fn assert_overlay(timeline: &Timeline, what: &str) {
    assert_near(pixel(timeline, 2, 30, 18), RED, &format!("{what}: inside"));
    assert_near(pixel(timeline, 2, 4, 4), BLUE, &format!("{what}: outside"));
    assert_near(
        pixel(timeline, 2, 15, 18),
        BLUE,
        &format!("{what}: left of the edge"),
    );
    assert_near(
        pixel(timeline, 2, 16, 18),
        RED,
        &format!("{what}: right of the edge"),
    );
    assert_near(
        pixel(timeline, 2, 47, 18),
        RED,
        &format!("{what}: left of the right edge"),
    );
    assert_near(
        pixel(timeline, 2, 48, 18),
        BLUE,
        &format!("{what}: right of the right edge"),
    );
    for x in 0..64 {
        assert_between_red_and_blue(pixel(timeline, 2, x, 14), &format!("{what}: x {x}"));
    }
}

#[test]
fn a_transparent_project_renders_overlays_that_keep_their_transparency() {
    let dir = workspace("alpha-output");
    let overlay = dukcut_engine::load(&overlay(&dir)).unwrap();
    assert!(overlay.transparent);

    // A PNG frame: clear outside, opaque red inside, and text with soft
    // edges in between.
    let image = stills::frame(&overlay, 2, None).unwrap();
    image.save_png(&dir.join("frame.png")).unwrap();
    let (width, rgba) = read_png(&dir.join("frame.png"));
    let at = |x: u32, y: u32| &rgba[((y * width + x) * 4) as usize..][..4];
    assert_eq!(at(4, 4)[3], 0, "clear outside");
    assert_eq!(at(30, 18), [255, 1, 0, 255].as_slice(), "opaque red inside");
    assert_eq!(at(16, 18)[3], 255);
    assert_eq!(at(15, 18)[3], 0);
    if common::has_font() {
        let soft = (0..64 * 36)
            .filter(|i| (1..255).contains(&rgba[i * 4 + 3]))
            .count();
        assert!(soft > 0, "the text's edges are partly clear");
    }

    // An output that cannot hold transparency is refused, naming those
    // that can.
    let refused = dukcut_engine::render(&overlay, &dir.join("o.mp4"), &RenderOptions::default())
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("transparent") && refused.contains(".mov"),
        "{refused}"
    );

    // ProRes 4444 into .mov, chosen for the transparency, and played over
    // blue.
    render(&dir, "o.mov");
    let timeline = over_blue(&dir, "o.mov");
    let video = dukcut_media::probe(dir.join("o.mov"))
        .unwrap()
        .video
        .unwrap();
    assert_eq!(video.codec, "prores");
    assert_overlay(&timeline, "ProRes 4444");

    // VP9 with alpha, where this FFmpeg can write it and read it back
    // (with libvpx's decoder).
    if dukcut_media::VideoCodec::Vp9.encoder() == Some("libvpx-vp9") {
        render(&dir, "o.webm");
        let video = dukcut_media::probe(dir.join("o.webm"))
            .unwrap()
            .video
            .unwrap();
        match video.alpha_undecodable {
            false => assert_overlay(&over_blue(&dir, "o.webm"), "VP9"),
            true => eprintln!("skipped reading VP9 alpha back: no libvpx-vp9 decoder"),
        }
    } else {
        eprintln!("skipped VP9 with alpha: no libvpx-vp9 encoder");
    }
}
