//! Adjustment clips: they grade, scale, move and turn what is beneath them,
//! for their time span, inside their mask, mixed by their opacity, and
//! nothing above them or after them; inside a composition, only its own
//! picture. They keep the copy plan and the piece cache honest.

use crate::common;

use common::{
    media::make_clip,
    options,
    picture::{assert_near, colour_at},
    project::load_with_compositions,
    workspace,
};
use dukcut_core::{FrameRate, Timeline, describe};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader};

/// `#c86432` in black and white: its BT.709 luma, 200·0.2126 + 100·0.7152 + 50·0.0722.
const ORANGE: [i32; 3] = [200, 100, 50];
const GRAY: [i32; 3] = [117, 117, 117];

#[test]
fn an_adjustment_grades_what_is_beneath_it_while_it_lasts_and_inside_its_mask() {
    let dir = workspace("adjust_span");
    let timeline = load_with_compositions(
        &dir,
        "",
        r##"{"id": "picture", "kind": "video", "clips": [
                {"id": "orange", "shape": {"size": [1, 1], "color": "#c86432"}, "start": 0, "duration": 5}]},
            {"id": "looks", "kind": "video", "clips": [
                {"id": "mono", "adjustment": {}, "start": 1, "duration": 1, "grade": {"saturation": 0}},
                {"id": "left", "adjustment": {}, "start": 2, "duration": 1, "grade": {"saturation": 0},
                 "mask": {"size": [0.5, 1], "position": [-0.5, 0]}},
                {"id": "half", "adjustment": {}, "start": 3, "duration": 1, "grade": {"saturation": 0}, "opacity": 0.5},
                {"id": "lifted", "adjustment": {}, "start": 4, "duration": 1,
                 "grade": {"curves": {"master": [[0, 0.5], [1, 1]]}}}]},
            {"id": "above", "kind": "video", "clips": [
                {"id": "badge", "shape": {"size": [0.1, 0.1], "color": "#0000ff"}, "start": 1, "duration": 1, "position": [0.8, 0.8]}]}"##,
    );
    assert_near(colour_at(&timeline, 15, 160, 90), ORANGE, "before it");
    assert_near(colour_at(&timeline, 45, 160, 90), GRAY, "while it lasts");
    assert_near(
        colour_at(&timeline, 45, 288, 162),
        [0, 0, 255],
        "a clip above it is left alone",
    );
    assert_near(colour_at(&timeline, 75, 40, 90), GRAY, "inside its mask");
    assert_near(
        colour_at(&timeline, 75, 280, 90),
        ORANGE,
        "outside its mask",
    );
    let halfway: [i32; 3] = std::array::from_fn(|i| (ORANGE[i] + GRAY[i]) / 2);
    assert_near(
        colour_at(&timeline, 105, 160, 90),
        halfway,
        "at half opacity",
    );
    // Every component lifted halfway to white.
    let lifted = ORANGE.map(|c| (c + 255 + 1) / 2);
    assert_near(colour_at(&timeline, 135, 160, 90), lifted, "curves");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("mono  1.000-2.000  adjustment saturation 0")
            && overview.contains("left  2.000-3.000  adjustment mask rect"),
        "{overview}"
    );
    // An adjustment covers nothing, so it does not fill a gap.
    let at = describe::at(&timeline, 45);
    assert!(at.contains("looks  mono  adjustment"), "{at}");
}

#[test]
fn inside_a_composition_an_adjustment_changes_only_its_picture() {
    let dir = workspace("adjust_nested");
    let compositions = r##""card": {"tracks": [
            {"id": "c_picture", "kind": "video", "clips": [
                {"id": "c_box", "shape": {"size": [0.5, 0.5], "color": "#c86432"}, "start": 0, "duration": 3},
                {"id": "c_faint", "shape": {"size": [0.5, 0.5], "color": "#c86432"}, "start": 3, "duration": 1, "opacity": 0.5}]},
            {"id": "c_look", "kind": "video", "clips": [
                {"id": "c_mono", "adjustment": {}, "start": 0, "duration": 4, "grade": {"saturation": 0}}]}]}"##;
    let timeline = load_with_compositions(
        &dir,
        compositions,
        r##"{"id": "outside", "kind": "video", "clips": [
                {"id": "red", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 4}]},
            {"id": "cards", "kind": "video", "clips": [
                {"id": "in_place", "composition": "card", "start": 0, "duration": 1},
                {"id": "smaller", "composition": "card", "start": 1, "duration": 1, "scale": 0.5},
                {"id": "faint", "composition": "card", "in": 3, "start": 3, "duration": 1}]}"##,
    );
    // Shown in place, its adjustment still sees only the card.
    assert_near(
        colour_at(&timeline, 15, 160, 90),
        GRAY,
        "the card is graded",
    );
    assert_near(
        colour_at(&timeline, 15, 10, 10),
        [255, 0, 0],
        "what is under the composition is not",
    );
    assert_near(colour_at(&timeline, 45, 160, 90), GRAY, "drawn apart");
    assert_near(colour_at(&timeline, 45, 100, 90), [255, 0, 0], "around it");
    // Half covered, the card's own color is graded and goes on at half.
    let faint: [i32; 3] = std::array::from_fn(|i| ([255, 0, 0][i] + GRAY[i]) / 2);
    assert_near(colour_at(&timeline, 105, 160, 90), faint, "half covered");
}

