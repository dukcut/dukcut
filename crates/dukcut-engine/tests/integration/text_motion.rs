//! Text that comes in and goes out by letter, word or line (`animate`):
//! units arrive in turn and in the order asked, move from their own
//! places, and once in place the frame is the same text without it.

use crate::common;

use std::path::{Path, PathBuf};

use common::{has_font, workspace};
use dukcut_core::Timeline;
use dukcut_engine::image::Image;
use dukcut_engine::stills;

/// A 96×54 project at 10 fps on grey with one text clip of `seconds`,
/// the inside of its `text` object, loaded.
fn timeline(dir: &Path, name: &str, seconds: f64, text: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 96, "height": 54, "fps": 10, "background": "#808080"}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [{{"id": "t", "start": 0, "duration": {seconds},
                "text": {{"size": 0.25, "outline": 0.08, {text}}}}}]}}]}}"##
    );
    let path: PathBuf = dir.join(format!("{name}.json"));
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

fn frame(timeline: &Timeline, at: i64) -> Image {
    stills::frame(timeline, at, None).unwrap()
}

/// Whether the pixel at `(x, y)` is not the grey background.
fn inked(image: &Image, x: u32, y: u32) -> bool {
    image
        .pixel(x, y)
        .iter()
        .any(|&c| (c as i32 - 128).abs() > 24)
}

/// The columns with ink.
fn columns(image: &Image) -> Vec<u32> {
    (0..image.width)
        .filter(|&x| (0..image.height).any(|y| inked(image, x, y)))
        .collect()
}

/// The rows with ink.
fn rows(image: &Image) -> Vec<u32> {
    (0..image.height)
        .filter(|&y| (0..image.width).any(|x| inked(image, x, y)))
        .collect()
}

/// The middle of the ink across, as a fraction of the width.
fn middle(image: &Image) -> f64 {
    let shown = columns(image);
    shown.iter().sum::<u32>() as f64 / shown.len() as f64 / image.width as f64
}

#[test]
fn a_typewriter_shows_its_letters_in_turn_and_leaves_as_it_came() {
    if !has_font() {
        return;
    }
    let dir = workspace("text-motion-typewriter");
    // Five letters over a second: one every quarter, the last at 1 s.
    let typed = timeline(
        &dir,
        "typed",
        3.0,
        r#""content": "ABCDE", "animate": {"in": "typewriter", "out": "typewriter"}"#,
    );
    let plain = timeline(&dir, "plain", 3.0, r#""content": "ABCDE""#);
    let frames: Vec<Image> = (0..30).map(|at| frame(&typed, at)).collect();
    let ink: Vec<usize> = frames.iter().map(|image| columns(image).len()).collect();
    // A new letter at 0.25 s, 0.5 s, 0.75 s and 1 s, at once; the same
    // picture between.
    for at in 1..=10 {
        let grows = [3, 5, 8, 10].contains(&at);
        assert_eq!(ink[at] > ink[at - 1], grows, "frame {at}: {ink:?}");
        assert_eq!(frames[at] == frames[at - 1], !grows, "frame {at}");
    }
    assert!(ink[0] > 0);
    // In place: the text without animation, pixel for pixel.
    for at in [10, 15, 19] {
        assert!(frames[at] == frame(&plain, at as i64), "frame {at}");
    }
    // The exit is the entrance played backward, to the last frame.
    for at in 0..10 {
        assert!(frames[29 - at] == frames[at], "frame {}", 29 - at);
    }
}

#[test]
fn units_come_in_the_order_asked_and_right_to_left_from_the_right() {
    if !has_font() {
        return;
    }
    let dir = workspace("text-motion-order");
    // Three words, each appearing at once: half a second apart.
    let first = |name: &str, content: &str, order: &str| {
        let animate = format!(
            r#""content": "{content}", "max_width": 1, "animate": {{"in": {{"by": "word", "duration": 1, "stagger": 1, "order": "{order}", "seed": 3}}}}"#
        );
        frame(&timeline(&dir, name, 2.0, &animate), 0)
    };
    let latin = "ab cd ef";
    let forward = middle(&first("forward", latin, "forward"));
    let backward = middle(&first("backward", latin, "backward"));
    let center = middle(&first("center", latin, "center"));
    assert!(forward < 0.4 && backward > 0.6, "{forward} {backward}");
    assert!((0.4..0.6).contains(&center), "{center}");
    // Hebrew reads right to left: its first word is on the right.
    let hebrew = middle(&first("hebrew", "אב גד הו", "forward"));
    assert!(hebrew > 0.6, "{hebrew}");
    // A random order is the same on every render.
    let random = first("random", latin, "random");
    assert!(random == first("again", latin, "random"));
    let one = columns(&first("one", "ab", "forward")).len();
    assert!(columns(&random).len() <= one + 2, "one word of three");
}

#[test]
fn a_rising_line_is_below_its_place_on_the_way_and_in_it_at_the_end() {
    if !has_font() {
        return;
    }
    let dir = workspace("text-motion-rise");
    // Up half its size over a second, steadily, opaque all along.
    let rising = timeline(
        &dir,
        "rising",
        2.0,
        r##""content": "Hi", "background": "#000000", "animate": {"in": {"preset": "rise", "by": "line", "stagger": 0, "duration": 1, "opacity": 1, "ease": "linear"}}"##,
    );
    let plain = timeline(
        &dir,
        "plain",
        2.0,
        r##""content": "Hi", "background": "#000000""##,
    );
    let at_rest = frame(&plain, 10);
    // The box is there from the start, where it is at rest; the letters
    // are white over it, lower by a quarter of their size (3.4 px) halfway.
    let white = |image: &Image| -> Vec<u32> {
        (0..image.height)
            .filter(|&y| (0..image.width).any(|x| image.pixel(x, y)[0] > 200))
            .collect()
    };
    let corner = (columns(&at_rest)[0] + 1, rows(&at_rest)[0] + 1);
    assert_eq!(
        frame(&rising, 0).pixel(corner.0, corner.1),
        at_rest.pixel(corner.0, corner.1)
    );
    let (moving, placed) = (white(&frame(&rising, 5)), white(&at_rest));
    let drop = moving[0] as i32 - placed[0] as i32;
    assert!((3..=4).contains(&drop), "{drop}");
    assert!(frame(&rising, 10) == at_rest);
}

#[test]
fn wave_moves_at_rest_and_returns_to_the_same_position_after_a_cycle() {
    if !has_font() {
        return;
    }
    let dir = workspace("text-wave");
    let t = timeline(
        &dir,
        "wave",
        2.,
        r#""content":"AB","animate":{"wave":{"by":"letter","period":1,"delay":0.1,"offset":[0,0.45],"rotation":8,"scale":0.12}}"#,
    );
    assert_ne!(rows(&frame(&t, 2)), rows(&frame(&t, 7)));
    assert_eq!(rows(&frame(&t, 2)), rows(&frame(&t, 12)));
}
