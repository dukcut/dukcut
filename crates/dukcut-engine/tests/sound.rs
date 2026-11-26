//! Sound processing of clips and tracks: channels, pan, filters, EQ, the
//! gate and the compressor, measured on tones of known frequency and level.

mod common;

use std::f64::consts::PI;
use std::path::Path;

use common::workspace;
use dukcut_core::{Time, Timeline};
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, inspect};
use dukcut_engine::mix::Master;
use dukcut_media::AudioReader;

const RATE: u32 = 48_000;

/// A 16-bit stereo WAV file, `seconds` long, whose left and right samples
/// at each second are `left(t)` and `right(t)`.
fn wav(path: &Path, seconds: f64, left: impl Fn(f64) -> f64, right: impl Fn(f64) -> f64) {
    wav_at(path, RATE, seconds, left, right);
}

/// [`wav`] sampled at `rate` Hz.
fn wav_at(
    path: &Path,
    rate: u32,
    seconds: f64,
    left: impl Fn(f64) -> f64,
    right: impl Fn(f64) -> f64,
) {
    let count = (seconds * rate as f64) as u32;
    let data = count * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for n in 0..count {
        let t = n as f64 / rate as f64;
        for value in [left(t), right(t)] {
            let value = (value * 32767.0).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap();
}

fn sine(hz: f64, amplitude: f64) -> impl Fn(f64) -> f64 {
    move |t| amplitude * (2.0 * PI * hz * t).sin()
}

/// The same sound in both channels.
fn both(path: &Path, seconds: f64, sound: impl Fn(f64) -> f64) {
    wav(path, seconds, &sound, &sound);
}

fn load(dir: &Path, output: &str, compositions: &str, tracks: &str) -> Timeline {
    let assets: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let id = name.strip_suffix(".wav")?.to_string();
            Some(format!(r#""{id}": {{"path": "{name}"}}"#))
        })
        .collect();
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{output}}},
            "assets": {{{}}}, "compositions": {{{compositions}}}, "tracks": [{tracks}]}}"#,
        assets.join(", ")
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    match dukcut_engine::load(&path) {
        Ok(timeline) => timeline,
        Err(error) => panic!("{error:?}"),
    }
}

/// Every sample of the timeline's mix from sample `from` on, pulled
/// `chunk` samples at a time.
fn pull(timeline: &Timeline, from: i64, chunk: i64) -> Vec<f32> {
    let total = timeline.fps.frame_time(timeline.frames).sample_index(RATE);
    let mut master = Master::new(timeline).unwrap();
    let mut out = Vec::new();
    let mut at = from;
    while at < total {
        let end = (at + chunk).min(total);
        out.extend_from_slice(master.samples(at..end).unwrap());
        at = end;
    }
    out
}

/// Renders `frames` of the timeline to a WAV file and decodes it.
fn render(
    timeline: &Timeline,
    dir: &Path,
    name: &str,
    frames: Option<std::ops::Range<i64>>,
) -> Vec<f32> {
    let output = dir.join(name);
    dukcut_engine::render(
        timeline,
        &output,
        &RenderOptions {
            frames,
            ..Default::default()
        },
    )
    .unwrap();
    let mut reader = AudioReader::open(&output, RATE, Time::ZERO).unwrap();
    let mut samples = Vec::new();
    let mut buffer = vec![0f32; 8192];
    loop {
        let read = reader.read(&mut buffer).unwrap();
        samples.extend_from_slice(&buffer[..read * 2]);
        if read * 2 < buffer.len() {
            return samples;
        }
    }
}

/// Amplitude of the `hz` component of `channel` (0 left, 1 right) over
/// `from..to` seconds.
fn component(samples: &[f32], channel: usize, hz: f64, from: f64, to: f64) -> f64 {
    let range = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
    let (mut re, mut im) = (0.0, 0.0);
    for n in range.clone() {
        let phase = 2.0 * PI * hz * n as f64 / RATE as f64;
        re += samples[2 * n + channel] as f64 * phase.cos();
        im += samples[2 * n + channel] as f64 * phase.sin();
    }
    2.0 * (re * re + im * im).sqrt() / range.len() as f64
}

