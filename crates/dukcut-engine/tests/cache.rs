//! The piece cache: a second render reuses what did not change.

mod common;

use common::{make_clip, options, workspace};
use dukcut_core::FrameRate;
use dukcut_core::edit::{Op, apply};
use dukcut_engine::RenderOptions;
use dukcut_media::VideoReader;

fn luma(reader: &mut VideoReader, frame: i64) -> i32 {
    let picture = reader
        .frame_at(FrameRate::new(30, 1).frame_time(frame))
        .unwrap();
    picture.data(0)[90 * picture.stride(0) + 160] as i32
}

#[test]
fn a_second_render_only_encodes_what_changed() {
    let dir = workspace("cache");
    make_clip(
        &dir.join("a.mp4"),
        30,
        300,
        &options(),
        |n| (20 + n / 2) as u8,
        |_| 0.5,
    );
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [
                {"id": "one", "asset": "a", "start": 0, "in": 0, "duration": 4},
                {"id": "two", "asset": "a", "start": 4, "in": 5, "duration": 5}]}]}"#,
    )
    .unwrap();
    let output = dir.join("out.mp4");
    // Encode everything so the numbers below do not depend on stream copy.
    let cached = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |options: &RenderOptions| {
        dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, options).unwrap()
    };

    let first = render(&cached);
    assert_eq!((first.frames, first.cached), (270, 0));
    let second = render(&cached);
    assert_eq!(
        (second.frames, second.cached),
        (270, 270),
        "nothing changed, nothing is encoded"
    );

    // Shorten the first clip: the second one only moves earlier.
    let mut project = dukcut_engine::read(&path).unwrap();
    let op: Op =
        serde_json::from_str(r#"{"op": "trim", "clip": "one", "tail": 0.5, "ripple": true}"#)
            .unwrap();
    apply(&mut project, &op).unwrap();
    std::fs::write(&path, project.to_json()).unwrap();
    let third = render(&cached);
    assert_eq!(third.frames, 255);
    assert_eq!(
        third.frames - third.cached,
        45,
        "only the shortened last piece of the first clip is encoded again"
    );
    // Clip two now starts at frame 105 and still shows source frame 150 there.
    let mut reader = VideoReader::open(&output).unwrap();
    for (frame, source) in [(0, 0), (104, 104), (105, 150), (254, 299)] {
        let found = luma(&mut reader, frame);
        assert!(
            (found - (20 + source / 2)).abs() <= 1,
            "frame {frame}: luma {found}, expected source frame {source}"
        );
    }

    // Different encoder settings are different pieces.
    let other = RenderOptions {
        encode: dukcut_engine::EncodeOptions {
            crf: Some(20),
            ..options()
        },
        ..cached.clone()
    };
    assert_eq!(render(&other).cached, 0);
    // A source that changed on disk is noticed.
    make_clip(
        &dir.join("a.mp4"),
        30,
        300,
        &options(),
        |n| (60 + n / 2) as u8,
        |_| 0.5,
    );
    assert_eq!(render(&cached).cached, 0);

    // A limit of zero empties the cache after the render.
    render(&RenderOptions {
        cache_limit: 0,
        ..cached.clone()
    });
    assert_eq!(std::fs::read_dir(dir.join("cache")).unwrap().count(), 0);
    // Without a cache, nothing is left behind next to the output.
    render(&RenderOptions {
        cache: None,
        ..cached
    });
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy().contains(".parts"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}
