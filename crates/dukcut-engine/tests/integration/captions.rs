//! Captions whose words follow the voice: the word being said, the words
//! said and still to come, entrances, rich text, and how they are cached.

use crate::common;

use std::ops::Range;
use std::path::Path;

use common::{has_font, options, workspace};
use dukcut_core::edit::{Op, apply};
use dukcut_engine::check::{CheckOptions, check};
use dukcut_engine::{RenderOptions, stills};

/// Three words, said at 0.2–0.6, 0.6–1.0 and 1.4–1.8 s of a clip that
/// starts at 0.5 s: frames 7–10, 11–14 and 19–22 at 10 fps.
const WORDS: &str = r#"[{"text": "AAA", "start": 0.2, "end": 0.6},
                         {"text": "BBB", "start": 0.6, "end": 1.0},
                         {"text": "CCC", "start": 1.4, "end": 1.8}]"#;

fn timeline(dir: &Path, text: &str, duration: f64) -> dukcut_core::Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10, "background": "#000000"}},
            "tracks": [{{"id": "subs", "kind": "video", "clips": [
                {{"id": "c", "start": 0.5, "duration": {duration}, "text": {text}}}]}}]}}"##
    );
    std::fs::write(dir.join("project.json"), json).unwrap();
    dukcut_engine::load(&dir.join("project.json")).unwrap()
}

type Pixel = [u8; 3];

fn yellow([r, g, b]: Pixel) -> bool {
    r > 200 && g > 150 && b < 90
}

fn white([r, g, b]: Pixel) -> bool {
    r > 200 && g > 200 && b > 200
}

fn blue([r, g, b]: Pixel) -> bool {
    b > 200 && r < 60 && g < 60
}

fn lit(pixel: Pixel) -> bool {
    pixel.iter().any(|&channel| channel > 40)
}

/// Pixels of frame `frame` that `wanted` picks, by column range.
struct Frame(dukcut_engine::image::Image);

impl Frame {
    fn at(timeline: &dukcut_core::Timeline, frame: i64) -> Frame {
        Frame(stills::frame(timeline, frame, None).unwrap())
    }

    fn count(&self, columns: Range<u32>, wanted: fn(Pixel) -> bool) -> usize {
        columns
            .flat_map(|x| (0..180).map(move |y| (x, y)))
            .filter(|&(x, y)| wanted(self.0.pixel(x, y)))
            .count()
    }

    /// Runs of columns holding something `wanted` picks.
    fn clusters(&self, wanted: fn(Pixel) -> bool) -> Vec<Range<u32>> {
        let mut out: Vec<Range<u32>> = Vec::new();
        for x in 0..320 {
            if self.count(x..x + 1, wanted) == 0 {
                continue;
            }
            match out.last_mut() {
                // Letters of a word are closer than words are.
                Some(last) if x < last.end + 12 => last.end = x + 1,
                _ => out.push(x..x + 1),
            }
        }
        out
    }
}

/// The columns of each word, from a frame after all are said.
fn words(timeline: &dukcut_core::Timeline) -> Vec<Range<u32>> {
    let words = Frame::at(timeline, 40).clusters(white);
    assert_eq!(words.len(), 3, "three words: {words:?}");
    words
}

#[test]
fn the_word_being_said_is_drawn_in_its_color() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-karaoke");
    let timeline = timeline(
        &dir,
        &format!(r#"{{"size": 0.2, "words": {WORDS}, "karaoke": {{}}}}"#),
        4.0,
    );
    let words = words(&timeline);
    // Before, between and after the words nothing is yellow.
    for frame in [5, 6, 15, 18, 23, 40] {
        assert_eq!(
            Frame::at(&timeline, frame).count(0..320, yellow),
            0,
            "frame {frame}"
        );
    }
    // While each word is said, it alone is yellow; the others stay white.
    for (word, frames) in [(0, 7..11), (1, 11..15), (2, 19..23)] {
        for frame in frames {
            let picture = Frame::at(&timeline, frame);
            let inside = picture.count(words[word].clone(), yellow);
            assert!(inside > 100, "word {word} at frame {frame}: {inside}");
            assert_eq!(picture.count(0..320, yellow), inside, "frame {frame}");
            for other in (0..3).filter(|&other| other != word) {
                assert!(picture.count(words[other].clone(), white) > 100);
            }
        }
    }
    // The words do not move: the same columns hold ink on every frame
    // (give or take the edge column a colored word's chroma reaches).
    let still = Frame::at(&timeline, 40).clusters(lit);
    for frame in [5, 8, 12, 16, 20] {
        let found = Frame::at(&timeline, frame).clusters(lit);
        assert_eq!(found.len(), still.len(), "frame {frame}");
        for (a, b) in found.iter().zip(&still) {
            assert!(
                a.start.abs_diff(b.start) <= 1 && a.end.abs_diff(b.end) <= 1,
                "frame {frame}: {found:?} vs {still:?}"
            );
        }
    }
}