fn stretch(samples: &[f32], from: f64, to: f64) -> &[f32] {
    &samples[2 * (from * RATE as f64) as usize..2 * (to * RATE as f64) as usize]
}

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

fn db(amplitude: f64) -> f64 {
    20.0 * amplitude.log10()
}

fn close(found: f64, wanted: f64, tolerance: f64, what: &str) {
    assert!(
        (found - wanted).abs() <= tolerance,
        "{what}: {found} instead of {wanted}"
    );
}

#[test]
fn pan_balances_between_the_sides_and_can_be_animated() {
    let dir = workspace("sound-pan");
    both(&dir.join("tone.wav"), 4.0, sine(1000.0, 0.5));
    let clips = |pans: [&str; 4]| {
        format!(
            r#"{{"id": "t", "kind": "audio", "clips": [
                {{"id": "a", "asset": "tone", "start": 0, "duration": 1{}}},
                {{"id": "b", "asset": "tone", "start": 1, "in": 1, "duration": 1{}}},
                {{"id": "c", "asset": "tone", "start": 2, "in": 2, "duration": 1{}}},
                {{"id": "d", "asset": "tone", "start": 3, "in": 3, "duration": 1{}}}]}}"#,
            pans[0], pans[1], pans[2], pans[3]
        )
    };
    let panned = load(
        &dir,
        "",
        "",
        &clips([
            r#", "audio": {"pan": -1}"#,
            r#", "audio": {"pan": 0}"#,
            r#", "audio": {"pan": 1}"#,
            r#", "audio": {"pan": [{"t": 0, "v": -1}, {"t": 1, "v": 1}]}"#,
        ]),
    );
    let samples = render(&panned, &dir, "panned.wav", None);
    let plain = render(
        &load(&dir, "", "", &clips([""; 4])),
        &dir,
        "plain.wav",
        None,
    );
    let side = |channel: usize, from: f64, to: f64| component(&samples, channel, 1000.0, from, to);
    // Hard left: the right side is silent and the left as it was.
    close(side(0, 0.1, 0.9), 0.5, 1e-3, "left at -1");
    assert!(
        stretch(&samples, 0.1, 0.9)
            .chunks(2)
            .all(|pair| pair[1] == 0.0),
        "right at -1"
    );
    // Centered it is exactly what it was without pan.
    assert_eq!(stretch(&samples, 1.0, 2.0), stretch(&plain, 1.0, 2.0));
    close(side(1, 2.1, 2.9), 0.5, 1e-3, "right at 1");
    assert!(
        stretch(&samples, 2.1, 2.9)
            .chunks(2)
            .all(|pair| pair[0] == 0.0)
    );
    // From left to right over the last clip: 3 dB down on the far side
    // halfway to each edge, both sides whole in the middle.
    let halfway = 0.5 * (PI / 4.0).sin();
    close(side(0, 3.24, 3.26), 0.5, 2e-3, "left at -0.5");
    close(side(1, 3.24, 3.26), halfway, 4e-3, "right at -0.5");
    close(side(0, 3.49, 3.51), 0.5, 4e-3, "left at 0");
    close(side(1, 3.49, 3.51), 0.5, 4e-3, "right at 0");
    close(side(0, 3.74, 3.76), halfway, 4e-3, "left at 0.5");
    close(side(1, 3.74, 3.76), 0.5, 2e-3, "right at 0.5");
    // The pan glides: no step between neighbouring samples beyond the tone's own.
    let jump = stretch(&samples, 3.0, 4.0)
        .chunks(2)
        .collect::<Vec<_>>()
        .windows(2)
        .map(|pair| (pair[1][1] - pair[0][1]).abs())
        .fold(0f32, f32::max);
    assert!(jump < 0.07, "{jump}");
}

