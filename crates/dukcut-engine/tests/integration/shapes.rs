//! Shapes at the size and place they ask for: edges that fall on whole
//! pixels stay sharp, thin shapes keep their color, and a turned box turns
//! about its own middle.

use crate::common;

use common::picture::{assert_near, beside};
use common::{project::load_with_compositions, workspace};
use dukcut_engine::stills;

/// A clip on its own track showing `shape` (JSON) at `position`, with `fields`.
fn track(id: &str, shape: &str, position: [f64; 2], fields: &str) -> String {
    format!(
        r#"{{"id": "{id}", "kind": "video", "clips": [{{"id": "{id}_c", "shape": {shape},
            "start": 0, "duration": 1, "position": [{}, {}]{fields}}}]}}"#,
        position[0], position[1]
    )
}

/// Where a shape's middle `x`, `y` pixels into the 320×180 canvas is, as a
/// `position`.
fn at(x: f64, y: f64) -> [f64; 2] {
    [x / 160.0 - 1.0, y / 90.0 - 1.0]
}

#[test]
fn thin_shapes_keep_their_size_place_and_color() {
    let dir = workspace("thin_shapes");
    let white = |width: f64| format!(r##"{{"size": [{}, 0.5]}}"##, width / 320.0);
    let red = |width: f64| {
        format!(
            r##"{{"size": [{}, 0.5], "color": "#ff0000"}}"##,
            width / 320.0
        )
    };
    let line = r##"{"kind": "line", "points": [[0.63125, -0.5], [0.63125, 0.5]],
        "width": 0.011111111111111112, "color": "#ff0000"}"##;
    let tracks = [
        // White bars 1, 3, 3 and 2 px wide whose edges fall on whole
        // pixels, starting at even and odd ones: 100, 181, 220 and 31.
        track("one", &white(1.0), at(100.5, 90.0), ""),
        track("three", &white(3.0), at(182.5, 90.0), ""),
        track("three_even", &white(3.0), at(221.5, 90.0), ""),
        track("two", &white(2.0), at(32.0, 90.0), ""),
        // Red, 2 px wide at 140, and a red line 2 px thick at 260.
        track("red", &red(2.0), at(141.0, 90.0), ""),
        // Red, 1 and 3 px wide, at even and odd pixels: 60, 71, 240, 251.
        track("red_one", &red(1.0), at(60.5, 90.0), ""),
        track("red_one_odd", &red(1.0), at(71.5, 90.0), ""),
        track("red_three", &red(3.0), at(241.5, 90.0), ""),
        track("red_three_odd", &red(3.0), at(252.5, 90.0), ""),
        format!(
            r#"{{"id": "line", "kind": "video", "clips": [{{"id": "line_c", "shape": {line},
                "start": 0, "duration": 1}}]}}"#
        ),
    ];
    let timeline = load_with_compositions(&dir, "", &tracks.join(","));
    let image = stills::frame(&timeline, 0, None).unwrap();
    let row = |from: u32, to: u32| {
        (from..to)
            .map(|x| image.pixel(x, 90)[1])
            .collect::<Vec<_>>()
    };
    // Exactly as wide as asked, where asked, with no soft edge.
    assert_eq!(row(99, 102), [0, 255, 0]);
    assert_eq!(row(180, 185), [0, 255, 255, 255, 0]);
    assert_eq!(row(219, 224), [0, 255, 255, 255, 0]);
    assert_eq!(row(30, 34), [0, 255, 255, 0]);
    // Red on its two pixels, which share their chroma with nothing else,
    // and nothing of it on either side.
    for x in [140, 141, 260, 261] {
        let [r, g, b] = image.pixel(x, 90).map(i32::from);
        assert!(r >= 250 && g <= 4 && b <= 4, "{x}: {:?}", [r, g, b]);
    }
    for x in [139, 142, 259, 262] {
        assert_eq!(image.pixel(x, 90), [0, 0, 0], "{x}");
    }
    // A chroma pixel the red covers half of is red halfway, on the red
    // pixel and on the black one beside it, and the color goes no further.
    let colour = |x: u32| image.pixel(x, 90).map(i32::from);
    let (half_on_red, half_on_black) = ([155, 28, 27], [100, 0, 0]);
    for (x, colour_of) in [(60, half_on_red), (61, half_on_black)] {
        assert_near(colour(x), colour_of, &format!("1 px at 60: {x}"));
    }
    for (x, colour_of) in [(70, half_on_black), (71, half_on_red)] {
        assert_near(colour(x), colour_of, &format!("1 px at 71: {x}"));
    }
    for (x, colour_of) in [(240, [255, 0, 0]), (242, half_on_red), (243, half_on_black)] {
        assert_near(colour(x), colour_of, &format!("3 px at 240: {x}"));
    }
    for (x, colour_of) in [(250, half_on_black), (251, half_on_red), (253, [255, 0, 0])] {
        assert_near(colour(x), colour_of, &format!("3 px at 251: {x}"));
    }
    for x in [58, 59, 62, 63, 68, 69, 72, 73, 238, 239, 244, 248, 249, 254] {
        assert_eq!(image.pixel(x, 90), [0, 0, 0], "{x}");
    }
}

