//! Motion blur: what a clip moves is streaked along its way by the
//! shutter, sharp where it rests; an adjustment clip blurs what it moves
//! beneath it; footage is smeared along the motion found in it, by how
//! much source each output frame covers, with still parts left exactly as
//! they are; and renders agree however they are split, cached or copied.

use crate::common;

use std::path::Path;

use common::{
    media::make_clip,
    options,
    project::{load_at_fps, load_with_compositions},
    workspace,
};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::image::Image;
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::{EncodeOptions, VideoReader, Writer};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn draw(timeline: &Timeline, frame: i64) -> Image {
    stills::frame(timeline, frame, None).unwrap()
}

/// The luma of an R'G'B' pixel of a gray picture.
fn gray(image: &Image, x: u32, y: u32) -> u8 {
    image.pixel(x, y)[1]
}

/// The first and last columns of row `y` brighter than `above`, and the
/// light along the row above `floor`.
fn lit(image: &Image, y: u32, above: u8, floor: u8) -> (u32, u32, u64) {
    let columns: Vec<u32> = (0..image.width)
        .filter(|&x| gray(image, x, y) > above)
        .collect();
    let light = (0..image.width)
        .map(|x| gray(image, x, y).saturating_sub(floor) as u64)
        .sum();
    (columns[0], *columns.last().unwrap(), light)
}

/// A white 40×40 square on black that crosses from x = 10 to x = 310
/// (300 pixels a second, 10 a frame) in the first second and rests at
/// the end for the next, with `fields`.
fn crossing(fields: &str) -> String {
    format!(
        r##"{{"id": "v", "kind": "video", "clips": [
            {{"id": "square", "shape": {{"size": [0.125, 0.2222], "color": "#ffffff"}}, "start": 0, "duration": 2,
              "position": [{{"t": 0, "v": [-0.8125, 0]}}, {{"t": 1, "v": [1.0625, 0]}}]{fields}}}]}}"##
    )
}