#[test]
fn channels_choose_what_each_side_plays() {
    let dir = workspace("sound-channels");
    // Different content on each side: 500 Hz on the left, 1500 Hz on the right.
    wav(
        &dir.join("lr.wav"),
        1.0,
        sine(500.0, 0.4),
        sine(1500.0, 0.2),
    );
    let modes = ["stereo", "left", "right", "mono", "swap"];
    let clips: Vec<String> = modes
        .iter()
        .enumerate()
        .map(|(n, mode)| {
            format!(
                r#"{{"id": "{mode}", "asset": "lr", "start": {n}, "duration": 1, "audio": {{"channels": "{mode}"}}}}"#
            )
        })
        .collect();
    let timeline = load(
        &dir,
        "",
        "",
        &format!(
            r#"{{"id": "t", "kind": "audio", "clips": [{}]}}"#,
            clips.join(", ")
        ),
    );
    let samples = render(&timeline, &dir, "out.wav", None);
    // Per mode: left 500, left 1500, right 500, right 1500.
    let wanted = [
        [0.4, 0.0, 0.0, 0.2],
        [0.4, 0.0, 0.4, 0.0],
        [0.0, 0.2, 0.0, 0.2],
        [0.2, 0.1, 0.2, 0.1],
        [0.0, 0.2, 0.4, 0.0],
    ];
    for (n, (mode, wanted)) in modes.iter().zip(wanted).enumerate() {
        let (from, to) = (n as f64 + 0.05, n as f64 + 0.95);
        let found = [
            component(&samples, 0, 500.0, from, to),
            component(&samples, 0, 1500.0, from, to),
            component(&samples, 1, 500.0, from, to),
            component(&samples, 1, 1500.0, from, to),
        ];
        for (found, wanted) in found.iter().zip(wanted) {
            close(*found, wanted, 2e-3, mode);
        }
    }
}

#[test]
fn filters_and_eq_shape_the_spectrum() {
    let dir = workspace("sound-filters");
    // 250 Hz and 4 kHz, each at a quarter of full scale.
    both(&dir.join("pair.wav"), 1.0, |t| {
        sine(250.0, 0.25)(t) + sine(4000.0, 0.25)(t)
    });
    let timeline = load(
        &dir,
        "",
        "",
        r#"{"id": "t", "kind": "audio", "clips": [
            {"id": "high", "asset": "pair", "start": 0, "duration": 1, "audio": {"highpass": 1000}},
            {"id": "low", "asset": "pair", "start": 1, "duration": 1, "audio": {"lowpass": 1000}},
            {"id": "peak", "asset": "pair", "start": 2, "duration": 1,
             "audio": {"eq": [{"kind": "peak", "freq": 4000, "gain_db": 6, "q": 2}]}},
            {"id": "shelves", "asset": "pair", "start": 3, "duration": 1,
             "audio": {"eq": [{"kind": "low_shelf", "freq": 1000, "gain_db": -6},
                              {"kind": "high_shelf", "freq": 1000, "gain_db": 4}]}}]}"#,
    );
    let samples = pull(&timeline, 0, 4096);
    let level = |hz: f64, at: f64| {
        let found = db(component(&samples, 0, hz, at + 0.2, at + 1.0) / 0.25);
        // The right side is processed alike.
        let right = db(component(&samples, 1, hz, at + 0.2, at + 1.0) / 0.25);
        close(right, found, 1e-4, "right side");
        found
    };
    // 12 dB per octave: two octaves below the cutoff is 24 dB down, two
    // above it nearly untouched.
    close(level(250.0, 0.0), -24.1, 0.1, "highpass, far side");
    close(level(4000.0, 0.0), 0.0, 0.05, "highpass, near side");
    close(level(250.0, 1.0), 0.0, 0.05, "lowpass, near side");
    // A little more than the analog filter's -24.1 at 4 kHz, from the
    // bilinear transform's warping toward Nyquist.
    close(level(4000.0, 1.0), -24.5, 0.1, "lowpass, far side");
    close(level(4000.0, 2.0), 6.0, 0.02, "peak at its center");
    close(level(250.0, 2.0), 0.0, 0.05, "peak, far from it");
    // Two octaves from their corner, shelves have their full gain, or none.
    close(
        level(250.0, 3.0),
        -6.0 + 0.0,
        0.1,
        "low shelf below its corner",
    );
    close(
        level(4000.0, 3.0),
        4.0 - 0.0,
        0.1,
        "high shelf above its corner",
    );
}