#[test]
fn a_turned_box_turns_about_its_own_middle() {
    // 3×21 px, an odd size each way, turned a quarter round about the
    // middle of pixel (100, 150): it lies 21 across and 3 down, evenly
    // about that pixel.
    let dir = workspace("turned_box");
    let shape = r#"{"size": [0.009375, 0.11666666666666667]}"#;
    let tracks = track("bar", shape, at(100.5, 150.5), r#", "rotation": 90"#);
    let timeline = load_with_compositions(&dir, "", &tracks);
    let image = stills::frame(&timeline, 0, None).unwrap();
    let across: Vec<i32> = (86..115).map(|x| image.pixel(x, 150)[1] as i32).collect();
    let down: Vec<i32> = (144..157).map(|y| image.pixel(100, y)[1] as i32).collect();
    for line in [&across, &down] {
        let mirrored: Vec<i32> = line.iter().rev().copied().collect();
        assert!(
            line.iter().zip(&mirrored).all(|(a, b)| (a - b).abs() <= 2),
            "{line:?}"
        );
        assert_eq!(line[line.len() / 2], 255);
    }
    assert_eq!((across[0], across[28], down[0], down[12]), (0, 0, 0, 0));
}

#[test]
fn a_shape_scaled_up_is_as_sharp_as_one_drawn_that_large() {
    // A star, and an ellipse with a gradient and an outline, each drawn at
    // its size on the left and a fifth of it scaled 5 on the right: drawn
    // for the scale it is shown at, the right one has edges as sharp.
    let dir = workspace("shapes_scaled_up");
    let star = |size: f64| format!(r#"{{"kind": "star", "size": [{size}, {size}]}}"#);
    let ellipse = |size: f64| {
        format!(
            r##"{{"kind": "ellipse", "size": [{}, {}], "outline": {}, "outline_color": "#ffffff",
                "gradient": {{"angle": 90, "stops": ["#ffff00", "#00ffff"]}}}}"##,
            size,
            size * 1.4,
            size / 25.0
        )
    };
    let tracks = [
        track("star", &star(0.4), at(80.0, 45.0), ""),
        track("star_up", &star(0.08), at(240.0, 45.0), r#", "scale": 5"#),
        track("ellipse", &ellipse(0.25), at(80.0, 135.0), ""),
        track(
            "ellipse_up",
            &ellipse(0.05),
            at(240.0, 135.0),
            r#", "scale": 5"#,
        ),
    ];
    let timeline = load_with_compositions(&dir, "", &tracks.join(","));
    let image = stills::frame(&timeline, 0, None).unwrap();
    for (name, rows) in [("star", 0..90), ("ellipse", 90..180)] {
        let (drawn, scaled, apart) = beside(&image, 0..160, rows, 160);
        // Shrunk a little from the canvas it is drawn for, its edges are
        // a little wider; enlarged 5 times they were 5 times as wide.
        assert!(
            scaled * 10 < drawn * 16 && apart < 1.5,
            "{name}: {scaled} partly covered pixels scaled, {drawn} drawn that large, {apart} apart"
        );
    }
}

#[test]
fn text_and_shapes_up_to_a_tenth_past_their_size_are_drawn_as_before() {
    // Shown at their size, smaller, or a pop 10% past it, they are drawn
    // for the canvas as it is, as before they could be drawn larger: the
    // hash of this frame was recorded then.
    if !common::has_font() {
        return;
    }
    let dir = workspace("shapes_as_before");
    let text = |id: &str, text: &str, position: [f64; 2], fields: &str| {
        format!(
            r#"{{"id": "{id}", "kind": "video", "clips": [{{"id": "{id}_c", "text": {text},
                "start": 0, "duration": 1, "position": [{}, {}]{fields}}}]}}"#,
            position[0], position[1]
        )
    };
    let tracks = [
        text(
            "plain",
            r#"{"content": "Ag", "size": 0.25, "font": "DejaVu Sans Bold"}"#,
            [-0.5, -0.5],
            "",
        ),
        text(
            "small",
            r##"{"content": "Hi 42", "size": 0.2, "font": "DejaVu Sans Bold", "outline": 0.1, "outline_color": "#ff0000"}"##,
            [0.5, -0.5],
            r#", "scale": 0.6, "rotation": 10"#,
        ),
        track(
            "star",
            r##"{"kind": "star", "size": [0.3, 0.3], "outline": 0.01, "outline_color": "#00ff00",
                "gradient": {"stops": ["#ff0000", "#0000ff"]}}"##,
            [-0.5, 0.5],
            r#", "scale": 0.5"#,
        ),
        track(
            "box",
            r##"{"size": [0.2, 0.15], "radius": 0.02, "outline": 0.01, "outline_color": "#ffff00"}"##,
            [0.5, 0.5],
            r#", "scale": 1.1"#,
        ),
        track(
            "arrow",
            r##"{"kind": "arrow", "points": [[-0.2, 0.1], [0.2, -0.1]], "width": 0.02}"##,
            [0.0, 0.0],
            r#", "scale": 0.9"#,
        ),
    ];
    let timeline = load_with_compositions(&dir, "", &tracks.join(","));
    let image = stills::frame(&timeline, 0, None).unwrap();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in &image.pixels {
        hash = (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_eq!(hash, 0x106c_26ab_2b28_d51c, "{hash:#x}");
}
