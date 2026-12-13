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

#[test]
fn shape_trim_reveals_lines_arrows_and_hollow_rings_and_animates_geometry() {
    let dir = workspace("shape_trim_and_geometry");
    let json = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30, "background": "#000000"},
        "tracks": [{"id": "v", "kind": "video", "clips": [
            {"id": "line_reveal", "start": 0, "duration": 1,
             "shape": {"kind": "line", "points": [[-0.5, 0], [0.5, 0]], "width": 0.06, "color": "#ffffff",
                       "trim_end": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}},
            {"id": "arrow_reveal", "start": 1, "duration": 1,
             "shape": {"kind": "arrow", "points": [[-0.5, 0], [0.5, 0]], "width": 0.04, "color": "#ff0000",
                       "trim_end": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}},
            {"id": "progress_ring", "start": 2, "duration": 1,
             "shape": {"kind": "ellipse", "size": [0.375, 0.6667], "fill_opacity": 0,
                       "outline": 0.06, "outline_color": "#00ff00",
                       "trim_end": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}},
            {"id": "spinner", "start": 3, "duration": 1,
             "shape": {"kind": "ellipse", "size": [0.375, 0.6667], "fill_opacity": 0,
                       "outline": 0.06, "outline_color": "#00ff00",
                       "trim_start": 0, "trim_end": 0.25, "trim_offset": 0.875}},
            {"id": "morph_box", "start": 4, "duration": 1,
             "shape": {"kind": "rect",
                       "size": [{"t": 0, "v": [0.25, 0.25]}, {"t": 1, "v": [0.75, 0.5]}],
                       "radius": [{"t": 0, "v": 0}, {"t": 1, "v": 0.2}],
                       "outline": [{"t": 0, "v": 0}, {"t": 1, "v": 0.06}],
                       "outline_color": "#0000ff", "color": "#ffffff"}}
        ]}]}"##;
    std::fs::write(dir.join("project.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let pic = |frame: i64| stills::frame(&timeline, frame, None).unwrap();
    let dark = |[r, g, b]: [u8; 3]| r < 10 && g < 10 && b < 10;
    let white = |[r, g, b]: [u8; 3]| r > 240 && g > 240 && b > 240;
    let red = |[r, g, b]: [u8; 3]| r > 210 && g < 40 && b < 40;
    let green = |[r, g, b]: [u8; 3]| g > 210 && r < 40 && b < 40;
    let blue = |[r, g, b]: [u8; 3]| b > 210 && r < 40 && g < 40;

    // 1. Line reveal: x spans 80..240 at y = 90.
    //    t=0 (frame 0): empty; t=0.5 (frame 15): left half lit (x=120), right half dark (x=200); t=1 (frame 29): full.
    assert!(dark(pic(0).pixel(120, 90)));
    let half_line = pic(15);
    assert!(white(half_line.pixel(120, 90)), "left half drawn");
    assert!(dark(half_line.pixel(200, 90)), "right half not yet drawn");
    assert!(white(pic(29).pixel(220, 90)), "end drawn");

    // 2. Arrow reveal: at t=0.5 (frame 45), tip is at x=160 (midpoint), so arrowhead wings appear just behind x=160, nothing at x=200.
    let half_arrow = pic(45);
    assert!(red(half_arrow.pixel(120, 90)), "shaft drawn");
    assert!(
        red(half_arrow.pixel(146, 84)),
        "arrowhead wing rides the moving tip"
    );
    assert!(dark(half_arrow.pixel(200, 90)), "ahead of tip is dark");

    // 3. Hollow progress ring: 120×120 circle centered at (160, 90), radius 60, outline ~11 px (radius 49..60).
    //    At t=0.25 (frame 68 -> ~0.27): center is hollow (dark), 1:30 (top-right) is green, 7:30 (bottom-left) is dark.
    let quarter_ring = pic(68);
    assert!(dark(quarter_ring.pixel(160, 90)), "hollow interior");
    assert!(
        green(quarter_ring.pixel(198, 52)),
        "top-right quadrant drawn"
    );
    assert!(
        dark(quarter_ring.pixel(122, 128)),
        "bottom-left not drawn yet"
    );
    //    Near end (frame 89): bottom-left is drawn too, center still hollow.
    let full_ring = pic(89);
    assert!(dark(full_ring.pixel(160, 90)), "still hollow");
    assert!(green(full_ring.pixel(122, 128)), "bottom-left drawn");

    // 4. Spinner with trim_offset 0.875 + span 0.25 wraps across 12 o'clock (10:30 to 1:30).
    let spin = pic(95);
    assert!(dark(spin.pixel(160, 90)), "spinner center hollow");
    assert!(
        green(spin.pixel(160, 35)),
        "12 o'clock seam is lit seamlessly"
    );
    assert!(
        dark(spin.pixel(160, 145)),
        "6 o'clock opposite side is dark"
    );

    // 5. Morphing rect: at frame 120 (t=0): 80×45 sharp white box (x=120..200, y=67..113), no blue outline.
    let start_box = pic(120);
    assert!(white(start_box.pixel(123, 70)), "sharp corner at t=0");
    assert!(dark(start_box.pixel(70, 90)), "narrow at t=0");
    //    At frame 149 (t~1): ~240×90 rounded box (x=40..280, y=45..135) with blue outline ~11 px and rounded corners.
    let end_box = pic(149);
    assert!(white(end_box.pixel(160, 90)), "center white");
    assert!(
        blue(end_box.pixel(160, 50)),
        "top edge has animated blue outline"
    );
    assert!(dark(end_box.pixel(42, 47)), "corner cut by animated radius");
}

#[test]
fn camera_parallax_and_near_clipping_leave_the_overlay_in_place() {
    let dir = workspace("plane_parallax");
    let square = r#"{"size":[0.05,0.1]}"#;
    let near = track(
        "near",
        square,
        [0., 0.],
        r#","plane":{"camera":{"position":[0.25,0]}}"#,
    );
    let far = track(
        "far",
        square,
        [0., 0.],
        r#","plane":{"depth":1,"camera":{"position":[0.25,0]}}"#,
    );
    let hidden = track(
        "behind",
        square,
        [0.03, 0.],
        r#","plane":{"depth":-0.95,"camera":{"near":0.1}}"#,
    );
    let hud = track("hud", square, [0., 0.], "");
    let timeline = load_with_compositions(&dir, "", &[near, far, hidden, hud].join(","));
    let image = stills::frame(&timeline, 0, None).unwrap();
    for x in [115, 138, 160] {
        assert_eq!(image.pixel(x, 90)[0], 255);
    }
    for x in [96, 146, 256] {
        assert_eq!(image.pixel(x, 90)[0], 0);
    }
}

#[test]
fn morph_uses_one_view_and_line_marker_uses_the_trimmed_endpoint() {
    let dir = workspace("morph_and_marker");
    let path = track(
        "morph",
        r#"{"kind":"path","size":[0.5,0.5],"view":[0,0,160,90],
        "path":"M0 0 H20 V20 H0 Z","morph_to":"M140 0 H160 V20 H140 Z",
        "morph":[{"t":0,"v":0},{"t":0.8,"v":1}]}"#,
        [0., 0.],
        "",
    );
    let line = track(
        "series",
        r#"{"kind":"line","points":[[-0.5,0],[0,0],[0,0.88888889]],"width":0.01,"marker_radius":0.05,"trim_end":0.75}"#,
        [0., 0.],
        "",
    );
    let timeline = load_with_compositions(&dir, "", &[path, line].join(","));
    for (frame, center) in [(0, 90), (12, 160), (24, 230)] {
        let image = stills::frame(&timeline, frame, None).unwrap();
        for x in [90, 160, 230] {
            assert_eq!(image.pixel(x, 55)[0], if x == center { 255 } else { 0 });
        }
        assert_eq!(image.pixel(166, 130)[0], 255);
        assert_eq!(image.pixel(166, 118)[0], 0);
    }
}