#[test]
fn the_compressor_lowers_a_loud_tone_as_predicted_and_leaves_a_quiet_one() {
    let dir = workspace("sound-compressor");
    both(
        &dir.join("loud.wav"),
        2.0,
        sine(600.0, 10f64.powf(-6.0 / 20.0)),
    );
    both(
        &dir.join("quiet.wav"),
        2.0,
        sine(600.0, 10f64.powf(-30.0 / 20.0)),
    );
    let tracks = |compressor: &str| {
        format!(
            r#"{{"id": "a", "kind": "audio", "clips": [
                {{"id": "loud", "asset": "loud", "start": 0, "duration": 2{compressor}}}]}},
               {{"id": "b", "kind": "audio", "clips": [
                {{"id": "quiet", "asset": "quiet", "start": 2, "duration": 2{compressor}}}]}}"#
        )
    };
    let compressed = pull(
        &load(
            &dir,
            "",
            "",
            &tracks(
                r#", "audio": {"compressor": {"threshold_db": -20, "ratio": 4, "knee_db": 0, "makeup_db": 2}}"#,
            ),
        ),
        0,
        4096,
    );
    // 14 dB over the threshold comes out 3.5 dB over it, plus the makeup.
    let level = db(component(&compressed, 0, 600.0, 1.0, 2.0));
    close(level, -20.0 + 14.0 / 4.0 + 2.0, 0.2, "loud tone");
    let right = db(component(&compressed, 1, 600.0, 1.0, 2.0));
    close(right, level, 1e-6, "both sides alike");
    // Well under the threshold only the makeup applies.
    let level = db(component(&compressed, 0, 600.0, 2.5, 4.0));
    close(level, -30.0 + 2.0, 0.01, "quiet tone");
    // Without makeup the quiet tone comes out exactly as it went in.
    let plain = pull(&load(&dir, "", "", &tracks("")), 0, 4096);
    let unmade = pull(
        &load(
            &dir,
            "",
            "",
            &tracks(r#", "audio": {"compressor": {"threshold_db": -20, "ratio": 4}}"#),
        ),
        0,
        4096,
    );
    assert_eq!(stretch(&unmade, 2.0, 4.0), stretch(&plain, 2.0, 4.0));
    assert!(db(component(&unmade, 0, 600.0, 1.0, 2.0)) < -15.0);
}

#[test]
fn the_gate_silences_a_noise_bed_and_lets_a_tone_through() {
    let dir = workspace("sound-gate");
    // White noise peaking at -40 dBFS throughout, with a tone over it
    // from 1 s to 2 s.
    let noise = |t: f64| {
        let n = (t * RATE as f64).round() as u64;
        let mut x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
        x ^= x >> 31;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 29;
        ((x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) * 0.01
    };
    let tone = |t: f64| match (1.0..2.0).contains(&t) {
        true => sine(1000.0, 0.3)(t),
        false => 0.0,
    };
    both(&dir.join("bed.wav"), 4.0, |t| noise(t) + tone(t));
    let track = |audio: &str| {
        format!(
            r#"{{"id": "t", "kind": "audio", "clips": [{{"id": "a", "asset": "bed", "start": 0, "duration": 4{audio}}}]}}"#
        )
    };
    let plain = load(&dir, "", "", &track(""));
    let gated = load(
        &dir,
        "",
        "",
        &track(r#", "audio": {"gate": {"threshold_db": -30, "range_db": -40}}"#),
    );
    let (before, after) = (pull(&plain, 0, 4096), pull(&gated, 0, 4096));
    let lowered =
        |from: f64, to: f64| db(rms(stretch(&after, from, to)) / rms(stretch(&before, from, to)));
    close(lowered(0.0, 0.95), -40.0, 0.01, "bed before the tone");
    close(lowered(2.5, 4.0), -40.0, 0.01, "bed after the tone");
    // Open, it changes nothing.
    assert_eq!(stretch(&after, 1.05, 2.0), stretch(&before, 1.05, 2.0));

    // `check` hears the processed sound: the bed is not silence, but the
    // gated bed is.
    let audio_only = CheckOptions {
        pictures: false,
        ..Default::default()
    };
    let silences = |timeline: &Timeline| -> Vec<(f64, f64)> {
        inspect(timeline, &audio_only)
            .unwrap()
            .findings
            .iter()
            .filter(|finding| finding.code == "silence")
            .map(|finding| (finding.start, finding.end))
            .collect()
    };
    assert_eq!(silences(&plain), []);
    let found = silences(&gated);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0], (0.0, 1.0));
    assert!(
        (2.1..2.4).contains(&found[1].0) && found[1].1 == 4.0,
        "{found:?}"
    );
}

