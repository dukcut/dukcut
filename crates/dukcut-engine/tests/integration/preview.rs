//! Previews: the same render at a fraction of its size.

use std::path::Path;

use crate::common::{RATE, has_font, options, workspace};
use dukcut_core::FrameRate;
use dukcut_engine::RenderOptions;
use dukcut_media::{VideoReader, Writer};

const WIDTH: u32 = 256;
const HEIGHT: u32 = 144;

/// 256×144 footage, 6 frames at 30 fps with a tone: a ramp across with
/// stripes one pixel wide over its lower half, detail that a preview
/// drawn straight from full-size pictures would alias.
fn footage(path: &Path) {
    let mut writer = Writer::create(
        path,
        WIDTH,
        HEIGHT,
        FrameRate::new(30, 1),
        Some(RATE),
        &options(),
    )
    .unwrap();
    for _ in 0..6 {
        writer
            .write_video(|[y, u, v], strides| {
                for row in 0..HEIGHT as usize {
                    for x in 0..WIDTH as usize {
                        let ramp = 40 + x * 150 / WIDTH as usize;
                        let stripe = if row >= 72 && x % 2 == 0 { 50 } else { 0 };
                        y[row * strides[0] + x] = (ramp + stripe) as u8;
                    }
                }
                u.fill(110);
                v.fill(140);
                Ok(())
            })
            .unwrap();
        let tone: Vec<f32> = (0..RATE / 30)
            .flat_map(|i| [0.3 * (i as f32 * 0.05).sin(); 2])
            .collect();
        writer.write_audio(&tone).unwrap();
    }
    writer.finish().unwrap();
}

/// The luma plane of frame `frame` of the video at `path`, row by row.
fn luma(path: &Path, frame: u32) -> (u32, u32, Vec<Vec<i32>>) {
    let mut reader = VideoReader::open(path).unwrap();
    let picture = reader
        .frame_at(dukcut_core::Time::from_secs_f64(
            (frame as f64 + 0.5) / 30.0,
        ))
        .unwrap();
    let (width, height) = (picture.width(), picture.height());
    let (data, stride) = (picture.data(0), picture.stride(0));
    let rows = (0..height as usize)
        .map(|y| {
            (0..width as usize)
                .map(|x| data[y * stride + x] as i32)
                .collect()
        })
        .collect();
    (width, height, rows)
}

/// The rows where each line of white text starts and ends, in columns
/// `columns` of `rows` above row `below`.
fn lines(rows: &[Vec<i32>], below: usize, columns: std::ops::Range<usize>) -> Vec<(usize, usize)> {
    let inked: Vec<bool> = rows[..below]
        .iter()
        .map(|row| row[columns.clone()].iter().any(|&luma| luma > 60))
        .collect();
    let mut found = Vec::new();
    let mut start = None;
    for (y, &ink) in inked.iter().chain([&false]).enumerate() {
        match (ink, start) {
            (true, None) => start = Some(y),
            (false, Some(first)) => {
                found.push((first, y));
                start = None;
            }
            _ => {}
        }
    }
    found
}

#[test]
fn a_preview_is_the_render_at_half_size_with_its_own_pieces_and_the_same_sound() {
    if !has_font() {
        return;
    }
    let dir = workspace("preview");
    footage(&dir.join("a.mp4"));
    let path = dir.join("project.json");
    // Footage on the left, a gradient on the right, two lines of text on
    // black at the top.
    std::fs::write(
        &path,
        r##"{"version": 1, "output": {"width": 256, "height": 144, "fps": 30, "background": "#000000"},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [
              {"id": "v", "kind": "video", "clips": [
                {"id": "a", "asset": "a", "start": 0, "duration": 0.2,
                 "scale": 0.5, "position": [-0.5, 0.5]}]},
              {"id": "s", "kind": "video", "clips": [
                {"id": "g", "start": 0, "duration": 0.2, "position": [0.5, 0.5],
                 "shape": {"size": [0.5, 0.5], "gradient": {"angle": 90, "stops": ["#203040", "#e0c080"]}}}]},
              {"id": "t", "kind": "video", "clips": [
                {"id": "title", "start": 0, "duration": 0.2, "position": [0, -0.6],
                 "text": {"content": "wrapped words here", "size": 0.14, "max_width": 0.5}}]}]}"##,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();
    let cache = dir.join("cache");
    let full = RenderOptions {
        encode: options(),
        cache: Some(cache.clone()),
        ..Default::default()
    };
    let half = RenderOptions {
        scale: 0.5,
        ..full.clone()
    };
    let rendered = dukcut_engine::render(&timeline, &dir.join("full.mp4"), &full).unwrap();
    let previewed = dukcut_engine::render(&timeline, &dir.join("half.mp4"), &half).unwrap();
    assert_eq!(previewed.frames, rendered.frames);
    assert_eq!(previewed.cached, 0, "a preview's pieces are its own");
    let sounds = |cache: &Path| {
        std::fs::read_dir(cache)
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().path().extension() == Some("m4a".as_ref()))
            .count()
    };
    assert_eq!(
        sounds(&cache),
        1,
        "the preview's sound is the full render's"
    );
    // The full render's pieces are all still there.
    let again = dukcut_engine::render(&timeline, &dir.join("again.mp4"), &full).unwrap();
    assert_eq!(again.cached, again.frames);

    let (_, _, big) = luma(&dir.join("full.mp4"), 3);
    let (width, height, small) = luma(&dir.join("half.mp4"), 3);
    assert_eq!((width, height), (128, 72));
    let probe = |name: &str| dukcut_media::probe(dir.join(name)).unwrap().duration;
    assert_eq!(probe("half.mp4"), probe("full.mp4"));

    // The same picture as the full render shrunk by averaging 2×2 pixels:
    // the footage too, read at half size (drawn from its full-size
    // pictures, it is off by 0.4 on average), and but for the letters'
    // edges, drawn at the size they are shown.
    let error = |rows: std::ops::Range<usize>, columns: std::ops::Range<usize>| {
        let mut sum = 0;
        for y in rows.clone() {
            for x in columns.clone() {
                let block: i32 = (0..4).map(|i| big[2 * y + i / 2][2 * x + i % 2]).sum();
                sum += ((block + 2) / 4 - small[y][x]).abs();
            }
        }
        sum as f64 / (rows.len() * columns.len()) as f64
    };
    for (what, found, most) in [
        ("footage", error(36..72, 0..64), 0.2),
        ("gradient", error(36..72, 64..128), 0.5),
        ("text", error(0..36, 0..128), 8.0),
    ] {
        assert!(
            found < most,
            "{what}: mean error {found:.2} against the full render shrunk"
        );
    }

    // The text breaks into the same lines, at half the height.
    let full_lines = lines(&big, 72, 0..256);
    let half_lines = lines(&small, 36, 0..128);
    assert_eq!(full_lines.len(), 2, "{full_lines:?}");
    assert_eq!(half_lines.len(), full_lines.len(), "{half_lines:?}");
    for (big, small) in full_lines.iter().zip(&half_lines) {
        assert!(
            (big.0 as i32 - 2 * small.0 as i32).abs() <= 2
                && (big.1 as i32 - 2 * small.1 as i32).abs() <= 2,
            "lines at {full_lines:?} and, at half size, {half_lines:?}"
        );
    }
}