#[test]
fn an_adjustment_can_dissolve_in_and_its_grade_reaches_the_copy_plan_and_the_cache() {
    let dir = workspace("adjust_cache");
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |looks: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3}}]}},
                      {{"id": "v2", "kind": "video", "clips": [{looks}]}}]}}"#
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
    let darker = |brightness: f64| {
        format!(
            r#"{{"id": "look", "adjustment": {{}}, "start": 1, "duration": 1, "grade": {{"brightness": {brightness}}}}}"#
        )
    };
    assert_eq!(render(&write("")).copied, 90);
    // Only the second under it is not copied.
    let graded = render(&write(&darker(-0.2)));
    assert_eq!(graded.copied, 60);
    let again = render(&write(&darker(-0.2)));
    assert_eq!(again.cached, again.frames - again.copied);
    let other = render(&write(&darker(-0.3)));
    assert_eq!(other.cached, 0, "another grade is another picture");

    // A dissolve from a clip into the adjustment mixes the two results.
    let timeline = write(
        r##"{"id": "band", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 0, "duration": 1},
            {"id": "look", "adjustment": {}, "start": 1, "duration": 1, "grade": {"brightness": -1},
             "transition": {"kind": "dissolve", "duration": 1}}"##,
    );
    let middle = |frame: i64| colour_at(&timeline, frame, 160, 90)[1];
    // White at first, then the source pushed to black; at frame 30 it is 15.5/30 through.
    assert!(
        middle(10) > 250 && middle(50) < 5,
        "{} {}",
        middle(10),
        middle(50)
    );
    let expected = (255.0 * (1.0 - 15.5 / 30.0)) as i32;
    assert!(
        (middle(30) - expected).abs() <= 4,
        "{} {expected}",
        middle(30)
    );
}

#[test]
fn check_reports_blends_and_adjustments_over_nothing() {
    let dir = workspace("adjust_check");
    let timeline = load_with_compositions(
        &dir,
        "",
        r##"{"id": "picture", "kind": "video", "clips": [
                {"id": "card", "shape": {"size": [1, 1], "color": "#c86432"}, "start": 1, "duration": 1}]},
            {"id": "over", "kind": "video", "clips": [
                {"id": "look", "adjustment": {}, "start": 0, "duration": 2, "grade": {"saturation": 0}},
                {"id": "glow", "shape": {"size": [1, 1]}, "start": 2, "duration": 1, "blend": "screen"}]}"##,
    );
    let quick = dukcut_engine::check::CheckOptions {
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let found: Vec<(&str, f64, f64)> = dukcut_engine::check::check(&timeline, &quick)
        .unwrap()
        .into_iter()
        .filter(|finding| finding.code == "nothing_beneath")
        .map(|finding| (finding.code, finding.start, finding.end))
        .collect();
    // The adjustment's first second, and the whole of the blended clip.
    assert_eq!(
        found,
        [("nothing_beneath", 0.0, 1.0), ("nothing_beneath", 2.0, 3.0)]
    );
}

const RED: [i32; 3] = [255, 0, 0];
const GREEN: [i32; 3] = [0, 255, 0];
const BLUE: [i32; 3] = [0, 0, 255];
const BLACK: [i32; 3] = [0, 0, 0];

/// Red on the left half, blue on the right, a green square 40 pixels wide
/// in the middle (140..180 across, 70..110 down), for `seconds`; then the
/// tracks `above`.
fn halves(seconds: u32, above: &str) -> String {
    format!(
        r##"{{"id": "left", "kind": "video", "clips": [
                {{"id": "red", "shape": {{"size": [0.5, 1], "color": "#ff0000"}}, "position": [-0.5, 0], "start": 0, "duration": {seconds}}}]}},
            {{"id": "right", "kind": "video", "clips": [
                {{"id": "blue", "shape": {{"size": [0.5, 1], "color": "#0000ff"}}, "position": [0.5, 0], "start": 0, "duration": {seconds}}}]}},
            {{"id": "middle", "kind": "video", "clips": [
                {{"id": "green", "shape": {{"size": [0.125, 0.2222], "color": "#00ff00"}}, "start": 0, "duration": {seconds}}}]}}{above}"##
    )
}

