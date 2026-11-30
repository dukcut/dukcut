//! A clip's denoiser and a track's delay and reverb, measured on sources of
//! known content: a tone and a click over seeded noise, a burst of noise,
//! a click.

use crate::common;

use std::path::Path;

use common::{
    RATE,
    media::wav,
    sound::{component, db, pull},
    workspace,
};
use dukcut_core::Timeline;
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, inspect};

fn load(dir: &Path, name: &str, tracks: &str) -> Timeline {
    let assets: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let id = name.strip_suffix(".wav")?.to_string();
            Some(format!(r#""{id}": {{"path": "{name}"}}"#))
        })
        .collect();
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30}},
            "assets": {{{}}}, "tracks": [{tracks}]}}"#,
        assets.join(", ")
    );
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, json).unwrap();
    match dukcut_engine::load(&path) {
        Ok(timeline) => timeline,
        Err(error) => panic!("{error:?}"),
    }
}

/// Uniform noise from -1 to 1, the same for the same sample and seed.
fn noise(t: f64, seed: u64) -> f64 {
    let mut x = (t * RATE as f64).round() as u64 ^ (seed << 40);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

fn at(seconds: f64) -> usize {
    (seconds * RATE as f64).round() as usize
}

/// RMS in dBFS of the left channel over `from..to` seconds.
fn level(samples: &[f32], from: f64, to: f64) -> f64 {
    let part = &samples[2 * at(from)..2 * at(to)];
    let energy: f64 = part.iter().step_by(2).map(|s| (*s as f64).powi(2)).sum();
    10.0 * (energy / (part.len() / 2) as f64).log10()
}

fn clip(id: &str, asset: &str, start: f64, from: f64, duration: f64, audio: &str) -> String {
    format!(
        r#"{{"id": "{id}", "asset": "{asset}", "start": {start}, "in": {from}, "duration": {duration}{audio}}}"#
    )
}

#[test]
fn denoise_lowers_steady_noise_and_keeps_what_stands_above_it_in_place() {
    let dir = workspace("sound-effects-denoise");
    // Noise at -39 dBFS RMS throughout; a click at 0.3 s; a 1 kHz tone
    // at -12 dBFS from 1 s.
    let source = |seed: u64| {
        move |t: f64| {
            let tone = match t >= 1.0 {
                true => 0.25 * (2.0 * std::f64::consts::PI * 1000.0 * t).sin(),
                false => 0.0,
            };
            let click = match at(t) == at(0.3) {
                true => 0.8,
                false => 0.0,
            };
            0.02 * noise(t, seed) + tone + click
        }
    };
    wav(&dir.join("noisy.wav"), 2.0, source(1), source(2));
    let track = |clips: &[String]| {
        format!(
            r#"{{"id": "voice", "kind": "audio", "clips": [{}]}}"#,
            clips.join(", ")
        )
    };
    let denoise = r#", "audio": {"denoise": {}}"#;
    // Source 0.2 to 2 at 0.5 s: source seconds are timeline seconds - 0.3.
    let one = |audio: &str| track(&[clip("a", "noisy", 0.5, 0.2, 1.8, audio)]);
    let plain = pull(&load(&dir, "plain", &one("")), 0);
    let cleaned_timeline = load(&dir, "cleaned", &one(denoise));
    let cleaned = pull(&cleaned_timeline, 0);
    assert_eq!(cleaned.len(), plain.len());

    // The noise between the sounds comes down by at least 15 dB.
    let (before, after) = (level(&plain, 0.75, 1.25), level(&cleaned, 0.75, 1.25));
    assert!((before - -38.9).abs() < 0.5, "{before}");
    assert!(after < before - 15.0, "noise {before:.1} -> {after:.1} dB");
    // The tone keeps its level within 1 dB.
    let tone = |samples: &[f32]| db(component(samples, 0, 1000.0, 1.5, 2.2));
    let change = tone(&cleaned) - tone(&plain);
    assert!(change.abs() < 1.0, "tone changed by {change:.2} dB");
    // Nothing of the tone comes out earlier than one frame (21 ms) before it.
    let early = level(&cleaned, 1.3 - 0.06, 1.3 - 0.022);
    assert!(
        early < after + 3.0,
        "{early:.1} dB before the tone, {after:.1} dB floor"
    );
    // The click is still on its sample: the denoiser's delay is made up for.
    let peak = |samples: &[f32]| {
        (at(0.55)..at(0.65))
            .max_by(|a, b| samples[2 * a].abs().total_cmp(&samples[2 * b].abs()))
            .unwrap()
    };
    assert_eq!(peak(&plain), at(0.6));
    assert_eq!(peak(&cleaned), at(0.6));
    // And the clip's last samples are there, not cut short by the delay.
    assert!(level(&cleaned, 2.28, 2.3) > -20.0);

    // A range sounds exactly like the same stretch of the whole.
    let from = 40_000usize;
    assert_eq!(pull(&cleaned_timeline, from as i64), cleaned[from * 2..]);
    // Amount 0 is the sound as it was, to the bit.
    let off = pull(
        &load(
            &dir,
            "off",
            &one(r#", "audio": {"denoise": {"amount": 0}}"#),
        ),
        0,
    );
    assert_eq!(off, plain);
    // The noise was measured once, on the source, and kept beside it.
    assert!(dukcut_engine::analyze::analysis_folder(&dir.join("noisy.wav")).is_dir());

    // Cut in two where the tone plays, it sounds as it did in one piece:
    // the second clip's denoiser starts on the source before it.
    let cut = pull(
        &load(
            &dir,
            "cut",
            &track(&[
                clip("a", "noisy", 0.5, 0.2, 1.0, denoise),
                clip("b", "noisy", 1.5, 1.2, 0.8, denoise),
            ]),
        ),
        0,
    );
    let difference: Vec<f32> = cut.iter().zip(&cleaned).map(|(a, b)| a - b).collect();
    let seam = level(&difference, 1.45, 1.55) - level(&cleaned, 1.45, 1.55);
    assert!(seam < -40.0, "the cut differs by {seam:.1} dB");
}

#[test]
fn a_reverb_and_echoes_ring_on_past_the_clip_and_die_away() {
    let dir = workspace("sound-effects-space");
    // 0.3 s of noise, then silence; a click; and silence that keeps the
    // timeline going after them.
    let burst = |t: f64| match t < 0.3 {
        true => 0.3 * noise(t, 3),
        false => 0.0,
    };
    wav(&dir.join("burst.wav"), 0.4, burst, burst);
    let click = |t: f64| if at(t) == 0 { 0.5 } else { 0.0 };
    wav(&dir.join("click.wav"), 0.3, click, click);
    wav(&dir.join("quiet.wav"), 2.0, |_| 0.0, |_| 0.0);
    let bed = r#"{"id": "bed", "kind": "audio", "clips": [{"id": "q", "asset": "quiet", "start": 0, "duration": 2}]}"#;

    let reverb = r#""audio": {"reverb": {"mix": 0.5, "decay": 0.6, "damping": 0}}"#;
    let room = format!(
        r#"{{"id": "voice", "kind": "audio", {reverb}, "clips": [{}]}}"#,
        clip("b", "burst", 0.2, 0.0, 0.4, "")
    );
    let timeline = load(&dir, "room", &format!("{room}, {bed}"));
    let samples = pull(&timeline, 0);
    // The reverb rings on after the clip ends at 0.6 s, and dies away by
    // 60 dB in about its decay (timed from 10 to 40 dB down).
    let fed = level(&samples, 0.4, 0.5);
    assert!(level(&samples, 0.62, 0.65) > fed - 15.0);
    let down = |by: f64| {
        (0..300)
            .map(|n| 0.5 + n as f64 * 0.005)
            .find(|&from| level(&samples, from, from + 0.02) < fed - by)
            .unwrap()
    };
    let rt60 = (down(40.0) - down(10.0)) * 2.0;
    assert!((rt60 - 0.6).abs() < 0.12, "RT60 {rt60:.3} s");
    // A range in the tail sounds exactly like the same stretch of the whole.
    assert_eq!(pull(&timeline, 40_000), samples[80_000..]);

    // Echoes every 0.1 s after the clip's start, each half the last.
    let echoes = format!(
        r#"{{"id": "voice", "kind": "audio", "audio": {{"delay": {{"time": 0.1, "feedback": 0.5, "mix": 0.5}}}}, "clips": [{}]}}"#,
        clip("c", "click", 0.1, 0.0, 0.2, "")
    );
    let timeline = load(&dir, "echoes", &format!("{echoes}, {bed}"));
    let samples = pull(&timeline, 0);
    let sample = |seconds: f64| samples[2 * at(seconds)];
    // The click is 0.5: the dry sound and the first echo are at half of it.
    let click = 0.25;
    assert!((sample(0.1) - click).abs() < 1e-6, "the dry click");
    for k in 1..8 {
        let wanted = click * 0.5f32.powi(k - 1);
        let found = sample(0.1 + 0.1 * k as f64);
        assert!(
            (found - wanted).abs() < 1e-6,
            "echo {k}: {found} vs {wanted}"
        );
    }
    assert_eq!(pull(&timeline, 30_000), samples[60_000..]);

    // Without the bed the timeline ends with the clip, cutting the tail.
    let cut = load(&dir, "cut", &room);
    let report = inspect(
        &cut,
        &CheckOptions {
            only: Some(vec![CheckRule::TailCut]),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(report.findings[0].code, "tail_cut");
}

#[test]
fn denoised_clips_cross_over_into_a_reverb_and_untouched_projects_sound_as_before() {
    let dir = workspace("sound-effects-crossed");
    // Noise at -39 dBFS throughout, a 1 kHz tone from 1 s, a click at 0.5 s.
    let source = |seed: u64| {
        move |t: f64| {
            let tone = match t >= 1.0 {
                true => 0.25 * (2.0 * std::f64::consts::PI * 1000.0 * t).sin(),
                false => 0.0,
            };
            let click = if at(t) == at(0.5) { 0.8 } else { 0.0 };
            0.02 * noise(t, seed) + tone + click
        }
    };
    wav(&dir.join("noisy.wav"), 2.0, source(1), source(2));
    let track = |audio: &str, clips: &[String]| {
        format!(
            r#"{{"id": "voice", "kind": "audio"{audio}, "clips": [{}]}}"#,
            clips.join(", ")
        )
    };
    // `b` cuts in at 1 s, its sound 0.35 s early (a J-cut) and crossing
    // over in 0.1 s: it is heard from 0.6 s, on its source from 0.2 s,
    // before its `in`, and `a` until 0.7 s.
    let crossed = |track_audio: &str, clip_audio: &str| {
        track(
            track_audio,
            &[
                clip(
                    "a",
                    "noisy",
                    0.0,
                    1.0,
                    1.0,
                    &format!(r#", "audio": {{{clip_audio}}}"#),
                ),
                clip(
                    "b",
                    "noisy",
                    1.0,
                    0.6,
                    0.5,
                    &format!(
                        r#", "audio": {{"crossfade": 0.1, "split": 0.35{}}}"#,
                        match clip_audio {
                            "" => String::new(),
                            set => format!(", {set}"),
                        }
                    ),
                ),
            ],
        )
    };
    let denoise = r#""denoise": {}"#;
    let plain = pull(&load(&dir, "plain", &crossed("", "")), 0);
    let cleaned = pull(&load(&dir, "cleaned", &crossed("", denoise)), 0);
    // The stretch of `b` heard under `a`'s picture is denoised too ...
    let (before, after) = (level(&plain, 0.75, 0.85), level(&cleaned, 0.75, 0.85));
    assert!(after < before - 15.0, "noise {before:.1} -> {after:.1} dB");
    // ... with its delay made up for: the click at 0.5 s of the source is
    // still on its sample, at 0.9 s.
    let peak = (at(0.85)..at(0.95))
        .max_by(|a, b| cleaned[2 * a].abs().total_cmp(&cleaned[2 * b].abs()))
        .unwrap();
    assert_eq!(peak, at(0.9));
    // ... and, once `a` is gone, to the bit as `b` sounds when it simply
    // starts where its sound does: its denoiser starts on the same source
    // just before, there as here.
    let alone = pull(
        &load(
            &dir,
            "alone",
            &track(
                "",
                &[clip(
                    "b",
                    "noisy",
                    0.6,
                    0.2,
                    0.9,
                    &format!(r#", "audio": {{{denoise}}}"#),
                )],
            ),
        ),
        0,
    );
    assert_eq!(cleaned[2 * at(0.7)..], alone[2 * at(0.7)..]);

    // On a track with a reverb, a range sounds exactly like the same
    // stretch of the whole, from inside the crossing.
    let room = load(
        &dir,
        "room",
        &crossed(r#", "audio": {"reverb": {"mix": 0.3}}"#, denoise),
    );
    let whole = pull(&room, 0);
    assert!(level(&whole, 0.65, 0.7) > -30.0);
    let from = at(0.65);
    assert_eq!(pull(&room, from as i64), whole[2 * from..]);

    // Each setting at a value that does nothing leaves the sound as it was.
    let untouched = track(
        "",
        &[
            clip("a", "noisy", 0.0, 1.0, 1.0, ""),
            clip("b", "noisy", 1.0, 0.6, 0.5, ""),
        ],
    );
    let neutral = track(
        r#", "audio": {"crossfade": 0, "delay": {"mix": 0}, "reverb": {"mix": 0}}"#,
        &[
            clip(
                "a",
                "noisy",
                0.0,
                1.0,
                1.0,
                r#", "audio": {"denoise": {"amount": 0}, "curve": "exp"}"#,
            ),
            clip(
                "b",
                "noisy",
                1.0,
                0.6,
                0.5,
                r#", "audio": {"crossfade": 0, "split": 0}"#,
            ),
        ],
    );
    assert_eq!(
        pull(&load(&dir, "neutral", &neutral), 0),
        pull(&load(&dir, "untouched", &untouched), 0)
    );
}
