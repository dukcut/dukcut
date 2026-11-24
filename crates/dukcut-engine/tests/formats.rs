//! Output formats: every codec and container, audio-only files and GIF.
//!
//! Each test renders a second of a solid color over a tone and reads the file
//! back. A color that comes back as itself rules out range and matrix
//! mistakes. Codecs that depend on how FFmpeg was built are skipped, saying
//! so, when this build lacks their encoder.

use std::path::{Path, PathBuf};

use dukcut_core::{FrameRate, Time, Timeline};
use dukcut_engine::mix::Master;
use dukcut_engine::{EncodeOptions, ProresProfile, RenderOptions, RenderStats, VideoCodec};
use dukcut_media::{AudioReader, VideoReader, pcm24};
use dukcut_render::cpu::rgb_to_yuv709;

mod common;

use common::{RATE, make_source, workspace};

const COLOR: [u8; 3] = [0x33, 0x66, 0xcc];

/// One second of `COLOR` over a tone, with a limiter and a loudness target
/// so the mix is more than a copy of the source.
fn project(name: &str) -> (PathBuf, Timeline) {
    let dir = workspace(name);
    make_source(&dir.join("a.mp4"), 30, 60, 20, 1);
    std::fs::write(
        dir.join("project.json"),
        r##"{
            "version": 1,
            "output": {"width": 320, "height": 180, "fps": 30, "loudness": -16, "limiter": {}},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [
                {"id": "v", "kind": "video", "clips": [
                    {"id": "card", "start": 0, "duration": 1, "shape": {"size": [1, 1], "color": "#3366cc"}}]},
                {"id": "m", "kind": "audio", "clips": [
                    {"id": "tone", "asset": "a", "start": 0, "in": 0.2, "duration": 1, "fade_out": 0.3}]}
            ]
        }"##,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    (dir, timeline)
}

fn render(timeline: &Timeline, output: &Path, encode: EncodeOptions) -> RenderStats {
    dukcut_engine::render(
        timeline,
        output,
        &RenderOptions {
            encode,
            ..Default::default()
        },
    )
    .unwrap()
}

fn fast(codec: VideoCodec) -> EncodeOptions {
    EncodeOptions {
        codec: Some(codec),
        preset: Some("ultrafast".into()),
        ..Default::default()
    }
}

/// Whether this build can encode `codec`; prints why a test does nothing if not.
fn available(codec: VideoCodec) -> bool {
    let found = codec.encoder().is_some();
    if !found {
        eprintln!("SKIPPED: this FFmpeg build has no {codec} encoder");
    }
    found
}

fn count_frames(path: &Path) -> usize {
    let mut reader = VideoReader::open(path).unwrap();
    let mut count = 0;
    while reader.next_frame().unwrap().is_some() {
        count += 1;
    }
    count
}

/// Y, U and V at the middle of the picture at `time`.
fn yuv_at(path: &Path, time: f64) -> [i32; 3] {
    let mut reader = VideoReader::open(path).unwrap();
    let picture = reader.frame_at(Time::from_secs_f64(time)).unwrap();
    let (x, y) = (picture.width() as usize / 2, picture.height() as usize / 2);
    [
        picture.data(0)[y * picture.stride(0) + x] as i32,
        picture.data(1)[y / 2 * picture.stride(1) + x / 2] as i32,
        picture.data(2)[y / 2 * picture.stride(2) + x / 2] as i32,
    ]
}

