//! Reads pixels back from rendered frames and files.

use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::stills;
use dukcut_media::VideoReader;

/// The R'G'B' at `(x, y)` of output frame `frame`.
pub fn colour_at(timeline: &Timeline, frame: i64, x: u32, y: u32) -> [i32; 3] {
    stills::frame(timeline, frame, None)
        .unwrap()
        .pixel(x, y)
        .map(i32::from)
}

/// The R'G'B' at the middle of output frame `frame`.
pub fn colour(timeline: &Timeline, frame: i64) -> [i32; 3] {
    colour_at(timeline, frame, 160, 90)
}

/// Each channel of `found` is within 4 of `expected`.
#[track_caller]
pub fn assert_near(found: [i32; 3], expected: [i32; 3], what: &str) {
    assert!(
        found.iter().zip(expected).all(|(f, e)| (f - e).abs() <= 4),
        "{what}: {found:?}, expected {expected:?}"
    );
}

/// The luma at the middle of output frame `frame` of a 30 fps file.
pub fn middle_luma(reader: &mut VideoReader, frame: i64) -> i32 {
    let picture = reader
        .frame_at(FrameRate::new(30, 1).frame_time(frame))
        .unwrap();
    picture.data(0)[90 * picture.stride(0) + 160] as i32
}

/// How sharp the picture in `columns` × `rows` of `image` is drawn, beside
/// the same picture `shift` pixels to its right: how many pixels of each
/// are partly covered (green a tenth to nine tenths of the way from black
/// to white), which an edge drawn sharp has about one of per pixel of its
/// length and an enlarged one as many more as it is wider, and how far
/// the green of the two pictures is apart on average.
pub fn beside(
    image: &dukcut_engine::image::Image,
    columns: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
    shift: u32,
) -> (usize, usize, f64) {
    let green = |x: u32, y: u32| image.pixel(x, y)[1] as i32;
    let (mut partial, mut other, mut apart, mut count) = (0, 0, 0, 0);
    for y in rows {
        for x in columns.clone() {
            let (a, b) = (green(x, y), green(x + shift, y));
            partial += usize::from((26..230).contains(&a));
            other += usize::from((26..230).contains(&b));
            apart += (a - b).abs();
            count += 1;
        }
    }
    (partial, other, apart as f64 / count as f64)
}