#[test]
fn sorting_follows_animated_depth_and_respects_flat_overlays() {
    let dir = workspace("sorted_planes");
    let white = track(
        "paper",
        r#"{"size":[0.4,0.4]}"#,
        [0.; 2],
        r#","plane":{"depth_sort":true,"depth":[{"t":0,"v":-0.2},{"t":1,"v":0.2}]}"#,
    );
    let black = track(
        "ink",
        r##"{"size":[0.4,0.4],"color":"#000000"}"##,
        [0.; 2],
        r#","plane":{"depth_sort":true}"#,
    );
    let hud = track("hud", r#"{"size":[0.04,0.04]}"#, [0.; 2], "");
    let timeline = load_with_compositions(&dir, "", &[white, black, hud].join(","));
    let at = |frame| stills::frame(&timeline, frame, None).unwrap();
    assert!(at(0).pixel(180, 90)[0] > 245);
    assert!(at(15).pixel(180, 90)[0] < 10); // same depth: later track on top
    assert!(at(25).pixel(180, 90)[0] < 10);
    assert!(at(25).pixel(160, 90)[0] > 245);
}

#[test]
fn camera_only_motion_blurs_a_plane_but_a_closed_shutter_stays_sharp() {
    let dir = workspace("camera_shutter");
    let render = |shutter| {
        let card = track(
            "card",
            r#"{"size":[0.2,0.2]}"#,
            [0.; 2],
            &format!(
                r#","plane":{{"camera":{{"position":[{{"t":0,"v":[-1,0]}},{{"t":1,"v":[1,0]}}]}}}},"motion_blur":{{"shutter":{shutter}}}"#
            ),
        );
        let timeline = load_with_compositions(&dir, "", &card);
        stills::frame(&timeline, 15, None).unwrap()
    };
    let sharp = render(0);
    let blurred = render(1);
    assert!(sharp.pixel(125, 90)[0] < 8);
    assert!((15..180).contains(&blurred.pixel(125, 90)[0]));
    assert!(blurred.pixel(160, 90)[0] > 245);
    assert!(blurred.pixel(110, 90)[0] < 8);
}