#[test]
fn an_adjustment_scales_moves_and_turns_everything_beneath_it_as_one_picture() {
    let dir = workspace("adjust_move");
    let timeline = load_with_compositions(
        &dir,
        "",
        &halves(
            6,
            r##", {"id": "moves", "kind": "video", "clips": [
                {"id": "zoom", "adjustment": {}, "start": 1, "duration": 1, "scale": 2},
                {"id": "move", "adjustment": {}, "start": 2, "duration": 1, "position": [0.5, 0.25]},
                {"id": "turn", "adjustment": {}, "start": 3, "duration": 1, "rotation": 90},
                {"id": "faint", "adjustment": {}, "start": 4, "duration": 1, "scale": 0.5, "opacity": 0.5},
                {"id": "masked", "adjustment": {}, "start": 5, "duration": 1, "scale": 0.5,
                 "mask": {"size": [0.5, 1], "position": [-0.5, 0]}}]}"##,
        ),
    );
    assert_near(colour_at(&timeline, 15, 190, 90), BLUE, "before it");
    // Twice the size about the middle: the square reaches 120..200.
    assert_near(colour_at(&timeline, 45, 190, 90), GREEN, "zoomed in");
    assert_near(colour_at(&timeline, 45, 190, 125), GREEN, "zoomed in, down");
    assert_near(colour_at(&timeline, 45, 110, 90), RED, "zoomed in, left");
    assert_near(colour_at(&timeline, 45, 230, 90), BLUE, "zoomed in, right");
    // Moved by half the width's half to the right, a quarter of the
    // height's half down: what it leaves bare is the background.
    assert_near(colour_at(&timeline, 75, 40, 90), BLACK, "bared on the left");
    assert_near(colour_at(&timeline, 75, 300, 10), BLACK, "bared at the top");
    assert_near(
        colour_at(&timeline, 75, 230, 100),
        GREEN,
        "the square moved",
    );
    assert_near(colour_at(&timeline, 75, 120, 90), RED, "red moved");
    // A quarter turn clockwise: the left half is now on top, and the sides
    // of the canvas are bare.
    assert_near(colour_at(&timeline, 105, 160, 20), RED, "turned, top");
    assert_near(colour_at(&timeline, 105, 160, 160), BLUE, "turned, bottom");
    assert_near(colour_at(&timeline, 105, 160, 90), GREEN, "turned, middle");
    assert_near(colour_at(&timeline, 105, 20, 90), BLACK, "turned, bare");
    // At half opacity, the changed picture over the one it changed.
    assert_near(
        colour_at(&timeline, 135, 20, 20),
        [128, 0, 0],
        "half of the bare corner",
    );
    assert_near(
        colour_at(&timeline, 135, 175, 90),
        [0, 128, 128],
        "half of blue moved over green",
    );
    // Inside its mask, the smaller picture; outside it, what was there.
    assert_near(colour_at(&timeline, 165, 20, 20), BLACK, "inside the mask");
    assert_near(
        colour_at(&timeline, 165, 100, 90),
        RED,
        "inside the mask, red",
    );
    assert_near(colour_at(&timeline, 165, 300, 20), BLUE, "outside the mask");

    let overview = describe::overview(&timeline, None);
    assert!(
        overview.contains("zoom  1.000-2.000  adjustment scale 2")
            && overview.contains("move  2.000-3.000  adjustment position 0.5,0.25")
            && overview.contains("turn  3.000-4.000  adjustment rotation 90"),
        "{overview}"
    );
}

#[test]
fn an_animated_zoom_follows_its_keys_and_eases_past_them() {
    let dir = workspace("adjust_animated");
    let timeline = load_with_compositions(
        &dir,
        "",
        &halves(
            2,
            r##", {"id": "moves", "kind": "video", "clips": [
                {"id": "zoom", "adjustment": {}, "start": 0, "duration": 2,
                 "scale": [{"t": 0, "v": 1, "ease": "out_back"}, {"t": 1, "v": 2}]}]}"##,
        ),
    );
    let zoom = &timeline.tracks[3].clips[0];
    let mut largest: f64 = 0.0;
    for frame in [0, 8, 16, 22, 26, 45] {
        let scale = zoom
            .scale
            .at(zoom.local_seconds(frame, timeline.fps))
            .unwrap()
            .xy()[0];
        largest = largest.max(scale);
        // The square's right edge, 20 pixels from the middle at scale 1.
        let edge = 160 + (20.0 * scale) as u32;
        assert_near(
            colour_at(&timeline, frame, edge - 3, 90),
            GREEN,
            &format!("inside at frame {frame}, scale {scale}"),
        );
        assert_near(
            colour_at(&timeline, frame, edge + 4, 90),
            BLUE,
            &format!("outside at frame {frame}, scale {scale}"),
        );
    }
    assert!(largest > 2.05, "the ease overshoots: {largest}");
}

