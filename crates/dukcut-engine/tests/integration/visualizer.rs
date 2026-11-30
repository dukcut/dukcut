//! `visualizer` clips: a level that follows a tone on and off with its
//! attack and release and hears only its own track, bars that put a tone
//! in its band, a waveform as tall as its sound with what was played in
//! its own color, the same pictures from a frame drawn alone, a whole
//! render, a `--range` render and any number of workers, and piece keys
//! that follow the sound shown and nothing else.

use crate::common;

use std::path::Path;

use common::media::{sine, wav};
use common::{options, workspace};
use dukcut_core::{FrameRate, Timeline};
use dukcut_engine::{RenderOptions, stills};
use dukcut_media::VideoReader;

/// A 64×36 project at 30 fps on black with the sounds `voice.wav` and
/// `music.wav` and `tracks`.
fn load(dir: &Path, name: &str, tracks: &str) -> Timeline {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30, "background": "#000000"}},
            "assets": {{"voice": {{"path": "voice.wav"}}, "music": {{"path": "music.wav"}}}},
            "tracks": [{tracks}]}}"##
    );
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, json).unwrap();
    dukcut_engine::load(&path).unwrap()
}

/// An audio track `id` playing `asset` from 0 for `seconds`, with `more`
/// fields on its clip.
fn sound(id: &str, asset: &str, seconds: f64, more: &str) -> String {
    format!(
        r#"{{"id": "{id}", "kind": "audio", "clips": [
               {{"id": "{id}_clip", "asset": "{asset}", "start": 0, "duration": {seconds}{more}}}]}}"#
    )
}

/// A video track `id` with a visualizer clip `fields` from 0 for `seconds`.
fn shown(id: &str, seconds: f64, fields: &str) -> String {
    placed(id, seconds, fields, "")
}

/// [`shown`], with `more` fields on the clip.
fn placed(id: &str, seconds: f64, fields: &str, more: &str) -> String {
    format!(
        r#"{{"id": "{id}", "kind": "video", "clips": [
               {{"id": "{id}_clip", "visualizer": {{{fields}}}, "start": 0, "duration": {seconds}{more}}}]}}"#
    )
}

/// How many rows of `column` are lit in a picture whose brightness at
/// `(x, y)` is `bright(x, y)`.
fn lit(column: u32, bright: impl Fn(u32, u32) -> u8) -> u32 {
    (0..36).filter(|&row| bright(column, row) > 128).count() as u32
}

/// How many rows of `column` of frame `frame`, drawn alone, are lit.
fn height(timeline: &Timeline, frame: i64, column: u32) -> u32 {
    heights(timeline, frame, &[column])[0]
}

/// How many rows of each of `columns` of frame `frame`, drawn alone, are
/// lit.
fn heights(timeline: &Timeline, frame: i64, columns: &[u32]) -> Vec<u32> {
    let image = stills::frame(timeline, frame, None).unwrap();
    columns
        .iter()
        .map(|&column| lit(column, |x, y| image.pixel(x, y)[0]))
        .collect()
}