fn rms(path: &Path, from: f64, seconds: f64) -> f32 {
    let mut reader = AudioReader::open(path, RATE, Time::from_secs_f64(from)).unwrap();
    let mut samples = vec![0f32; (seconds * RATE as f64) as usize * 2];
    let read = reader.read(&mut samples).unwrap();
    assert_eq!(read * 2, samples.len(), "audio ends early");
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Renders the test project to `file` and checks what comes back.
fn check_video(
    name: &str,
    file: &str,
    encode: EncodeOptions,
    codec: &str,
    pixel_format: &str,
    audio: &str,
) {
    let (dir, timeline) = project(name);
    let output = dir.join(file);
    let stats = render(&timeline, &output, encode);
    assert_eq!((stats.frames, stats.copied, stats.cached), (30, 0, 0));

    let info = dukcut_media::probe(&output).unwrap();
    let video = info.video.unwrap();
    assert_eq!(video.codec, codec);
    assert_eq!(video.pixel_format, pixel_format);
    assert_eq!((video.width, video.height), (320, 180));
    assert!(
        video.fps.is_same_rate(FrameRate::new(30, 1)),
        "{}",
        video.fps
    );
    assert!(
        (info.duration.as_secs_f64() - 1.0).abs() < 0.03,
        "duration {}",
        info.duration
    );
    let sound = info.audio.unwrap();
    assert_eq!(
        (sound.codec.as_str(), sound.sample_rate, sound.channels),
        (audio, RATE, 2)
    );
    assert_eq!(count_frames(&output), 30);

    let expected = rgb_to_yuv709(COLOR).map(|v| v as i32);
    for time in [0.0, 0.5, 0.96] {
        let found = yuv_at(&output, time);
        assert!(
            found.iter().zip(expected).all(|(f, e)| (f - e).abs() <= 3),
            "{file} at {time}s: YUV {found:?}, expected {expected:?}"
        );
    }
    // What the WAV render (exactly the mix) measures here.
    let level = rms(&output, 0.1, 0.5);
    assert!((level - 0.127).abs() < 0.01, "{file}: RMS {level}");
}

#[test]
fn h264_in_mp4_mov_and_mkv() {
    for file in ["out.mp4", "out.mov", "out.mkv"] {
        check_video(
            "h264",
            file,
            fast(VideoCodec::H264),
            "h264",
            "yuv420p",
            "aac",
        );
    }
}

#[test]
fn hevc() {
    if available(VideoCodec::Hevc) {
        for file in ["out.mp4", "out.mov", "out.mkv"] {
            check_video(
                "hevc",
                file,
                fast(VideoCodec::Hevc),
                "hevc",
                "yuv420p",
                "aac",
            );
        }
    }
}

#[test]
fn prores_is_422_10_bit_with_pcm_sound() {
    for profile in [ProresProfile::Proxy, ProresProfile::Hq] {
        let encode = EncodeOptions {
            codec: Some(VideoCodec::ProRes),
            profile: Some(profile),
            ..Default::default()
        };
        check_video(
            "prores",
            "out.mov",
            encode,
            "prores",
            "yuv422p10le",
            "pcm_s24le",
        );
    }
    // In Matroska ProRes keeps AAC like the other codecs.
    let encode = EncodeOptions {
        codec: Some(VideoCodec::ProRes),
        ..Default::default()
    };
    check_video(
        "prores-mkv",
        "out.mkv",
        encode,
        "prores",
        "yuv422p10le",
        "aac",
    );
}

#[test]
fn vp9_in_webm() {
    if !available(VideoCodec::Vp9) {
        return;
    }
    let webm_audio = match dukcut_media::AudioCodec::Opus.encoder() {
        Some(_) => "opus",
        None => "vorbis",
    };
    // VP9 is the default for .webm.
    check_video(
        "vp9",
        "out.webm",
        EncodeOptions::default(),
        "vp9",
        "yuv420p",
        webm_audio,
    );
    check_video(
        "vp9",
        "out.mkv",
        fast(VideoCodec::Vp9),
        "vp9",
        "yuv420p",
        "aac",
    );
}

#[test]
fn av1() {
    if !available(VideoCodec::Av1) {
        return;
    }
    let encode = || EncodeOptions {
        codec: Some(VideoCodec::Av1),
        preset: Some("ultrafast".into()),
        ..Default::default()
    };
    check_video("av1", "out.mp4", encode(), "av1", "yuv420p", "aac");
    if dukcut_media::AudioCodec::Opus.encoder().is_some() {
        check_video("av1", "out.webm", encode(), "av1", "yuv420p", "opus");
    }
}

#[test]
fn gif_is_smaller_and_slower_and_keeps_its_colors() {
    let (dir, timeline) = project("gif");
    let output = dir.join("out.gif");
    // By default: the project's width (below 480) at 15 frames per second.
    render(&timeline, &output, EncodeOptions::default());
    let info = dukcut_media::probe(&output).unwrap();
    let video = info.video.unwrap();
    assert_eq!(
        (video.codec.as_str(), video.width, video.height),
        ("gif", 320, 180)
    );
    assert!(info.audio.is_none());
    assert!(
        (info.duration.as_secs_f64() - 1.0).abs() < 0.03,
        "duration {}",
        info.duration
    );
    assert_eq!(count_frames(&output), 15);

    // FFmpeg decodes GIF to RGB, and turns that into YUV with BT.601.
    let [r, g, b] = COLOR.map(|c| c as f32);
    let y = 16.0 + (65.481 * r + 128.553 * g + 24.966 * b) / 255.0;
    let u = 128.0 + (-37.797 * r - 74.203 * g + 112.0 * b) / 255.0;
    let v = 128.0 + (112.0 * r - 93.786 * g - 18.214 * b) / 255.0;
    let expected = [y, u, v].map(|c| c.round() as i32);
    let found = yuv_at(&output, 0.5);
    assert!(
        found.iter().zip(expected).all(|(f, e)| (f - e).abs() <= 3),
        "YUV {found:?}, expected {expected:?}"
    );

    let small = dir.join("small.gif");
    let stats = dukcut_engine::render(
        &timeline,
        &small,
        &RenderOptions {
            encode: EncodeOptions {
                width: Some(160),
                fps: Some(FrameRate::new(10, 1)),
                ..Default::default()
            },
            frames: Some(6..30),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(stats.frames, 24);
    let video = dukcut_media::probe(&small).unwrap().video.unwrap();
    assert_eq!((video.width, video.height), (160, 90));
    // 0.8 s at 10 frames per second.
    assert_eq!(count_frames(&small), 8);
}

/// What 24-bit PCM makes of the mix, read back as floats.
fn quantized(samples: &[f32]) -> Vec<f32> {
    samples
        .iter()
        .map(|s| pcm24(*s) as f32 / 2f32.powi(31))
        .collect()
}

/// Every sample of a lossless file, as floats.
fn read_all(path: &Path) -> Vec<f32> {
    let mut reader = AudioReader::open(path, RATE, Time::ZERO).unwrap();
    let mut out = Vec::new();
    let mut buffer = vec![0f32; 4096];
    loop {
        let read = reader.read(&mut buffer).unwrap();
        out.extend_from_slice(&buffer[..read * 2]);
        if read * 2 < buffer.len() {
            return out;
        }
    }
}

#[test]
fn audio_only_files_hold_exactly_the_mix() {
    let (dir, timeline) = project("audio");
    for (range, file) in [
        (0..30, "mix.wav"),
        (0..30, "mix.flac"),
        (9..23, "part.wav"),
        (9..23, "part.flac"),
    ] {
        let output = dir.join(file);
        let stats = dukcut_engine::render(
            &timeline,
            &output,
            &RenderOptions {
                frames: Some(range.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(stats.frames, range.end - range.start);
        let info = dukcut_media::probe(&output).unwrap();
        assert!(info.video.is_none());
        let sound = info.audio.unwrap();
        assert_eq!((sound.sample_rate, sound.channels), (RATE, 2));

        // What a video render of the same range mixes, frame by frame.
        let mut master = Master::new(&timeline).unwrap();
        let mut expected = Vec::new();
        for frame in range {
            expected.extend_from_slice(master.mix(frame).unwrap());
        }
        let found = read_all(&output);
        assert_eq!(found.len(), expected.len(), "{file}: sample count");
        assert!(
            found == quantized(&expected),
            "{file}: samples differ from the mix"
        );
    }

    // Lossy ones: right codec, length and level.
    for (file, codec) in [
        ("mix.m4a", dukcut_media::AudioCodec::Aac),
        ("mix.mp3", dukcut_media::AudioCodec::Mp3),
        ("mix.opus", dukcut_media::AudioCodec::Opus),
        ("mix.ogg", dukcut_media::AudioCodec::Vorbis),
    ] {
        if codec.encoder().is_none() {
            eprintln!("SKIPPED: this FFmpeg build has no {} encoder", codec.name());
            continue;
        }
        let output = dir.join(file);
        render(&timeline, &output, EncodeOptions::default());
        let info = dukcut_media::probe(&output).unwrap();
        let sound = info.audio.unwrap();
        assert_eq!((sound.codec.as_str(), sound.channels), (codec.name(), 2));
        assert!(
            (info.duration.as_secs_f64() - 1.0).abs() < 0.06,
            "{file}: duration {}",
            info.duration
        );
        let level = rms(&output, 0.1, 0.5);
        assert!((level - 0.127).abs() < 0.01, "{file}: RMS {level}");
    }
}

#[test]
fn audio_only_needs_sound() {
    let dir = workspace("silent");
    std::fs::write(
        dir.join("project.json"),
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "c", "start": 0, "duration": 1, "shape": {"size": [1, 1]}}]}]}"#,
    )
    .unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let error = dukcut_engine::render(&timeline, &dir.join("mix.wav"), &Default::default())
        .unwrap_err()
        .to_string();
    assert!(error.contains("no sound"), "{error}");
    assert!(!dir.join("mix.wav").exists());
}

#[test]
fn impossible_combinations_are_refused_up_front() {
    let refused = |file: &str, encode: EncodeOptions| {
        dukcut_engine::output_format(Path::new(file), &encode)
            .unwrap_err()
            .to_string()
    };
    let codec = |codec| EncodeOptions {
        codec: Some(codec),
        ..Default::default()
    };
    assert!(refused("a.mp4", codec(VideoCodec::Vp9)).contains("use .mkv or .webm"));
    assert!(refused("a.webm", codec(VideoCodec::ProRes)).contains("use .mov or .mkv"));
    assert!(refused("a.mp4", codec(VideoCodec::Gif)).contains("use .gif"));
    assert!(refused("a.wav", codec(VideoCodec::H264)).contains("only sound"));
    let prores_crf = EncodeOptions {
        crf: Some(18),
        ..codec(VideoCodec::ProRes)
    };
    assert!(refused("a.mov", prores_crf).contains("--profile"));
    let width = EncodeOptions {
        width: Some(100),
        ..Default::default()
    };
    assert!(refused("a.mp4", width).contains("GIF"));
    let preset = EncodeOptions {
        preset: Some("quick".into()),
        ..Default::default()
    };
    assert!(refused("a.mp4", preset).contains("ultrafast"));
    let crf = EncodeOptions {
        crf: Some(60),
        ..Default::default()
    };
    assert!(refused("a.mp4", crf).contains("0 to 51"));
    let profile = EncodeOptions {
        profile: Some(ProresProfile::Lt),
        ..Default::default()
    };
    assert!(refused("a.mp4", profile).contains("ProRes"));

    // A codec this build lacks names the ones it has.
    for codec in [VideoCodec::Hevc, VideoCodec::Vp9, VideoCodec::Av1] {
        if codec.encoder().is_none() {
            let file = if codec == VideoCodec::Vp9 {
                "a.webm"
            } else {
                "a.mkv"
            };
            let error = refused(
                file,
                EncodeOptions {
                    codec: Some(codec),
                    ..Default::default()
                },
            );
            assert!(error.contains("it can write video: h264"), "{error}");
        }
    }
}

#[test]
fn pieces_of_different_codecs_never_mix() {
    let (dir, timeline) = project("codecs-cache");
    let options = |codec| RenderOptions {
        encode: fast(codec),
        cache: Some(dir.join("cache")),
        reencode_all: true,
        ..Default::default()
    };
    let other = match VideoCodec::Hevc.encoder() {
        Some(_) => VideoCodec::Hevc,
        None => VideoCodec::ProRes,
    };
    let codec_of = |path: &Path| dukcut_media::probe(path).unwrap().video.unwrap().codec;
    let first = dir.join("first.mov");
    let second = dir.join("second.mov");
    let third = dir.join("third.mov");

    let stats = dukcut_engine::render(&timeline, &first, &options(VideoCodec::H264)).unwrap();
    assert_eq!(stats.cached, 0);
    let pieces = std::fs::read_dir(dir.join("cache")).unwrap().count();
    let mut encode = options(other);
    if other == VideoCodec::ProRes {
        encode.encode.preset = None;
    }
    let stats = dukcut_engine::render(&timeline, &second, &encode).unwrap();
    assert_eq!(stats.cached, 0, "{other} reused H.264 pieces");
    let stats = dukcut_engine::render(&timeline, &third, &options(VideoCodec::H264)).unwrap();
    assert_eq!(
        stats.cached, 30,
        "the second H.264 render comes from the cache"
    );
    assert_eq!(
        std::fs::read_dir(dir.join("cache")).unwrap().count(),
        pieces
    );

    assert_eq!(codec_of(&first), "h264");
    assert_eq!(codec_of(&second), other.name());
    assert_eq!(codec_of(&third), "h264");
    for path in [&first, &second, &third] {
        assert_eq!(count_frames(path), 30);
    }
}