#[test]
fn an_identity_transform_changes_nothing() {
    let dir = workspace("adjust_identity");
    let frame = |adjustment: &str| {
        let above = match adjustment {
            "" => String::new(),
            _ => format!(r#", {{"id": "fx", "kind": "video", "clips": [{adjustment}]}}"#),
        };
        let timeline = load_with_compositions(&dir, "", &halves(1, &above));
        stills::frame(&timeline, 15, None).unwrap()
    };
    let graded = frame(
        r#"{"id": "look", "adjustment": {}, "start": 0, "duration": 1, "grade": {"saturation": 0.5}}"#,
    );
    let still = frame(
        r#"{"id": "look", "adjustment": {}, "start": 0, "duration": 1, "grade": {"saturation": 0.5},
            "scale": [{"t": 0, "v": 1}, {"t": 1, "v": 1}], "position": [0, 0], "rotation": 360}"#,
    );
    assert!(graded == still, "a whole turn at scale 1 is no move");
    let plain = frame("");
    let turned =
        frame(r#"{"id": "look", "adjustment": {}, "start": 0, "duration": 1, "rotation": -720}"#);
    assert!(plain == turned, "nothing else either");
}

#[test]
fn inside_a_composition_a_moved_picture_leaves_its_bare_part_clear() {
    let dir = workspace("adjust_move_nested");
    let compositions = r##""card": {"tracks": [
            {"id": "c_picture", "kind": "video", "clips": [
                {"id": "c_red", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 1}]},
            {"id": "c_square", "kind": "video", "clips": [
                {"id": "c_green", "shape": {"size": [0.125, 0.2222], "color": "#00ff00"}, "start": 0, "duration": 1}]},
            {"id": "c_look", "kind": "video", "clips": [
                {"id": "c_small", "adjustment": {}, "start": 0, "duration": 1, "scale": 0.5,
                 "grade": {"saturation": 0}}]}]}"##;
    let timeline = load_with_compositions(
        &dir,
        compositions,
        r##"{"id": "outside", "kind": "video", "clips": [
                {"id": "blue", "shape": {"size": [1, 1], "color": "#0000ff"}, "start": 0, "duration": 2}]},
            {"id": "cards", "kind": "video", "clips": [
                {"id": "card", "composition": "card", "start": 0, "duration": 1},
                {"id": "half", "composition": "card", "start": 1, "duration": 1, "opacity": 0.5}]}"##,
    );
    // Half the size: the card covers 80..240 across and 45..135 down.
    assert_near(colour_at(&timeline, 15, 20, 20), BLUE, "what is under it");
    assert_near(colour_at(&timeline, 15, 300, 160), BLUE, "under it, bottom");
    // In black and white: the BT.709 luma of red and of green.
    assert_near(colour_at(&timeline, 15, 100, 60), [54; 3], "red, smaller");
    assert_near(
        colour_at(&timeline, 15, 166, 90),
        [182; 3],
        "green, smaller",
    );
    // The composition at half opacity: half of it over blue, blue around.
    assert_near(colour_at(&timeline, 45, 20, 20), BLUE, "around it, faded");
    assert_near(colour_at(&timeline, 45, 100, 60), [27, 27, 155], "faded");
}

#[test]
fn a_moving_adjustment_can_dissolve_in() {
    let dir = workspace("adjust_move_dissolve");
    let timeline = load_with_compositions(
        &dir,
        "",
        &halves(
            2,
            r##", {"id": "moves", "kind": "video", "clips": [
                {"id": "same", "adjustment": {}, "start": 0, "duration": 1},
                {"id": "small", "adjustment": {}, "start": 1, "duration": 1, "scale": 0.5,
                 "transition": {"kind": "dissolve", "duration": 1}}]}"##,
        ),
    );
    let corner = |frame: i64| colour_at(&timeline, frame, 20, 20)[0];
    assert!(
        corner(10) > 250 && corner(50) < 5,
        "{} {}",
        corner(10),
        corner(50)
    );
    let expected = (255.0 * (1.0 - 15.5 / 30.0)) as i32;
    assert!(
        (corner(30) - expected).abs() <= 4,
        "{} {expected}",
        corner(30)
    );
}

