//! Sound that crosses over or splits apart from the picture at a cut, the
//! track's crossfade at every hard cut, and the curves of fades.

use crate::common;

use std::path::Path;

use common::{
    RATE,
    media::{make_clip, tone, wav},
    options,
    project::load_with_assets,
    sound::{component, db, pull},
    workspace,
};
use dukcut_core::Timeline;
use dukcut_core::project::FadeCurve;
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_engine::stills;

/// An audio track of `clips` over `low.wav` (600 Hz), `high.wav`
/// (1500 Hz) and two unrelated noises; `track` adds fields to the track.
fn sound(dir: &Path, track: &str, clips: &str) -> Timeline {
    load_with_assets(
        dir,
        r#""low": {"path": "low.wav"}, "high": {"path": "high.wav"},
           "hiss": {"path": "hiss.wav"}, "rain": {"path": "rain.wav"}"#,
        &format!(r#"{{"id": "m", "kind": "audio"{track}, "clips": [{clips}]}}"#),
    )
}

fn sources(dir: &Path) {
    tone(&dir.join("low.wav"), 6.0, 600.0, |_| 0.5);
    tone(&dir.join("high.wav"), 6.0, 1500.0, |_| 0.5);
    let noise = |seed: u64| {
        move |t: f64| {
            // splitmix64 of the sample's index and the seed.
            let mut z = ((t * RATE as f64).round() as u64)
                .wrapping_add(seed)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            0.3 * ((z % 2001) as f64 / 1000.0 - 1.0)
        }
    };
    wav(&dir.join("hiss.wav"), 6.0, noise(1), noise(1));
    wav(&dir.join("rain.wav"), 6.0, noise(1 << 40), noise(1 << 40));
}

/// The largest jump between two neighbouring left samples in `from..to` seconds.
fn largest_step(samples: &[f32], from: f64, to: f64) -> f32 {
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let range = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
    left[range]
        .windows(2)
        .fold(0f32, |most, w| most.max((w[1] - w[0]).abs()))
}

/// RMS of the left channel over `from..to` seconds.
fn rms(samples: &[f32], from: f64, to: f64) -> f64 {
    let range = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
    let sum: f64 = range.clone().map(|n| (samples[2 * n] as f64).powi(2)).sum();
    (sum / range.len() as f64).sqrt()
}

#[test]
fn a_crossfade_at_a_cut_hides_its_click_and_a_track_can_give_every_cut_one() {
    let dir = workspace("crossfade-click");
    sources(&dir);
    // The low tone ends on a zero crossing at 2 s (its in is 1 s), the high
    // one comes in on its peak: a jump of 0.5 in one sample.
    let clips = |audio: &str| {
        format!(
            r#"{{"id": "x", "asset": "low", "start": 0, "in": 1, "duration": 2}},
               {{"id": "y", "asset": "high", "start": 2, "in": {}, "duration": 2{audio}}}"#,
            1.0 + 1.0 / 6000.0
        )
    };
    let hard = pull(&sound(&dir, "", &clips("")), 0);
    let faded = pull(
        &sound(&dir, "", &clips(r#", "audio": {"crossfade": 0.01}"#)),
        0,
    );
    let (before, after) = (
        largest_step(&hard, 1.9, 2.1),
        largest_step(&faded, 1.9, 2.1),
    );
    // A sine of amplitude 0.5 at 1500 Hz moves at most 2π·1500·0.5/48000
    // = 0.098 per sample; the crossfade adds little to that.
    assert!(before > 0.45, "the hard cut jumps by {before}");
    assert!(after < 0.11, "the crossfaded cut jumps by {after}");
    assert!(before / after > 4.0);
    // Away from the cut nothing changed.
    let outside = |from: f64, to: f64| {
        let range = (from * RATE as f64) as usize * 2..(to * RATE as f64) as usize * 2;
        hard[range.clone()]
            .iter()
            .zip(&faded[range])
            .all(|(a, b)| a == b)
    };
    assert!(outside(0.0, 1.99) && outside(2.01, 4.0));

    // The same, for every hard cut of the track at once.
    let declicked = pull(
        &sound(&dir, r#", "audio": {"crossfade": 0.01}"#, &clips("")),
        0,
    );
    assert_eq!(declicked, faded);

    // `check` hears the click, and not once it is crossed over.
    let abrupt = |timeline: &Timeline| {
        let options = CheckOptions {
            only: Some(vec![dukcut_core::project::CheckRule::AbruptAudio]),
            ..Default::default()
        };
        inspect(timeline, &options).unwrap().findings
    };
    let findings = abrupt(&sound(&dir, "", &clips("")));
    assert_eq!(findings.len(), 1);
    assert!(
        findings[0].hint.contains(r#""audio.crossfade":0.02"#),
        "{}",
        findings[0].hint
    );
    assert!(
        abrupt(&sound(
            &dir,
            r#", "audio": {"crossfade": 0.01}"#,
            &clips("")
        ))
        .is_empty()
    );

    // Without the source for it, the clip's own crossfade is refused and
    // says how much is missing; the track's shrinks to none.
    let path = dir.join("project.json");
    let short = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"low": {"path": "low.wav"}, "high": {"path": "high.wav"}},
            "tracks": [{"id": "m", "kind": "audio", "clips": [
              {"id": "x", "asset": "low", "start": 0, "in": 1, "duration": 2},
              {"id": "y", "asset": "high", "start": 2, "in": 0, "duration": 2, "audio": {"crossfade": 0.02}}]}]}"#;
    std::fs::write(&path, short).unwrap();
    let issues = dukcut_engine::load(&path).unwrap_err();
    let declick = short
        .replace(r#""audio": {"crossfade": 0.02}"#, r#""gain_db": 0"#)
        .replace(
            r#""kind": "audio","#,
            r#""kind": "audio", "audio": {"crossfade": 0.02},"#,
        );
    std::fs::write(&path, declick).unwrap();
    let timeline = dukcut_engine::load(&path).unwrap();
    assert!(timeline.tracks[0].audio_cuts(timeline.fps)[1].is_none());
    assert_eq!(issues[0].code, "crossfade_handles", "{issues:?}");
    assert!(
        issues[0]
            .hint
            .as_ref()
            .unwrap()
            .contains(r#""head": 0.010"#)
    );
}

#[test]
fn equal_power_keeps_unrelated_sounds_level_and_each_curve_has_its_shape() {
    let dir = workspace("crossfade-curves");
    sources(&dir);
    let crossed = |curve: &str| {
        pull(
            &sound(
                &dir,
                "",
                &format!(
                    r#"{{"id": "x", "asset": "hiss", "start": 0, "in": 1, "duration": 2}},
                       {{"id": "y", "asset": "rain", "start": 2, "in": 1, "duration": 2, "audio": {{"crossfade": 1{curve}}}}}"#
                ),
            ),
            0,
        )
    };
    let level = rms(&crossed(""), 0.2, 1.2);
    // Unrelated noises cross at equal power unless told otherwise: the
    // level holds across the crossfade, while a linear one dips 3 dB.
    let power = crossed("");
    let linear = crossed(r#", "curve": "linear""#);
    for at in [1.6, 1.8, 2.0, 2.2, 2.4] {
        let change = db(rms(&power, at - 0.05, at + 0.05) / level);
        assert!(change.abs() < 0.5, "equal power at {at}: {change:.2} dB");
    }
    let dip = db(rms(&linear, 1.95, 2.05) / level);
    assert!((-3.5..-2.5).contains(&dip), "linear dips {dip:.2} dB");

    // A 1 s fade out of a steady tone follows each curve's formula.
    for curve in [
        FadeCurve::Linear,
        FadeCurve::EqualPower,
        FadeCurve::SCurve,
        FadeCurve::Exp,
        FadeCurve::Log,
    ] {
        let faded = pull(
            &sound(
                &dir,
                "",
                &format!(
                    r#"{{"id": "x", "asset": "low", "start": 0, "duration": 2, "fade_out": 1, "audio": {{"curve": "{}"}}}}"#,
                    curve.name()
                ),
            ),
            0,
        );
        for x in [0.25, 0.5, 0.75] {
            let found = component(&faded, 0, 600.0, 1.0 + x - 0.005, 1.0 + x + 0.005) / 0.5;
            let expected = curve.fall(x);
            assert!(
                (found - expected).abs() < 0.01,
                "{} at {x}: {found:.4}, expected {expected:.4}",
                curve.name()
            );
        }
    }
}

#[test]
fn a_split_edit_leads_or_trails_the_picture_and_leaves_it_as_it_was() {
    let dir = workspace("crossfade-split");
    sources(&dir);
    let clips = |audio: &str| {
        format!(
            r#"{{"id": "x", "asset": "low", "start": 0, "in": 1, "duration": 2}},
               {{"id": "y", "asset": "high", "start": 2, "in": 1, "duration": 2{audio}}}"#
        )
    };
    let alone = pull(
        &sound(
            &dir,
            "",
            r#"{"id": "y", "asset": "high", "start": 0, "in": 0.5, "duration": 3}"#,
        ),
        0,
    );
    // A J-cut: the high tone is heard exactly 0.5 s before its picture,
    // sample for sample as its source plays there, and the low one stops.
    let lead = sound(&dir, "", &clips(r#", "audio": {"split": 0.5}"#));
    let heard = pull(&lead, 0);
    let cut = (1.5 * RATE as f64) as usize * 2;
    assert!(
        heard[cut..cut + 2 * RATE as usize]
            .iter()
            .zip(&alone[cut..])
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "the high tone takes over at 1.5 s"
    );
    assert!(component(&heard, 0, 1500.0, 1.4, 1.5) < 0.001);
    assert!(component(&heard, 0, 600.0, 1.5, 2.5) < 0.001);
    assert!((component(&heard, 0, 600.0, 1.0, 1.49) - 0.5).abs() < 0.01);

    // An L-cut with a crossfade: the low tone goes on under the high one's
    // picture and crosses over around 2.3 s.
    let trail = pull(
        &sound(
            &dir,
            "",
            &clips(r#", "audio": {"split": -0.3, "crossfade": 0.2}"#),
        ),
        0,
    );
    assert!((component(&trail, 0, 600.0, 2.0, 2.19) - 0.5).abs() < 0.01);
    assert!(component(&trail, 0, 1500.0, 2.0, 2.19) < 0.001);
    assert!((component(&trail, 0, 1500.0, 2.41, 3.0) - 0.5).abs() < 0.01);

    // A range mixes the same samples as the whole timeline there.
    for timeline in [
        &lead,
        &sound(
            &dir,
            "",
            &clips(r#", "audio": {"split": -0.3, "crossfade": 0.2}"#),
        ),
    ] {
        let whole = pull(timeline, 0);
        let from = (1.7 * RATE as f64) as i64;
        let part = pull(timeline, from);
        assert_eq!(part[..], whole[from as usize * 2..]);
    }
}

#[test]
fn a_sound_crossing_leaves_every_picture_and_its_pieces_as_they_were() {
    let dir = workspace("crossfade-picture");
    for (name, luma) in [("a.mp4", 60u8), ("b.mp4", 180)] {
        make_clip(&dir.join(name), 30, 40, &options(), |_| luma, |_| 0.5);
    }
    let path = dir.join("project.json");
    let write = |audio: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30}},
                    "assets": {{"a": {{"path": "a.mp4"}}, "b": {{"path": "b.mp4"}}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                      {{"id": "x", "asset": "a", "start": 0, "in": 0.1, "duration": 0.5}},
                      {{"id": "y", "asset": "b", "start": 0.5, "in": 0.5, "duration": 0.5{audio}}}]}}]}}"#
            ),
        )
        .unwrap();
        dukcut_engine::load(&path).unwrap()
    };
    let options = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let output = dir.join("out.mp4");
    let hard = write("");
    let first = dukcut_engine::render(&hard, &output, &options).unwrap();
    assert_eq!(first.cached, 0);
    let split = write(r#", "audio": {"split": 0.3, "crossfade": 0.1, "curve": "s_curve"}"#);
    for frame in 0..30 {
        assert!(
            stills::frame(&hard, frame, None).unwrap()
                == stills::frame(&split, frame, None).unwrap(),
            "frame {frame}"
        );
    }
    // Every picture piece is the one already encoded: only the sound is new.
    let second = dukcut_engine::render(&split, &output, &options).unwrap();
    assert_eq!((second.frames, second.cached), (30, 30));
}
