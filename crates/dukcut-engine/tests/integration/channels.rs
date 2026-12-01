//! Sources with more than two channels or several audio streams, and a
//! mono output, measured on tones of known level, a different one in each
//! channel.

use crate::common;

use std::f64::consts::PI;
use std::path::Path;

use common::{
    RATE,
    sound::{component, pull},
    workspace,
};
use dukcut_core::Timeline;
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, inspect};

/// A 16-bit WAV file of `channels` channels, `channel(c, t)` in channel
/// `c` at `t` seconds. With a `mask` it names its layout, as cameras and
/// editors write surround sound; without one it names none, as field
/// recorders write a microphone on each channel.
fn wav(
    path: &Path,
    seconds: f64,
    channels: u16,
    mask: Option<u32>,
    channel: impl Fn(u16, f64) -> f64,
) {
    let count = (seconds * RATE as f64) as u32;
    let align = 2 * channels as u32;
    let data = count * align;
    let format: &[u8] = match mask {
        None => &[],
        Some(_) => &[0; 24],
    };
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(20 + 16 + format.len() as u32 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&(16 + format.len() as u32).to_le_bytes());
    let tag: u16 = if mask.is_some() { 0xFFFE } else { 1 };
    bytes.extend_from_slice(&tag.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * align).to_le_bytes());
    bytes.extend_from_slice(&(align as u16).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    if let Some(mask) = mask {
        bytes.extend_from_slice(&22u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(&mask.to_le_bytes());
        // KSDATAFORMAT_SUBTYPE_PCM.
        bytes.extend_from_slice(&[
            1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71,
        ]);
    }
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for n in 0..count {
        let t = n as f64 / RATE as f64;
        for c in 0..channels {
            let value = (channel(c, t) * 32767.0).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap();
}

fn tone(hz: f64, amplitude: f64, t: f64) -> f64 {
    amplitude * (2.0 * PI * hz * t).sin()
}

/// A project of `tracks` playing the assets `a.wav`, ... in `dir`, with
/// `output` added to its output.
fn project(dir: &Path, name: &str, output: &str, tracks: &str) -> std::path::PathBuf {
    let assets: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let id = name
                .strip_suffix(".wav")
                .or_else(|| name.strip_suffix(".mkv"))?
                .to_string();
            Some(format!(r#""{id}": {{"path": "{name}"}}"#))
        })
        .collect();
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30{output}}},
            "assets": {{{}}}, "tracks": [{tracks}]}}"#,
        assets.join(", ")
    );
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, json).unwrap();
    path
}

fn load(dir: &Path, name: &str, output: &str, tracks: &str) -> Timeline {
    match dukcut_engine::load(&project(dir, name, output, tracks)) {
        Ok(timeline) => timeline,
        Err(error) => panic!("{error:?}"),
    }
}

/// The codes of the issues that keep the project from loading.
fn refused(dir: &Path, name: &str, tracks: &str) -> Vec<String> {
    let path = project(dir, name, "", tracks);
    let project = dukcut_engine::read(&path).unwrap();
    match dukcut_engine::resolve(&project, &path) {
        Ok(_) => Vec::new(),
        Err(issues) => issues.iter().map(|issue| issue.code.to_string()).collect(),
    }
}

/// One audio track of a one-second clip of `asset` with `audio`.
fn track(asset: &str, audio: &str) -> String {
    format!(
        r#"{{"id": "{asset}", "kind": "audio", "clips": [
            {{"id": "c", "asset": "{asset}", "start": 0, "duration": 1{audio}}}]}}"#
    )
}

/// The amplitude of each of `tones` on the left and on the right of `samples`.
fn heard(samples: &[f32], tones: &[f64]) -> Vec<[f64; 2]> {
    tones
        .iter()
        .map(|&hz| [0, 1].map(|side| component(samples, side, hz, 0.1, 0.9)))
        .collect()
}

