//! Shapes at the size and place they ask for: edges that fall on whole
//! pixels stay sharp, thin shapes keep their color, and a turned box turns
//! about its own middle.

use crate::common;

use common::{picture::assert_near, project::load_with_compositions, workspace};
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