#[test]
fn a_moving_shape_streaks_by_the_shutter_and_is_sharp_where_it_rests() {
    let dir = workspace("motion_blur_crossing");
    let plain = load_with_compositions(&dir, "", &crossing(""));
    let half = load_with_compositions(&dir, "", &crossing(r#", "motion_blur": {}"#));
    let whole = load_with_compositions(&dir, "", &crossing(r#", "motion_blur": {"shutter": 1}"#));
    let off = load_with_compositions(&dir, "", &crossing(r#", "motion_blur": {"shutter": 0}"#));
    let y = HEIGHT / 2;
    // Halfway across: 40 pixels sharp, 45 at a half-frame shutter, 50 at
    // a whole frame, as much light all the same.
    let (a, b, light) = lit(&draw(&plain, 15), y, 20, 16);
    assert_eq!(b - a + 1, 40);
    for (timeline, streak) in [(&half, 45), (&whole, 50)] {
        // The streak fades out over the shutter's travel: at a whole frame
        // its last pixel at each end is lit a twentieth of the time.
        let (a2, b2, light2) = lit(&draw(timeline, 15), y, 8, 16);
        assert!(
            ((b2 - a2 + 1) as i64 - streak).abs() <= 1,
            "{a2}..{b2}, not {streak} long"
        );
        // Centred on where the square is at the frame's time.
        assert!(((a2 + b2) as i64 - (a + b) as i64).abs() <= 1);
        assert!((light2 as f64 / light as f64 - 1.0).abs() < 0.02);
    }
    // The first frame: before the start the square holds still, so only
    // the half of the exposure after it moves it, 2.5 pixels.
    let (a0, b0, _) = lit(&draw(&half, 0), y, 20, 16);
    assert!((42..=43).contains(&(b0 - a0 + 1)), "{a0}..{b0}");
    // Once it rests, and on its last frame, the same picture to the bit.
    for frame in [31, 40, 59] {
        assert!(draw(&half, frame).pixels == draw(&plain, frame).pixels);
        assert!(draw(&whole, frame).pixels == draw(&plain, frame).pixels);
    }
    // Shutter 0 is no motion blur at all.
    assert!(off.tracks[0].clips[0].motion_blur.is_none());
    for frame in [0, 15] {
        assert!(draw(&off, frame).pixels == draw(&plain, frame).pixels);
    }
}

/// White 12×12 squares on a grid over black, under an adjustment clip
/// with `fields` for the first second.
fn squares_under(fields: &str) -> String {
    let mut clips = Vec::new();
    for (i, (x, y)) in [
        (-0.6, -0.5),
        (0.0, -0.5),
        (0.6, -0.5),
        (-0.6, 0.5),
        (0.0, 0.0),
        (0.6, 0.5),
        (0.6, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        clips.push(format!(
            r##"{{"id": "s{i}", "shape": {{"size": [0.0375, 0.0667], "color": "#ffffff"}}, "start": 0, "duration": 1, "position": [{x}, {y}]}}"##
        ));
    }
    let mut tracks = Vec::new();
    for (i, clip) in clips.iter().enumerate() {
        tracks.push(format!(
            r#"{{"id": "t{i}", "kind": "video", "clips": [{clip}]}}"#
        ));
    }
    if !fields.is_empty() {
        tracks.push(format!(
            r#"{{"id": "adjust", "kind": "video", "clips": [{{"id": "a", "adjustment": {{}}, "start": 0, "duration": 1{fields}}}]}}"#
        ));
    }
    tracks.join(",")
}

/// How many pixels are neither black nor white: edges, and streaks.
fn partial(image: &Image) -> usize {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| (30..225).contains(&gray(image, x, y)))
        .count()
}

#[test]
fn a_shaking_adjustment_clip_blurs_everything_beneath_until_the_shake_dies_away() {
    let dir = workspace("motion_blur_shake");
    let shake =
        r#", "shake": {"amount": [{"t": 0, "v": 0.03}, {"t": 0.5, "v": 0}], "frequency": 15}"#;
    let sharp = load_with_compositions(&dir, "", &squares_under(shake));
    let blurred = load_with_compositions(
        &dir,
        "",
        &squares_under(&format!(r#"{shake}, "motion_blur": {{"shutter": 1}}"#)),
    );
    let still = load_with_compositions(&dir, "", &squares_under(""));
    // While it shakes, the squares are streaked: more pixels between
    // black and white than the sharp shake has, by a fifth again over the
    // frames (where it turns round it hardly moves).
    let (mut sharp_edges, mut streaks) = (0, 0);
    for frame in 1..12 {
        let (a, b) = (
            partial(&draw(&sharp, frame)),
            partial(&draw(&blurred, frame)),
        );
        (sharp_edges, streaks) = (sharp_edges + a, streaks + b);
    }
    assert!(streaks * 5 > sharp_edges * 6, "{sharp_edges} -> {streaks}");
    // Once the shake has died away, the picture is the one without it,
    // to the bit.
    for frame in [17, 20, 29] {
        let image = draw(&blurred, frame);
        assert!(image.pixels == draw(&sharp, frame).pixels, "frame {frame}");
        assert!(image.pixels == draw(&still, frame).pixels, "frame {frame}");
    }
}

/// The columns and rows a bright spot spans around `(x, y)`, within
/// `reach` pixels: its width across and its height down.
fn spread(image: &Image, (x, y): (u32, u32), reach: u32) -> (u32, u32) {
    let across = (x - reach..x + reach)
        .filter(|&c| gray(image, c, y) > 30)
        .count();
    let down = (y - reach..y + reach)
        .filter(|&r| gray(image, x, r) > 30)
        .count();
    (across as u32, down as u32)
}

#[test]
fn a_zoom_punch_on_an_adjustment_clip_streaks_along_radii_and_not_at_the_center() {
    let dir = workspace("motion_blur_zoom");
    let zoom = r#", "scale": [{"t": 0, "v": 1}, {"t": 0.2, "v": 2}]"#;
    let sharp = load_with_compositions(&dir, "", &squares_under(zoom));
    let blurred = load_with_compositions(
        &dir,
        "",
        &squares_under(&format!(r#"{zoom}, "motion_blur": {{}}"#)),
    );
    let frame = 3;
    let (a, b) = (draw(&sharp, frame), draw(&blurred, frame));
    // The square at the middle hardly moves: as sharp as without.
    let middle = (WIDTH / 2, HEIGHT / 2);
    assert_eq!(spread(&b, middle, 20), spread(&a, middle, 20));
    // The one out to the right, at x = 256 at scale 1 and 16 pixels
    // further out each frame, streaks across by half that (a ramp of 8
    // pixels over each edge, half of it outside), not down.
    let scale = 1.0 + (frame as f64 / 30.0) / 0.2;
    let out = ((160.0 + 0.6 * 160.0 * scale) as u32, HEIGHT / 2);
    let (sharp_across, sharp_down) = spread(&a, out, 22);
    let (across, down) = spread(&b, out, 22);
    assert!(across >= sharp_across + 4, "{sharp_across} -> {across}");
    let ramp = |image: &Image| {
        (out.0 - 22..out.0 + 22)
            .filter(|&c| (30..225).contains(&gray(image, c, out.1)))
            .count()
    };
    assert!(
        ramp(&b) >= 12 && ramp(&a) <= 4,
        "{} -> {}",
        ramp(&a),
        ramp(&b)
    );
    assert!(down <= sharp_down + 1, "{sharp_down} -> {down}");
}

// Footage: a textured square moving right over a still, textured ground.

/// The square: its side, where it starts, and how far it moves on each
/// source frame.
const SIDE: u32 = 40;
const START: (u32, u32) = (40, 70);
const STEP: u32 = 8;

/// The same pseudo-random byte for the same arguments.
fn noise(x: u32, y: u32, salt: u32) -> u32 {
    let mut z = (x as u64) << 32 ^ (y as u64) << 8 ^ salt as u64;
    z = z.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (z >> 56) as u32
}

/// Luma of source frame `n` at `(x, y)`: the square at `left(n)` over the
/// ground; from frame `cut` on, another shot: fine noise, and no square.
fn luma(n: u32, x: u32, y: u32, cut: u32) -> u8 {
    if n >= cut {
        return (16 + noise(x / 2, y / 2, 77) * 219 / 255) as u8;
    }
    let left = START.0 + STEP * n;
    if (left..left + SIDE).contains(&x) && (START.1..START.1 + SIDE).contains(&y) {
        return (175 + noise((x - left) / 2, (y - START.1) / 2, 9) / 5) as u8;
    }
    (16 + noise(x / 16, y / 16, 1) / 4 + noise(x / 4, y / 4, 2) / 8 + noise(x, y, 3) / 32) as u8
}

/// A silent 30 fps source of `frames` frames of [`luma`].
fn make_square(path: &Path, frames: u32, cut: u32) {
    let fps = FrameRate::new(30, 1);
    let mut writer = Writer::create(path, WIDTH, HEIGHT, fps, None, &options()).unwrap();
    for n in 0..frames {
        writer
            .write_video(|[y, u, v], _| {
                for (i, value) in y.iter_mut().enumerate() {
                    *value = luma(n, i as u32 % WIDTH, i as u32 / WIDTH, cut);
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

fn video(clips: &str) -> String {
    format!(r#"{{"id": "v", "kind": "video", "clips": [{clips}]}}"#)
}

/// The columns of row `y` (through the square) where `image` differs from
/// `plain` by more than a little, as a span: how far beyond the square's
/// own outline the blur reaches.
fn changed(image: &Image, plain: &Image, y: u32) -> Option<(u32, u32)> {
    let columns: Vec<u32> = (0..WIDTH)
        .filter(|&x| gray(image, x, y).abs_diff(gray(plain, x, y)) > 6)
        .collect();
    Some((*columns.first()?, *columns.last()?))
}

/// Where the square is in a sharp picture along row `y`: its first and
/// last columns brighter than the ground can be.
fn square_at(image: &Image, y: u32) -> (u32, u32) {
    let (a, b, _) = lit(image, y, 150, 0);
    (a, b)
}

/// Checks that, at `frame`, `blurred` streaks the square `growth` pixels
/// longer than `plain` shows it (to within a pixel and a half on each
/// side), centred, and leaves everything away from it exactly as it is.
#[track_caller]
fn assert_streak(blurred: &Timeline, plain: &Timeline, frame: i64, growth: f64) {
    let (image, sharp) = (draw(blurred, frame), draw(plain, frame));
    let mut sizes = Vec::new();
    for y in [START.1 + 6, START.1 + 20, START.1 + 33] {
        let (a, b) = square_at(&sharp, y);
        let (c, d) = changed(&image, &sharp, y).expect("something changed");
        // What changed reaches beyond the outline on both sides by about
        // half the growth, and inside it as far.
        let (left, right) = (a as f64 - c as f64, d as f64 - b as f64);
        sizes.push((left, right));
        assert!(
            (left - growth / 2.0).abs() <= 1.5 && (right - growth / 2.0).abs() <= 1.5,
            "frame {frame} row {y}: {left} and {right} beyond, not {}",
            growth / 2.0
        );
    }
    // Rows above and below the square, and the ground beyond its streak,
    // are as they were.
    for y in [10, START.1 - 12, START.1 + SIDE + 12, HEIGHT - 10] {
        for x in 0..WIDTH {
            assert_eq!(
                gray(&image, x, y),
                gray(&sharp, x, y),
                "frame {frame} at ({x}, {y})"
            );
        }
    }
}

#[test]
fn footage_blur_streaks_a_moving_thing_by_shutter_times_its_motion_and_leaves_the_rest() {
    let dir = workspace("motion_blur_footage");
    make_square(&dir.join("a.mp4"), 24, u32::MAX);
    let assets = r#""a": {"path": "a.mp4"}"#;
    // The first 0.4 s of the asset, then its last 0.2 s up to its end.
    let clips = |fields: &str| {
        video(&format!(
            r#"{{"id": "head", "asset": "a", "start": 0, "duration": 0.4{fields}}},
               {{"id": "tail", "asset": "a", "start": 0.4, "in": 0.6, "duration": 0.2{fields}}}"#
        ))
    };
    let plain = load_at_fps(&dir, "30", assets, &clips(""));
    let half = load_at_fps(&dir, "30", assets, &clips(r#", "motion_blur": {}"#));
    let whole = load_at_fps(
        &dir,
        "30",
        assets,
        &clips(r#", "motion_blur": {"shutter": 1}"#),
    );
    // The asset's first frame, a frame in the middle, and its last one,
    // which follows the motion from the frame before it.
    for frame in [0, 5, 17] {
        assert_streak(&half, &plain, frame, 0.5 * STEP as f64);
        assert_streak(&whole, &plain, frame, STEP as f64);
    }
    // Only what the clip moves: none here.
    let still = load_at_fps(
        &dir,
        "30",
        assets,
        &clips(r#", "motion_blur": {"footage": false}"#),
    );
    for frame in [0, 5, 17] {
        assert!(draw(&still, frame).pixels == draw(&plain, frame).pixels);
    }
}

#[test]
fn footage_blur_follows_how_much_source_each_frame_covers() {
    let dir = workspace("motion_blur_speed");
    make_square(&dir.join("a.mp4"), 24, u32::MAX);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let clip = |fields: &str| {
        video(&format!(
            r#"{{"id": "c", "asset": "a", "start": 0, "in": 0.1, "duration": 0.3{fields}}}"#
        ))
    };
    let load = |fields: &str| load_at_fps(&dir, "30", assets, &clip(fields));
    // Twice as fast, frame by frame: twice as far.
    let fast = load(r#", "speed": 2"#);
    assert_streak(
        &load(r#", "speed": 2, "motion_blur": {}"#),
        &fast,
        3,
        STEP as f64,
    );
    // Backwards, as far as forwards, centred the same.
    let back = load(r#", "speed": -1"#);
    assert_streak(
        &load(r#", "speed": -1, "motion_blur": {}"#),
        &back,
        4,
        0.5 * STEP as f64,
    );
    // Averaging two frames already blurs: left as `blend` makes it.
    let blend = load(r#", "speed": 2, "frames": "blend""#);
    let blend_blurred = load(r#", "speed": 2, "frames": "blend", "motion_blur": {}"#);
    for frame in 0..9 {
        assert!(draw(&blend_blurred, frame).pixels == draw(&blend, frame).pixels);
    }
    // A freeze frame does not move.
    let frozen = load(r#", "speed": 0"#);
    let frozen_blurred = load(r#", "speed": 0, "motion_blur": {"shutter": 2}"#);
    assert!(!frozen_blurred.tracks[0].clips[0].blurs_footage());
    for frame in [0, 4] {
        assert!(draw(&frozen_blurred, frame).pixels == draw(&frozen, frame).pixels);
    }
}

#[test]
fn slow_motion_with_flow_is_smeared_along_the_motion_of_each_moment() {
    let dir = workspace("motion_blur_flow");
    make_square(&dir.join("a.mp4"), 24, u32::MAX);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let clip = |fields: &str| {
        video(&format!(
            r#"{{"id": "c", "asset": "a", "start": 0, "in": 0.2, "duration": 0.4, "speed": 0.25{fields}}}"#
        ))
    };
    let flow = load_at_fps(&dir, "30", assets, &clip(r#", "frames": "flow""#));
    let blurred = load_at_fps(
        &dir,
        "30",
        assets,
        &clip(r#", "frames": "flow", "motion_blur": {"shutter": 2}"#),
    );
    // A quarter of a source frame per output frame, a shutter of two:
    // half a source frame's motion, on source frames and between them.
    for frame in [0, 1, 2, 3, 6] {
        assert_streak(&blurred, &flow, frame, 0.25 * 2.0 * STEP as f64);
    }
    // Blended slow motion: each of the two frames smeared, then mixed.
    let blend = load_at_fps(&dir, "30", assets, &clip(r#", "frames": "blend""#));
    let blend_blurred = load_at_fps(
        &dir,
        "30",
        assets,
        &clip(r#", "frames": "blend", "motion_blur": {"shutter": 2}"#),
    );
    assert!(draw(&blend_blurred, 2).pixels != draw(&blend, 2).pixels);
}

#[test]
fn across_a_cut_in_the_source_footage_is_left_sharp() {
    let dir = workspace("motion_blur_cut");
    // From frame 10 on, the ground is another place: frame 9 and 10 are
    // unrelated.
    make_square(&dir.join("a.mp4"), 24, 10);
    let assets = r#""a": {"path": "a.mp4"}"#;
    let clip = |fields: &str| {
        video(&format!(
            r#"{{"id": "c", "asset": "a", "start": 0, "duration": 0.6{fields}}}"#
        ))
    };
    let plain = load_at_fps(&dir, "30", assets, &clip(""));
    let blurred = load_at_fps(&dir, "30", assets, &clip(r#", "motion_blur": {}"#));
    assert!(draw(&blurred, 9).pixels == draw(&plain, 9).pixels);
    // Before it, smeared as usual; after it, the new shot does not move.
    assert_streak(&blurred, &plain, 8, 0.5 * STEP as f64);
    assert!(draw(&blurred, 12).pixels == draw(&plain, 12).pixels);
}

#[test]
fn a_project_wide_motion_blur_applies_to_every_clip_but_those_with_their_own() {
    let dir = workspace("motion_blur_project");
    make_square(&dir.join("a.mp4"), 24, u32::MAX);
    let write = |output: &str, fields: &str| {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{output}}},
                "assets": {{"a": {{"path": "a.mp4"}}}},
                "tracks": [{}]}}"#,
            video(&format!(
                r#"{{"id": "c", "asset": "a", "start": 0, "duration": 0.5{fields}}}"#
            ))
        );
        let path = dir.join("project.json");
        std::fs::write(&path, json).unwrap();
        dukcut_engine::load(&path).unwrap()
    };
    let plain = write("", "");
    let everywhere = write(r#", "motion_blur": {}"#, "");
    let own = write(
        r#", "motion_blur": {}"#,
        r#", "motion_blur": {"shutter": 1}"#,
    );
    let opted_out = write(
        r#", "motion_blur": {}"#,
        r#", "motion_blur": {"shutter": 0}"#,
    );
    assert_streak(&everywhere, &plain, 5, 0.5 * STEP as f64);
    assert_streak(&own, &plain, 5, STEP as f64);
    assert!(draw(&opted_out, 5).pixels == draw(&plain, 5).pixels);
    let described = dukcut_core::describe::clip(&everywhere, "c").unwrap();
    assert!(described.contains("motion_blur 0.5 footage"), "{described}");
}

/// Decodes every frame of a rendered file, luma only.
fn decoded(path: &Path, count: i64) -> Vec<Vec<u8>> {
    let fps = FrameRate::new(30, 1);
    let mut reader = VideoReader::open(path).unwrap();
    (0..count)
        .map(|n| {
            let picture = reader.frame_at(fps.frame_time(n)).unwrap();
            let stride = picture.stride(0);
            (0..HEIGHT as usize)
                .flat_map(|y| picture.data(0)[y * stride..][..WIDTH as usize].to_vec())
                .collect()
        })
        .collect()
}

#[test]
fn ranges_pieces_the_cache_and_stream_copy_agree() {
    let dir = workspace("motion_blur_pieces");
    make_square(&dir.join("a.mp4"), 24, u32::MAX);
    let source = EncodeOptions {
        keyframe_interval: Some(30),
        ..options()
    };
    make_clip(&dir.join("flat.mp4"), 30, 90, &source, |_| 100, |_| 0.5);
    let assets = r#""a": {"path": "a.mp4"}, "flat": {"path": "flat.mp4"}"#;
    let tracks = |shutter: &str| {
        format!(
            r##"{},
            {{"id": "title", "kind": "video", "clips": [
              {{"id": "t", "shape": {{"size": [0.1, 0.1], "color": "#ff0000"}}, "start": 0, "duration": 2,
                "position": [{{"t": 0, "v": [-1, -0.5]}}, {{"t": 2, "v": [1, 0.5]}}], "motion_blur": {{"shutter": {shutter}}}}}]}}"##,
            video(&format!(
                r#"{{"id": "c", "asset": "a", "start": 0, "duration": 0.7, "motion_blur": {{"shutter": {shutter}}}}},
                   {{"id": "d", "asset": "a", "start": 0.7, "in": 0.1, "duration": 0.6, "speed": -0.5, "frames": "flow", "motion_blur": {{"shutter": {shutter}}}}},
                   {{"id": "e", "asset": "a", "start": 1.3, "in": 0.2, "duration": 0.7, "speed": 0.3, "frames": "blend", "motion_blur": {{"shutter": {shutter}}}}}"#
            ))
        )
    };
    let timeline = load_at_fps(&dir, "30", assets, &tracks("0.5"));
    let encode = dukcut_engine::EncodeOptions {
        crf: Some(0),
        ..options()
    };
    let cache = dir.join("cache");
    let render = |timeline: &Timeline,
                  name: &str,
                  frames: Option<std::ops::Range<i64>>,
                  cache: Option<&Path>| {
        let options = RenderOptions {
            encode: encode.clone(),
            frames: frames.clone(),
            cache: cache.map(Path::to_path_buf),
            ..Default::default()
        };
        let output = dir.join(name);
        let stats = dukcut_engine::render(timeline, &output, &options).unwrap();
        let count = frames.map_or(timeline.frames, |range| range.end - range.start);
        (stats, decoded(&output, count))
    };
    let (first, full) = render(&timeline, "full.mp4", None, Some(&cache));
    assert_eq!(first.cached, 0);
    let (again, same) = render(&timeline, "again.mp4", None, Some(&cache));
    assert_eq!(again.cached, timeline.frames, "all from the cache");
    assert!(same == full);
    for range in [3..17, 19..23, 37..52] {
        let (_, part) = render(&timeline, "part.mp4", Some(range.clone()), None);
        assert!(
            part[..] == full[range.start as usize..range.end as usize],
            "range {range:?}"
        );
    }
    // Another shutter is other pictures.
    let other = load_at_fps(&dir, "30", assets, &tracks("1"));
    let (stats, _) = render(&other, "other.mp4", None, Some(&cache));
    assert_eq!(stats.cached, 0, "another shutter has pieces of its own");
    // A clip that could be copied is not, while its footage is blurred.
    let flat = |fields: &str| {
        load_at_fps(
            &dir,
            "30",
            assets,
            &video(&format!(
                r#"{{"id": "f", "asset": "flat", "start": 0, "duration": 3{fields}}}"#
            )),
        )
    };
    let options = RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let output = dir.join("flat.mp4.out.mp4");
    let copied = |timeline: &Timeline| {
        dukcut_engine::render(timeline, &output, &options)
            .unwrap()
            .copied
    };
    assert_eq!(copied(&flat("")), 90);
    assert_eq!(copied(&flat(r#", "motion_blur": {}"#)), 0);
    assert_eq!(copied(&flat(r#", "motion_blur": {"footage": false}"#)), 90);
}