#[test]
fn a_track_chain_works_on_the_sum_of_its_clips() {
    let dir = workspace("sound-track");
    both(&dir.join("quarter.wav"), 2.0, sine(1000.0, 0.25));
    // Two tracks of a composition play the same tone in phase: together
    // they peak at -6 dBFS, each at -12.
    let composition = |inner: &str| {
        format!(
            r#""pair": {{"tracks": [
                {{"id": "x", "kind": "audio"{inner}, "clips": [{{"id": "x1", "asset": "quarter", "start": 0, "duration": 2}}]}},
                {{"id": "y", "kind": "audio", "clips": [{{"id": "y1", "asset": "quarter", "start": 0, "duration": 2}}]}}]}}"#
        )
    };
    let compressor = r#""audio": {"compressor": {"threshold_db": -20, "ratio": 4, "knee_db": 0}}"#;
    let on_track = load(
        &dir,
        "",
        &composition(""),
        &format!(
            r#"{{"id": "t", "kind": "audio", {compressor}, "clips": [{{"id": "p", "composition": "pair", "start": 0, "duration": 2}}]}}"#
        ),
    );
    let samples = pull(&on_track, 0, 4096);
    // The sum is 14 dB over the threshold: lowered to -16.5. Compressed one
    // by one, each would come out at -18 and together at -12.
    let level = db(component(&samples, 0, 1000.0, 1.0, 2.0));
    close(level, -16.5, 0.2, "track compressor on the sum");
    // The clip that plays the composition hears the same sum.
    let on_clip = load(
        &dir,
        "",
        &composition(""),
        &format!(
            r#"{{"id": "t", "kind": "audio", "clips": [{{"id": "p", "composition": "pair", "start": 0, "duration": 2, {compressor}}}]}}"#
        ),
    );
    assert_eq!(pull(&on_clip, 0, 4096), samples);
    // A track inside the composition has a chain of its own: a lowpass
    // far below the tone leaves the other track nearly alone.
    let inner = load(
        &dir,
        "",
        &composition(r#", "audio": {"lowpass": 100}"#),
        r#"{"id": "t", "kind": "audio", "clips": [{"id": "p", "composition": "pair", "start": 0, "duration": 2}]}"#,
    );
    let samples = pull(&inner, 0, 4096);
    // Its far-off phase takes a hundredth or so away from the other's 0.25.
    let level = component(&samples, 0, 1000.0, 0.5, 2.0);
    close(level, 0.25, 0.005, "one track lowpassed");
}