#[test]
fn a_growing_word_keeps_clear_of_its_neighbours() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-grow");
    let timeline = timeline(
        &dir,
        &format!(r#"{{"size": 0.2, "words": {WORDS}, "karaoke": {{"active_scale": 1.4}}}}"#),
        4.0,
    );
    let words = words(&timeline);
    // While the middle word is said, at 1.4 times its size, the yellow
    // keeps about the gap the words have at rest from those on both sides.
    let picture = Frame::at(&timeline, 12);
    let columns = |wanted: fn(Pixel) -> bool| -> Vec<u32> {
        (0..320)
            .filter(|&x| picture.count(x..x + 1, wanted) > 0)
            .collect()
    };
    let yellow = columns(yellow);
    let (from, to) = (yellow[0], *yellow.last().unwrap());
    assert!(from < words[1].start && words[1].end < to, "it grows");
    // (Laid out without room it comes within 3 pixels of the first.)
    assert!(
        words[0].end + 8 <= from && to + 8 <= words[2].start,
        "{words:?}: grown to {from}..{to}"
    );
    // Its neighbours stay where they are while it does.
    let (rest, now) = (
        Frame::at(&timeline, 40).clusters(lit),
        picture.clusters(lit),
    );
    assert_eq!((&rest[0], &rest[2]), (&now[0], &now[2]));
}

#[test]
fn hidden_words_build_the_line_up_and_a_box_follows_the_word() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-build");
    let timeline = timeline(
        &dir,
        &format!(
            r##"{{"size": 0.2, "words": {WORDS},
                "karaoke": {{"unspoken_opacity": 0, "active_color": "#ffffff", "active_background": "#0000ff"}}}}"##
        ),
        4.0,
    );
    let words = words(&timeline);
    // Before the first word nothing at all is drawn.
    let before = Frame::at(&timeline, 6);
    assert_eq!(before.count(0..320, lit), 0);
    // Then the words appear one by one, each in its own place, and the
    // box is behind the word being said only.
    for (frame, shown, boxed) in [
        (8, 1, Some(0)),
        (12, 2, Some(1)),
        (16, 2, None),
        (20, 3, Some(2)),
        (30, 3, None),
    ] {
        let picture = Frame::at(&timeline, frame);
        for (word, columns) in words.iter().enumerate() {
            let ink = picture.count(columns.clone(), white);
            match word < shown {
                true => assert!(ink > 100, "frame {frame} word {word}: {ink}"),
                false => assert_eq!(
                    picture.count(columns.clone(), lit),
                    0,
                    "frame {frame} word {word}"
                ),
            }
        }
        let boxes = picture.clusters(blue);
        match boxed {
            Some(word) => {
                assert_eq!(boxes.len(), 1, "frame {frame}: {boxes:?}");
                // Around the word, a little wider.
                let (box_, word) = (&boxes[0], &words[word]);
                assert!(
                    box_.start < word.start
                        && word.end < box_.end
                        && box_.end - box_.start < (word.end - word.start) * 2,
                    "frame {frame}: box {box_:?} for word {word:?}"
                );
            }
            None => assert!(boxes.is_empty(), "frame {frame}: {boxes:?}"),
        }
    }
}