fn near(found: f64, wanted: f64, what: &str) {
    assert!(
        (found - wanted).abs() < 0.004,
        "{what}: {found}, wanted {wanted}"
    );
}

fn codes(timeline: &Timeline) -> Vec<&'static str> {
    let options = CheckOptions {
        only: Some(vec![CheckRule::UnnamedChannels, CheckRule::UnchosenStream]),
        ..CheckOptions::default()
    };
    let report = inspect(timeline, &options).unwrap();
    report.findings.iter().map(|finding| finding.code).collect()
}

#[test]
fn a_surround_source_is_mixed_down_by_bs775_and_its_channels_picked_by_name() {
    let dir = workspace("channels-surround");
    // 5.1 as FFmpeg orders it: FL FR FC LFE BL BR, a tone in each.
    let tones = [200.0, 300.0, 400.0, 50.0, 500.0, 600.0];
    wav(&dir.join("s.wav"), 1.0, 6, Some(0x3F), |c, t| {
        tone(tones[c as usize], 0.25, t)
    });
    let info = dukcut_media::probe(dir.join("s.wav")).unwrap();
    let audio = info.audio.unwrap();
    assert_eq!((audio.channels, audio.layout.as_deref()), (6, Some("5.1")));
    assert_eq!(audio.channel_names, ["FL", "FR", "FC", "LFE", "BL", "BR"]);

    // Centre and surrounds 3 dB down on their side, the LFE left out.
    let down = 0.25 * std::f64::consts::FRAC_1_SQRT_2;
    let timeline = load(&dir, "plain", "", &track("s", ""));
    let found = heard(&pull(&timeline, 0), &tones);
    let wanted = [
        [0.25, 0.0],
        [0.0, 0.25],
        [down, down],
        [0.0, 0.0],
        [down, 0.0],
        [0.0, down],
    ];
    for ((hz, found), wanted) in tones.iter().zip(&found).zip(wanted) {
        near(found[0], wanted[0], &format!("{hz} Hz on the left"));
        near(found[1], wanted[1], &format!("{hz} Hz on the right"));
    }
    // A layout it names is mixed down without a word.
    assert!(codes(&timeline).is_empty());

    // The dialogue alone, on both sides as it is; then two named channels.
    let off = [0.0; 2];
    for (channels, wanted) in [
        (r#""center""#, [off, off, [0.25, 0.25], off, off, off]),
        (
            r#"["surround_left", "lfe"]"#,
            [off, off, off, [0.0, 0.25], [0.25, 0.0], off],
        ),
    ] {
        let audio = format!(r#", "audio": {{"channels": {channels}}}"#);
        let timeline = load(&dir, "picked", "", &track("s", &audio));
        let found = heard(&pull(&timeline, 0), &tones);
        for ((hz, found), wanted) in tones.iter().zip(&found).zip(wanted) {
            near(
                found[0],
                wanted[0],
                &format!("{channels}: {hz} Hz on the left"),
            );
            near(
                found[1],
                wanted[1],
                &format!("{channels}: {hz} Hz on the right"),
            );
        }
    }
}

#[test]
fn a_recorder_file_plays_the_microphone_picked_by_number() {
    let dir = workspace("channels-recorder");
    // Four microphones, each on its own channel, the layout unnamed.
    let tones = [220.0, 330.0, 440.0, 550.0];
    wav(&dir.join("r.wav"), 1.0, 4, None, |c, t| {
        tone(tones[c as usize], 0.25, t)
    });
    let audio = dukcut_media::probe(dir.join("r.wav"))
        .unwrap()
        .audio
        .unwrap();
    assert_eq!((audio.channels, audio.layout), (4, None));

    // Every microphone at once, which check warns about.
    let timeline = load(&dir, "all", "", &track("r", ""));
    assert_eq!(codes(&timeline), ["unnamed_channels"]);

    // The lavalier on 1, on both sides; then 2 and 4 as a pair.
    for (channels, wanted) in [
        ("1", [[0.25, 0.25], [0.0; 2], [0.0; 2], [0.0; 2]]),
        ("[2, 4]", [[0.0; 2], [0.25, 0.0], [0.0; 2], [0.0, 0.25]]),
    ] {
        let audio = format!(r#", "audio": {{"channels": {channels}}}"#);
        let timeline = load(&dir, "picked", "", &track("r", &audio));
        assert!(codes(&timeline).is_empty(), "{channels}");
        let found = heard(&pull(&timeline, 0), &tones);
        for (index, (found, wanted)) in found.iter().zip(wanted).enumerate() {
            near(
                found[0],
                wanted[0],
                &format!("{channels}: mic {} left", index + 1),
            );
            near(
                found[1],
                wanted[1],
                &format!("{channels}: mic {} right", index + 1),
            );
        }
    }
    // No such channel, and no names to pick by in a layout the file does
    // not name.
    for channels in ["5", r#""center""#] {
        let audio = format!(r#", "audio": {{"channels": {channels}}}"#);
        assert_eq!(
            refused(&dir, "wrong", &track("r", &audio)),
            ["unknown_channel"]
        );
    }
}

#[test]
fn a_clip_plays_the_audio_stream_it_names() {
    let dir = workspace("channels-streams");
    // A screen recording's desktop sound in stream 1 and its microphone,
    // mono, in stream 2.
    let length = RATE as usize;
    let desktop: Vec<f32> = (0..length * 2)
        .map(|n| tone(300.0, 0.25, (n / 2) as f64 / RATE as f64) as f32)
        .collect();
    let mic: Vec<f32> = (0..length)
        .map(|n| tone(700.0, 0.25, n as f64 / RATE as f64) as f32)
        .collect();
    dukcut_media::testing::write_audio_streams(&dir.join("o.mkv"), RATE, &[(2, desktop), (1, mic)])
        .unwrap();
    let info = dukcut_media::probe(dir.join("o.mkv")).unwrap();
    let found: Vec<(u32, u32)> = (info.audio_streams.iter())
        .map(|stream| (stream.stream, stream.channels))
        .collect();
    assert_eq!(found, [(1, 2), (2, 1)]);

    let timeline = load(&dir, "main", "", &track("o", ""));
    assert_eq!(codes(&timeline), ["unchosen_stream"]);
    let main = heard(&pull(&timeline, 0), &[300.0, 700.0]);
    near(main[0][0], 0.25, "the desktop sound");
    near(main[1][0], 0.0, "the microphone");

    // Mono plays on both sides at -3 dB, as FFmpeg places it; one of its
    // channels picked plays at its level.
    let level = 0.25 * std::f64::consts::FRAC_1_SQRT_2;
    for (audio, wanted) in [
        (r#"{"stream": 2}"#, level),
        (r#"{"stream": 2, "channels": 1}"#, 0.25),
    ] {
        let timeline = load(
            &dir,
            "mic",
            "",
            &track("o", &format!(r#", "audio": {audio}"#)),
        );
        assert!(codes(&timeline).is_empty());
        let mic = heard(&pull(&timeline, 0), &[300.0, 700.0]);
        near(mic[0][0], 0.0, "the desktop sound");
        near(mic[1][0], wanted, &format!("{audio}: the microphone, left"));
        near(
            mic[1][1],
            wanted,
            &format!("{audio}: the microphone, right"),
        );
    }
    assert_eq!(
        refused(&dir, "none", &track("o", r#", "audio": {"stream": 3}"#)),
        ["unknown_stream"]
    );
}

#[test]
fn a_mono_output_sums_the_mix_at_half_and_limits_after() {
    let dir = workspace("channels-mono");
    // A tone only on the left, and another centred, quiet enough together
    // for the limiter to leave them be; then a loud centred one it holds.
    common::media::wav(&dir.join("l.wav"), 1.0, |t| tone(200.0, 0.4, t), |_| 0.0);
    common::media::wav(
        &dir.join("c.wav"),
        1.0,
        |t| tone(500.0, 0.2, t),
        |t| tone(500.0, 0.2, t),
    );
    common::media::wav(
        &dir.join("x.wav"),
        1.0,
        |t| tone(300.0, 0.9, t),
        |t| tone(300.0, 0.9, t),
    );
    let tracks = r#"
        {"id": "l", "kind": "audio", "clips": [{"id": "l", "asset": "l", "start": 0, "duration": 1}]},
        {"id": "c", "kind": "audio", "clips": [{"id": "c", "asset": "c", "start": 0, "duration": 1},
                                               {"id": "x", "asset": "x", "start": 1, "duration": 1}]}"#;
    let output = r#", "channels": "mono", "limiter": {"ceiling_db": -6}"#;
    let timeline = load(&dir, "mono", output, tracks);
    let mix = pull(&timeline, 0);
    // The same on both sides: what is delivered.
    assert!(mix.chunks(2).all(|pair| pair[0] == pair[1]));
    // Hard left at half (-6 dB), centred at its level.
    near(component(&mix, 0, 200.0, 0.1, 0.9), 0.2, "the left tone");
    near(component(&mix, 0, 500.0, 0.1, 0.9), 0.2, "the centred tone");
    let ceiling = 10f32.powf(-6.0 / 20.0);
    let peak = mix.iter().fold(0f32, |peak, s| peak.max(s.abs()));
    assert!(peak <= ceiling + 1e-4, "peak {peak}, ceiling {ceiling}");
    // A range sounds as the same stretch of the whole.
    let from = timeline.fps.frame_time(37).sample_index(RATE);
    assert!(pull(&timeline, from) == mix[2 * from as usize..]);

    // One channel in every file, whichever way it is written.
    let rendered = dir.join("mono.wav");
    for name in ["mono.wav", "mono.flac", "mono.mp4"] {
        let path = dir.join(name);
        dukcut_engine::render(&timeline, &path, &Default::default()).unwrap();
        let audio = dukcut_media::probe(&path).unwrap().audio.unwrap();
        assert_eq!(
            (audio.channels, audio.layout.as_deref()),
            (1, Some("mono")),
            "{name}"
        );
    }
    // The file holds the mix, left of each pair (24-bit, so to 1e-6).
    let mut reader =
        dukcut_media::AudioReader::open(&rendered, RATE, dukcut_core::Time::ZERO).unwrap();
    let mut file = vec![0f32; mix.len()];
    reader.read(&mut file).unwrap();
    // A mono file reads back on both sides at -3 dB.
    let back = std::f64::consts::FRAC_1_SQRT_2 as f32;
    let off = (mix.iter().zip(&file)).fold(0f32, |most, (m, f)| most.max((m * back - f).abs()));
    assert!(off < 1e-5, "the file is {off} off the mix");

    // Loudness is measured on the one channel: as a stereo mix with that
    // channel on the left and nothing on the right.
    common::media::wav(&dir.join("l2.wav"), 1.0, |t| tone(200.0, 0.2, t), |_| 0.0);
    common::media::wav(&dir.join("c2.wav"), 1.0, |t| tone(500.0, 0.2, t), |_| 0.0);
    common::media::wav(&dir.join("x2.wav"), 1.0, |t| tone(300.0, 0.9, t), |_| 0.0);
    let left = load(
        &dir,
        "left",
        "",
        &tracks
            .replace(r#""asset": "l""#, r#""asset": "l2""#)
            .replace(r#""asset": "c""#, r#""asset": "c2""#)
            .replace(r#""asset": "x""#, r#""asset": "x2""#),
    );
    let measure = |timeline: &Timeline| dukcut_engine::mix::measure(timeline).unwrap().unwrap();
    let (mono, left) = (measure(&timeline), measure(&left));
    assert!(
        (mono - left).abs() < 0.01,
        "mono {mono} LUFS, the left alone {left} LUFS"
    );
}