/// Luma along rows 40 and 90 of each frame of a 30 fps file, every 8
/// pixels.
fn lumas(path: &std::path::Path, frames: std::ops::Range<i64>) -> Vec<Vec<i32>> {
    let mut reader = VideoReader::open(path).unwrap();
    frames
        .map(|frame| {
            let picture = reader
                .frame_at(FrameRate::new(30, 1).frame_time(frame))
                .unwrap();
            let (data, stride) = (picture.data(0), picture.stride(0));
            [40, 90]
                .into_iter()
                .flat_map(|y| {
                    (0..320)
                        .step_by(8)
                        .map(move |x| data[y * stride + x] as i32)
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_moving_adjustment_renders_the_same_in_any_range_and_reaches_the_copy_plan_and_the_cache() {
    let dir = workspace("adjust_move_render");
    // Pictures: a range is the same stretch of the whole.
    let timeline = load_with_compositions(
        &dir,
        "",
        &halves(
            3,
            r##", {"id": "moves", "kind": "video", "clips": [
                {"id": "zoom", "adjustment": {}, "start": 0, "duration": 3,
                 "scale": [{"t": 0, "v": 1}, {"t": 3, "v": 1.8, "ease": "in_out"}],
                 "rotation": [{"t": 0, "v": 0}, {"t": 3, "v": -30}], "effects": {"vignette": 0.5}}]}"##,
        ),
    );
    let render = |timeline: &Timeline, name: &str, options: &RenderOptions| {
        let output = dir.join(name);
        let stats = dukcut_engine::render(timeline, &output, options).unwrap();
        (stats, output)
    };
    let plain = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let (_, full) = render(&timeline, "full.mp4", &plain);
    let range = 40..70;
    let (_, part) = render(
        &timeline,
        "part.mp4",
        &RenderOptions {
            frames: Some(range.clone()),
            ..plain.clone()
        },
    );
    let (whole, part) = (lumas(&full, range.clone()), lumas(&part, 0..30));
    for (n, (a, b)) in whole.iter().zip(&part).enumerate() {
        let off = a.iter().zip(b).map(|(a, b)| (a - b).abs()).max().unwrap();
        assert!(off <= 3, "frame {}: off by {off}", range.start + n as i64);
    }

    // Footage under a zoom that changes no color is not copied while it
    // plays, and its scale is part of the pieces.
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("a.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let path = dir.join("project.json");
    let write = |scale: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}}},
                    "tracks": [{{"id": "v1", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 3}}]}},
                      {{"id": "v2", "kind": "video", "clips": [
                        {{"id": "zoom", "adjustment": {{}}, "start": 1, "duration": 1, "scale": {scale}}}]}}]}}"#
            ),
        )
        .unwrap();
        dukcut_engine::load(&path).unwrap()
    };
    let cached = RenderOptions {
        cache: Some(dir.join("cache")),
        ..plain.clone()
    };
    let zoomed = write("1.5");
    let (first, _) = render(&zoomed, "out.mp4", &cached);
    assert_eq!(first.copied, 60, "only the second under it is encoded");
    let (again, _) = render(&zoomed, "out.mp4", &cached);
    assert_eq!(again.cached, again.frames - again.copied);
    let other = write("1.6");
    assert_eq!(
        dukcut_core::diff::changed_frames(&zoomed, &other),
        [30..60],
        "another scale is another picture"
    );
    let (stats, _) = render(&other, "out.mp4", &cached);
    assert_eq!((stats.copied, stats.cached), (60, 0));
}

#[test]
fn check_leaves_out_text_while_an_adjustment_moves_it() {
    if !common::has_font() {
        return;
    }
    let dir = workspace("adjust_move_check");
    let timeline = load_with_compositions(
        &dir,
        "",
        r##"{"id": "words", "kind": "video", "clips": [
                {"id": "title", "text": {"content": "Hello"}, "position": [0.95, 0], "start": 0, "duration": 3}]},
            {"id": "moves", "kind": "video", "clips": [
                {"id": "small", "adjustment": {}, "start": 1, "duration": 1, "scale": 0.5}]}"##,
    );
    let quick = dukcut_engine::check::CheckOptions {
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let found: Vec<(f64, f64)> = dukcut_engine::check::check(&timeline, &quick)
        .unwrap()
        .into_iter()
        .filter(|finding| finding.code == "text_clipped")
        .map(|finding| (finding.start, finding.end))
        .collect();
    assert_eq!(found, [(0.0, 1.0), (2.0, 3.0)]);
}