#[test]
fn words_come_in_over_their_entrance_and_then_stay() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-entrance");
    // Three frames of fade for each word.
    let fading = timeline(
        &dir,
        &format!(
            r##"{{"size": 0.2, "words": {WORDS}, "karaoke": {{"entrance": "fade", "entrance_duration": 0.3, "active_color": "#ffffff"}}}}"##
        ),
        4.0,
    );
    let words = words(&fading);
    assert_eq!(words.len(), 3);
    let brightness = |timeline: &dukcut_core::Timeline, frame: i64, columns: Range<u32>| {
        let picture = stills::frame(timeline, frame, None).unwrap();
        columns
            .flat_map(|x| (0..180).map(move |y| (x, y)))
            .map(|(x, y)| picture.pixel(x, y)[0] as u64)
            .sum::<u64>()
    };
    let rising: Vec<u64> = (6..12)
        .map(|frame| brightness(&fading, frame, words[0].clone()))
        .collect();
    assert_eq!(rising[0], 0, "hidden before it is said: {rising:?}");
    assert!(
        rising[1] < rising[2] && rising[2] < rising[3] && rising[3] < rising[4],
        "fading in: {rising:?}"
    );
    assert_eq!(rising[4], rising[5], "then steady: {rising:?}");

    // A pop grows the word from small to its size.
    let dir = workspace("captions-pop");
    let popping = timeline(
        &dir,
        &format!(
            r##"{{"size": 0.2, "words": {WORDS}, "karaoke": {{"entrance": "pop", "entrance_duration": 0.3, "active_color": "#ffffff"}}}}"##
        ),
        4.0,
    );
    let wide = |frame| {
        let picture = Frame::at(&popping, frame);
        let lit_columns = picture.clusters(lit);
        lit_columns.first().map_or(0, |run| run.end - run.start)
    };
    assert_eq!(wide(6), 0);
    assert!(wide(7) < wide(10), "{} then {}", wide(7), wide(10));
    let settled = Frame::at(&popping, 40).clusters(lit);
    assert_eq!(wide(10), settled[0].end - settled[0].start);
}

#[test]
fn words_without_times_style_parts_of_the_text() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-rich");
    // Words without times style parts of the text, all the time.
    let rich = timeline(
        &dir,
        r##"{"content": "AAA BBB CCC", "size": 0.2,
            "words": [{"text": "BBB", "color": "#ffd400", "background": "#0000ff"}]}"##,
        4.0,
    );
    let words = Frame::at(&rich, 10).clusters(|pixel| white(pixel) || yellow(pixel));
    assert_eq!(words.len(), 3, "{words:?}");
    // Yellow letters on a blue box: their color shares its chroma with
    // the box at the edges, so only call them warm.
    let warm = |[r, _, b]: Pixel| r > 150 && r as i32 > b as i32 + 60;
    for frame in [5, 10, 30] {
        let picture = Frame::at(&rich, frame);
        assert!(picture.count(words[1].clone(), warm) > 100);
        assert!(picture.count(words[1].clone(), blue) > 100);
        // The box reaches a little past the letters, not to the others.
        let around = words[1].start - 10..words[1].end + 10;
        assert!(around.end < words[2].start && words[0].end < around.start);
        assert_eq!(
            picture.count(0..320, warm),
            picture.count(around.clone(), warm)
        );
        assert_eq!(picture.count(0..320, blue), picture.count(around, blue));
    }
}

#[test]
fn caption_pieces_are_reused_wherever_their_words_did_not_change() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-cache");
    let path = dir.join("project.json");
    // Six seconds, in pieces of two from 0.5: the words are all in the
    // first; the next two show them all said.
    timeline(
        &dir,
        &format!(r#"{{"size": 0.2, "words": {WORDS}, "karaoke": {{"entrance": "pop"}}}}"#),
        6.0,
    );
    let output = dir.join("out.mp4");
    let cached = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render =
        || dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, &cached).unwrap();
    let first = render();
    assert_eq!(first.frames, 65);
    let second = render();
    assert_eq!(
        second.cached, second.frames,
        "nothing changed, nothing is encoded"
    );

    // A word said later changes only the piece it is in.
    let mut project = dukcut_engine::read(&path).unwrap();
    let op: Op = serde_json::from_str(
        r#"{"op": "set", "clip": "c", "fields": {"text": {"size": 0.2, "karaoke": {"entrance": "pop"},
            "words": [{"text": "AAA", "start": 0.2, "end": 0.6}, {"text": "BBB", "start": 0.6, "end": 1.0},
                      {"text": "CCC", "start": 1.5, "end": 1.8}]}}}"#,
    )
    .unwrap();
    apply(&mut project, &op).unwrap();
    std::fs::write(&path, project.to_json()).unwrap();
    let third = render();
    assert_eq!(
        third.frames - third.cached,
        20,
        "only the first piece, where the words are, is encoded again"
    );
    // The diff of the two versions points at the frames of that word.
    let before = dukcut_core::Project::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut after = before.clone();
    let op: Op = serde_json::from_str(
        r#"{"op": "set", "clip": "c", "fields": {"text": {"size": 0.2, "karaoke": {"entrance": "pop"},
            "words": [{"text": "AAA", "start": 0.2, "end": 0.6}, {"text": "BBB", "start": 0.6, "end": 1.0},
                      {"text": "CCC", "start": 1.6, "end": 1.8}]}}}"#,
    )
    .unwrap();
    apply(&mut after, &op).unwrap();
    let resolve = |project: &dukcut_core::Project| dukcut_engine::resolve(project, &path).unwrap();
    // CCC used to start at frame 5 + 15, popping in over two frames; now 5 + 16.
    assert_eq!(
        dukcut_core::diff::changed_frames(&resolve(&before), &resolve(&after)),
        [20..23]
    );
}