/// A timeline that uses every kind of processing, along with transitions,
/// speed and a composition.
fn everything(dir: &Path) -> Timeline {
    wav(
        &dir.join("lr.wav"),
        6.0,
        |t| sine(300.0, 0.5)(t) * (1.0 + (t * 3.0).sin()) / 2.0,
        sine(2000.0, 0.05),
    );
    both(&dir.join("tone.wav"), 8.0, |t| {
        sine(700.0, 0.6)(t) * (t * 1.7).sin().abs()
    });
    load(
        dir,
        "",
        r#""inner": {"tracks": [{"id": "in", "kind": "audio", "audio": {"lowpass": 5000, "gate": {"threshold_db": -30}},
            "clips": [{"id": "i1", "asset": "tone", "start": 0, "duration": 3, "audio": {"eq": [{"freq": 700, "gain_db": -4, "q": 3}]}}]}]}"#,
        r#"{"id": "v", "kind": "audio", "audio": {"compressor": {"threshold_db": -24, "ratio": 2.5}},
            "clips": [
            {"id": "a", "asset": "lr", "start": 0, "duration": 2.5, "fade_in": 0.3,
             "audio": {"channels": "left", "highpass": 120, "eq": [{"kind": "high_shelf", "freq": 3000, "gain_db": 3}],
                       "gate": {"threshold_db": -35, "hold": 0.05}, "compressor": {},
                       "pan": [{"t": 0, "v": -0.8}, {"t": 2.5, "v": 0.6, "ease": "in_out"}]}},
            {"id": "b", "asset": "tone", "start": 2.5, "in": 1, "duration": 2.5, "speed": 1.25,
             "transition": {"kind": "dissolve", "duration": 0.6},
             "audio": {"lowpass": 3000, "compressor": {"threshold_db": -30, "ratio": 6, "attack": 0.002}, "pan": 0.3}}]},
           {"id": "m", "kind": "audio", "audio": {"highpass": 60},
            "clips": [{"id": "c", "composition": "inner", "start": 1, "duration": 3, "gain_db": -3,
                       "audio": {"channels": "swap", "compressor": {"threshold_db": -18}}}]}"#,
    )
}

#[test]
fn a_range_sounds_exactly_like_the_same_stretch_of_the_whole() {
    let dir = workspace("sound-range");
    let timeline = everything(&dir);
    let whole = pull(&timeline, 0, 4096);
    assert_eq!(pull(&timeline, 0, 1601), whole, "in other chunks");
    for start in [RATE as i64 / 3, RATE as i64 * 2 + 77, RATE as i64 * 3 + 5] {
        let part = pull(&timeline, start, 1024);
        assert_eq!(part, whole[start as usize * 2..], "from sample {start}");
    }
    // Rendered: a range holds the same samples as the whole render there.
    let full = render(&timeline, &dir, "full.wav", None);
    let range = 47..100;
    let part = render(&timeline, &dir, "part.wav", Some(range.clone()));
    let from = timeline.fps.frame_time(range.start).sample_index(RATE) as usize;
    assert_eq!(
        part.len(),
        2 * (timeline.fps.frame_time(range.end).sample_index(RATE) as usize - from)
    );
    assert_eq!(part, full[from * 2..from * 2 + part.len()]);
    // And from one run to the next.
    assert_eq!(render(&timeline, &dir, "again.wav", None), full);
}