#[test]
fn a_level_follows_its_own_track_with_attack_and_release() {
    let dir = workspace("visualizer_level");
    // A voice that speaks from 1 s to 2 s, over music that plays throughout.
    let on = |t: f64| (1.0..2.0).contains(&t) as u8 as f64;
    wav(
        &dir.join("voice.wav"),
        3.0,
        |t| on(t) * sine(1000.0, 0.5)(t),
        |t| on(t) * sine(1000.0, 0.5)(t),
    );
    wav(
        &dir.join("music.wav"),
        3.0,
        sine(200.0, 0.5),
        sine(200.0, 0.5),
    );
    // The voice's level on the left half, the mix's on the right.
    let level = r#""kind": "level", "layout": "bottom", "size": [0.5, 1]"#;
    let timeline = load(
        &dir,
        "level",
        &[
            sound("voice", "voice", 3.0, ""),
            sound("music", "music", 3.0, ""),
            placed(
                "voice_level",
                3.0,
                &format!(r#"{level}, "source": {{"track": "voice"}}"#),
                r#", "position": [-0.5, 0]"#,
            ),
            placed("mix_level", 3.0, level, r#", "position": [0.5, 0]"#),
        ]
        .join(","),
    );
    let voice = |frame: i64| height(&timeline, frame, 16);
    let mix = |frame: i64| height(&timeline, frame, 48);
    // Before the voice: nothing of it, while the mix hears the music. A
    // sine at half of full scale is 6 dB under it: 0.9 of the way up from
    // the floor at -60 dB.
    assert_eq!(voice(15), 0);
    assert!((31..=33).contains(&mix(15)), "{}", mix(15));
    // An attack of 0.03 s: nearly there 0.1 s in, there after.
    assert!(voice(33) >= 29, "{}", voice(33));
    assert!((31..=33).contains(&voice(45)), "{}", voice(45));
    // A release of 0.3 s: down by e every 0.3 s once it stops.
    let falling: Vec<u32> = [66, 75, 84].map(voice).to_vec();
    assert!((15..=21).contains(&falling[0]), "{falling:?}");
    assert!((4..=9).contains(&falling[1]), "{falling:?}");
    assert!(falling[2] <= 3, "{falling:?}");
    // Where its track plays nothing at all, check says so.
    let empty = load(
        &dir,
        "empty",
        &[
            sound("voice", "voice", 3.0, r#", "mute": true"#),
            shown("v", 3.0, r#""kind": "level", "source": {"track": "voice"}"#),
        ]
        .join(","),
    );
    let quick = dukcut_engine::check::CheckOptions {
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let found: Vec<(&str, f64, f64)> = dukcut_engine::check::check(&empty, &quick)
        .unwrap()
        .into_iter()
        .filter(|finding| finding.code == "silent_visualizer")
        .map(|finding| (finding.code, finding.start, finding.end))
        .collect();
    assert_eq!(found, [("silent_visualizer", 0.0, 3.0)]);
}

#[test]
fn bars_put_a_tone_in_its_band_and_a_waveform_is_as_tall_as_its_sound() {
    let dir = workspace("visualizer_bars");
    // 440 Hz for a second, then 4 kHz.
    let tone = |t: f64| match t < 1.0 {
        true => sine(440.0, 0.5)(t),
        false => sine(4000.0, 0.5)(t),
    };
    wav(&dir.join("voice.wav"), 2.0, tone, tone);
    // Rising from silence to full scale over 2 s.
    let ramp = |t: f64| t / 2.0 * sine(300.0, 1.0)(t);
    wav(&dir.join("music.wav"), 2.0, ramp, ramp);
    let timeline = load(
        &dir,
        "bars",
        &[
            sound("voice", "voice", 2.0, ""),
            shown(
                "v",
                2.0,
                r#""count": 16, "gap": 0, "size": [1, 1], "source": {"track": "voice"}"#,
            ),
        ]
        .join(","),
    );
    // 16 bands from 50 Hz to 12 kHz, each 1.41 times the last: 440 Hz is
    // in the 7th, 4 kHz in the 13th. Each bar is 4 pixels wide.
    let columns: Vec<u32> = (0..16).map(|bar| bar * 4 + 2).collect();
    let low = heights(&timeline, 15, &columns);
    let high = heights(&timeline, 45, &columns);
    let tallest = |bars: &[u32]| (0..16).max_by_key(|&bar| bars[bar]).unwrap();
    assert_eq!((tallest(&low), tallest(&high)), (6, 12), "{low:?} {high:?}");
    assert!(low[6] >= 28 && low[12] <= 4, "{low:?}");

    let waveform = load(
        &dir,
        "waveform",
        &[
            sound("music", "music", 2.0, ""),
            shown(
                "v",
                2.0,
                r##""kind": "waveform", "count": 16, "gap": 0, "size": [1, 1], "unplayed_opacity": 1,
                    "played_color": "#ff0000", "source": {"clip": "music_clip"}"##,
            ),
        ]
        .join(","),
    );
    // Bar n holds the eighth of a second up to (n + 1) / 8 s, where the
    // ramp reaches (n + 1) / 16 of full scale: that much of the height,
    // around the middle line.
    let image = stills::frame(&waveform, 30, None).unwrap();
    for bar in 0..16u32 {
        let found = lit(bar * 4 + 2, |x, y| {
            let [r, g, b] = image.pixel(x, y);
            r.max(g).max(b)
        });
        let expected = 36.0 * (bar + 1) as f64 / 16.0;
        assert!(
            (found as f64 - expected).abs() <= 2.0,
            "bar {bar}: {found} rows, expected {expected}"
        );
    }
    // A second in, the first 9 bars have started: those are red.
    let [r, g, b] = image.pixel(8 * 4 + 2, 18);
    assert!(r > 250 && g < 5 && b < 5, "{:?}", [r, g, b]);
    assert!(image.pixel(9 * 4 + 2, 18).iter().all(|&c| c > 250));
}

#[test]
fn every_way_of_rendering_draws_the_same_and_keys_follow_the_sound_shown() {
    let dir = workspace("visualizer_render");
    // A voice that grows louder, and music that plays no part.
    let voice = |t: f64| (0.1 + t / 4.0) * sine(700.0, 1.0)(t) * ((t * 3.0) as i64 % 2) as f64;
    wav(&dir.join("voice.wav"), 3.0, voice, voice);
    wav(
        &dir.join("music.wav"),
        3.0,
        sine(150.0, 0.8),
        sine(150.0, 0.8),
    );
    let project = |name: &str, gain: &str, color: &str| {
        load(
            &dir,
            name,
            &[
                sound("voice", "voice", 3.0, gain),
                sound("music", "music", 3.0, ""),
                shown(
                    "v",
                    2.0,
                    r#""kind": "bars", "count": 8, "gap": 0, "size": [1, 1], "release": 0.1, "source": {"track": "voice"}"#,
                ),
                format!(
                    r#"{{"id": "card", "kind": "video", "clips": [
                           {{"id": "c", "shape": {{"size": [1, 1], "color": "{color}"}}, "start": 2, "duration": 1}}]}}"#
                ),
            ]
            .join(","),
        )
    };
    let timeline = project("first", "", "#202020");
    // Each frame drawn alone measures only what it needs, before any
    // render has measured the whole.
    let sampled = || (0..60).step_by(4);
    let bars: Vec<u32> = (0..8).map(|bar| bar * 8 + 4).collect();
    let alone: Vec<Vec<u32>> = sampled()
        .map(|frame| heights(&timeline, frame, &bars))
        .collect();
    assert!(alone.iter().flatten().any(|&rows| rows > 10));
    let render = |name: &str, timeline: &Timeline, options: RenderOptions| {
        let output = dir.join(format!("{name}.mp4"));
        let stats = dukcut_engine::render(timeline, &output, &options).unwrap();
        (output, stats)
    };
    let plain = || RenderOptions {
        encode: options(),
        ..Default::default()
    };
    let decoded = |path: &Path,
                   frames: std::iter::StepBy<std::ops::Range<i64>>,
                   offset: i64|
     -> Vec<Vec<u32>> {
        let mut reader = VideoReader::open(path).unwrap();
        frames
            .map(|frame| {
                let picture = reader
                    .frame_at(FrameRate::new(30, 1).frame_time(frame - offset))
                    .unwrap();
                let (data, stride) = (picture.data(0), picture.stride(0));
                (0..8)
                    .map(|bar| lit(bar * 8 + 4, |x, y| data[y as usize * stride + x as usize]))
                    .collect()
            })
            .collect()
    };
    // Encoded, an edge pixel may land on either side of the threshold.
    let close = |a: &[Vec<u32>], b: &[Vec<u32>]| {
        a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .all(|(a, b)| a.abs_diff(*b) <= 1)
    };
    let cached = || RenderOptions {
        cache: Some(dir.join("cache")),
        ..plain()
    };
    let (whole, _) = render(
        "whole",
        &timeline,
        RenderOptions {
            workers: Some(1),
            ..cached()
        },
    );
    assert!(close(&decoded(&whole, sampled(), 0), &alone));
    // Drawn alone again, now from what the render measured all at once.
    let again: Vec<Vec<u32>> = sampled()
        .map(|frame| heights(&timeline, frame, &bars))
        .collect();
    assert_eq!(again, alone);
    let (four, _) = render(
        "four",
        &timeline,
        RenderOptions {
            workers: Some(4),
            ..plain()
        },
    );
    let bytes = |path: &Path| std::fs::read(path).unwrap();
    assert_eq!(bytes(&four), bytes(&whole));
    let (part, _) = render(
        "part",
        &timeline,
        RenderOptions {
            frames: Some(30..60),
            ..plain()
        },
    );
    assert!(close(&decoded(&part, (32..60).step_by(4), 30), &alone[8..]));

    // With a cache: a change to a silent clip elsewhere leaves the
    // visualizer's pieces as they are, a change to the sound it shows
    // draws them again.
    let recolored = project("recolored", "", "#404040");
    assert_eq!(render("cached", &recolored, cached()).1.cached, 60);
    let louder = project("louder", r#", "gain_db": -6"#, "#404040");
    assert_eq!(render("cached", &louder, cached()).1.cached, 30);
    assert_eq!(
        dukcut_core::diff::changed_frames(&recolored, &louder),
        vec![0..90]
    );
    // The music plays no part in what it shows.
    let quieter_music = load(
        &dir,
        "quieter_music",
        &[
            sound("voice", "voice", 3.0, r#", "gain_db": -6"#),
            sound("music", "music", 3.0, r#", "gain_db": -3"#),
            shown(
                "v",
                2.0,
                r#""kind": "bars", "count": 8, "gap": 0, "size": [1, 1], "release": 0.1, "source": {"track": "voice"}"#,
            ),
            r##"{"id": "card", "kind": "video", "clips": [
                   {"id": "c", "shape": {"size": [1, 1], "color": "#404040"}, "start": 2, "duration": 1}]}"##
                .to_string(),
        ]
        .join(","),
    );
    assert_eq!(render("cached", &quieter_music, cached()).1.cached, 90);
}