#[test]
fn the_edge_check_leaves_room_for_a_growing_word() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-check");
    let quick = CheckOptions {
        pictures: false,
        audio: false,
        frames: None,
        ..Default::default()
    };
    // One word, so no wrapping makes room: it grows past the edges.
    let codes = |karaoke: &str| {
        let timeline = timeline(
            &dir,
            &format!(
                r#"{{"size": 0.2, "max_width": 0.8, "words": [{{"text": "WWWWWW", "start": 0.2, "end": 0.6}}], "karaoke": {karaoke}}}"#
            ),
            4.0,
        );
        check(&timeline, &quick)
            .unwrap()
            .iter()
            .map(|finding| finding.code)
            .filter(|code| code.starts_with("text"))
            .collect::<Vec<_>>()
    };
    assert_eq!(codes("{}"), Vec::<&str>::new());
    // The same word, doubling in size when said, reaches past the edge.
    assert_eq!(codes(r#"{"active_scale": 2}"#), ["text_clipped"]);
}

#[test]
fn a_right_to_left_caption_reads_from_the_right_and_names_its_fonts() {
    if !has_font() {
        return;
    }
    let dir = workspace("captions-rtl");
    let hebrew = WORDS
        .replace("AAA", "אבג")
        .replace("BBB", "דהו")
        .replace("CCC", "זחט");
    let timeline = timeline(
        &dir,
        &format!(r#"{{"size": 0.2, "words": {hebrew}, "karaoke": {{}}}}"#),
        4.0,
    );
    // The first word said is the rightmost, the last the leftmost.
    let words = words(&timeline);
    for (word, frame) in [(2, 8), (1, 12), (0, 20)] {
        let picture = Frame::at(&timeline, frame);
        let inside = picture.count(words[word].clone(), yellow);
        assert!(inside > 100, "word {word} at frame {frame}: {inside}");
        assert_eq!(picture.count(0..320, yellow), inside, "frame {frame}");
    }

    // A character the font lacks is drawn from another font, or shows as a
    // box: `check` says which.
    use dukcut_core::project::CheckRule;
    let codes = |content: &str| -> Vec<(&'static str, String)> {
        let timeline = self::timeline(&dir, &format!(r#"{{"content": "{content}"}}"#), 4.0);
        let options = CheckOptions {
            pictures: false,
            audio: false,
            only: Some(vec![CheckRule::FontFallback, CheckRule::MissingGlyph]),
            ..Default::default()
        };
        check(&timeline, &options)
            .unwrap()
            .into_iter()
            .map(|finding| (finding.code, finding.message))
            .collect()
    };
    assert!(codes("Hello שלום").is_empty());
    let found = codes("Hi \u{10FFFD}");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "missing_glyph");
    assert!(found[0].1.contains("U+10FFFD"), "{}", found[0].1);
    // CI has DejaVu alone: there 漢 is missing; with a CJK font it is a
    // fallback that names the font.
    let found = codes("Hi 漢");
    assert_eq!(found.len(), 1, "{found:?}");
    match found[0].0 {
        "font_fallback" => assert!(found[0].1.contains("\"漢\" with "), "{}", found[0].1),
        code => assert_eq!(code, "missing_glyph"),
    }
}