#[test]
fn settings_that_change_nothing_leave_the_mix_bit_for_bit_as_it_was() {
    let dir = workspace("sound-neutral");
    everything(&dir);
    // The same timeline without any processing, and with processing that
    // does nothing spelled out.
    let path = dir.join("project.json");
    let mut project = dukcut_engine::read(&path).unwrap();
    for track in project.all_tracks_mut() {
        track.audio = Default::default();
        for clip in &mut track.clips {
            clip.audio = Default::default();
        }
    }
    let bare = project.to_json();
    assert!(!bare.contains("\"audio\": {"), "{bare}");
    std::fs::write(&path, &bare).unwrap();
    let plain = pull(&dukcut_engine::load(&path).unwrap(), 0, 4096);
    let neutral = bare
        .replace(
            r#""start": "#,
            r#""audio": {"channels": "stereo", "pan": 0, "eq": []}, "start": "#,
        )
        .replace(r#""kind": "audio","#, r#""kind": "audio", "audio": {},"#);
    assert_eq!(neutral.matches("\"audio\": {").count(), 7, "{neutral}");
    std::fs::write(&path, neutral).unwrap();
    let spelled = dukcut_engine::load(&path).unwrap();
    assert_eq!(pull(&spelled, 0, 4096), plain);
}

/// Ten seconds at 44.1 kHz: a 440 Hz tone at half of full scale on the
/// left throughout, and on the right a 2 ms burst at 9.5 s.
fn source_at_44_1(dir: &Path) {
    let burst = |t: f64| if (9.5..9.502).contains(&t) { 0.5 } else { 0.0 };
    wav_at(&dir.join("tone.wav"), 44_100, 10.0, sine(440.0, 0.5), burst);
}

/// The root mean square of the left channel over the last frame (at 30 fps)
/// of `samples`, and the time of the first sample on the right above 0.25.
fn last_frame_and_burst(samples: &[f32]) -> (f64, f64) {
    let frames = samples.len() / 2;
    let last: Vec<f32> = samples[2 * (frames - RATE as usize / 30)..]
        .iter()
        .step_by(2)
        .copied()
        .collect();
    let onset = samples
        .chunks(2)
        .position(|pair| pair[1] > 0.25)
        .expect("the burst is missing");
    (rms(&last), onset as f64 / RATE as f64)
}

#[test]
fn a_source_at_a_lower_sample_rate_plays_to_its_end_and_on_time() {
    let dir = workspace("sound-upsampled");
    source_at_44_1(&dir);
    let timeline = load(
        &dir,
        "",
        "",
        r#"{"id": "a", "kind": "audio", "clips": [{"id": "c", "asset": "tone", "start": 0, "duration": 10}]}"#,
    );
    assert_eq!(timeline.sample_rate, 48_000);
    let samples = render(&timeline, &dir, "out.wav", None);
    assert_eq!(samples.len(), 2 * 10 * RATE as usize);
    let (level, burst) = last_frame_and_burst(&samples);
    close(level, 0.5 / 2f64.sqrt(), 0.01, "the tone in the last frame");
    close(burst, 9.5, 0.001, "the burst");
}

#[test]
fn a_reversed_source_at_a_lower_sample_rate_starts_with_its_end() {
    let dir = workspace("sound-upsampled-reverse");
    source_at_44_1(&dir);
    let timeline = load(
        &dir,
        "",
        "",
        r#"{"id": "a", "kind": "audio", "clips": [{"id": "c", "asset": "tone", "start": 0, "duration": 10, "speed": -1}]}"#,
    );
    let samples = render(&timeline, &dir, "out.wav", None);
    assert_eq!(samples.len(), 2 * 10 * RATE as usize);
    // The first frame plays the end of the source backwards.
    let first: Vec<f32> = samples[..2 * RATE as usize / 30]
        .iter()
        .step_by(2)
        .copied()
        .collect();
    close(
        rms(&first),
        0.5 / 2f64.sqrt(),
        0.01,
        "the tone in the first frame",
    );
    // The burst's end, at 9.502 s in the source, comes first.
    let (level, burst) = last_frame_and_burst(&samples);
    close(level, 0.5 / 2f64.sqrt(), 0.01, "the tone in the last frame");
    close(burst, 10.0 - 9.502, 0.001, "the burst");
}

#[test]
fn a_range_of_a_source_at_another_sample_rate_is_exactly_that_stretch_of_the_whole() {
    let dir = workspace("sound-resampled-range");
    source_at_44_1(&dir);
    // At 30 fps every frame starts on a sample at 44.1 kHz as well; at 24 fps
    // and with `in` many do not.
    for (fps, clip, range) in [
        (30, r#""start": 0, "duration": 10"#, 47..100),
        (24, r#""start": 0, "in": 0.0123, "duration": 9"#, 47..100),
        (
            24,
            r#""start": 0.5, "in": 0.3, "duration": 9, "speed": -1"#,
            101..180,
        ),
    ] {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": {fps}}},
                "assets": {{"tone": {{"path": "tone.wav"}}}},
                "tracks": [{{"id": "a", "kind": "audio", "clips": [{{"id": "c", "asset": "tone", {clip}}}]}}]}}"#
        );
        std::fs::write(dir.join("project.json"), json).unwrap();
        let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
        let full = render(&timeline, &dir, "full.wav", None);
        let part = render(&timeline, &dir, "part.wav", Some(range.clone()));
        let from = timeline.fps.frame_time(range.start).sample_index(RATE) as usize;
        assert_eq!(
            part.len(),
            2 * (timeline.fps.frame_time(range.end).sample_index(RATE) as usize - from)
        );
        assert!(part == full[from * 2..from * 2 + part.len()], "{clip}");
    }
}
