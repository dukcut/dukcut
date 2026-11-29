//! Source colour: every kind of source arrives in the working space
//! (BT.709, limited range, 8-bit SDR) with the same numbers for the same
//! colour.
//!
//! Each source is a grid of eight flat patches of known R'G'B', written in
//! the source's own matrix, range and bit depth (or, for HDR, as display
//! light coded with PQ or HLG). Sources whose encoder this FFmpeg build
//! lacks are skipped, saying so.

use std::path::{Path, PathBuf};

use dukcut_core::Time;
use dukcut_engine::RenderOptions;
use dukcut_media::testing::{Tags, Video, write_video};
use dukcut_media::{VideoFrame, VideoReader, alpha_plane};
use dukcut_render::cpu::rgb_to_yuv709;

use crate::common;

use common::{options, workspace};

/// Two rows of four.
const PATCHES: [[u8; 3]; 8] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [128, 128, 128],
    [255, 255, 255],
    [0, 0, 0],
    [204, 51, 51],
    [51, 153, 204],
];

/// SDR code values get rounded twice (writing, then converting).
const TOLERANCE: i32 = 1;

fn patch_of(x: u32, y: u32, (width, height): (u32, u32)) -> usize {
    (y * 2 / height * 4 + x * 4 / width) as usize
}

/// How a source codes R'G'B' as Y'CbCr.
#[derive(Clone, Copy)]
struct Coding {
    kr: f64,
    kb: f64,
    full: bool,
    bits: u32,
}

const BT601: (f64, f64) = (0.299, 0.114);
const BT709: (f64, f64) = (0.2126, 0.0722);
const BT2020: (f64, f64) = (0.2627, 0.0593);

impl Coding {
    fn new((kr, kb): (f64, f64), full: bool, bits: u32) -> Self {
        Coding { kr, kb, full, bits }
    }

    /// R'G'B' in [0, 1] to code values.
    fn code(&self, [r, g, b]: [f64; 3]) -> [u16; 3] {
        let y = self.kr * r + (1.0 - self.kr - self.kb) * g + self.kb * b;
        let (cb, cr) = (
            (b - y) / (2.0 * (1.0 - self.kb)),
            (r - y) / (2.0 * (1.0 - self.kr)),
        );
        let unit = (1 << (self.bits - 8)) as f64;
        let max = ((1 << self.bits) - 1) as f64;
        let (y_offset, y_scale, c_scale) = match self.full {
            true => (0.0, max, max),
            false => (16.0 * unit, 219.0 * unit, 224.0 * unit),
        };
        let q = |v: f64| v.round().clamp(0.0, max) as u16;
        [
            q(y_offset + y_scale * y),
            q(128.0 * unit + c_scale * cb),
            q(128.0 * unit + c_scale * cr),
        ]
    }
}

/// Fills a planar 4:2:0 frame with patches of the given code values.
fn fill_yuv(frame: &mut VideoFrame, codes: &[[u16; 3]; 8], bits: u32) {
    let size = (frame.width(), frame.height());
    for (plane, shift) in [(0, 0), (1, 1), (2, 1)] {
        let (width, height) = (frame.plane_width(plane), frame.plane_height(plane));
        let stride = frame.stride(plane);
        let data = frame.data_mut(plane);
        for y in 0..height {
            for x in 0..width {
                let value = codes[patch_of(x << shift, y << shift, size)][plane];
                let at = y as usize * stride;
                if bits > 8 {
                    let at = at + x as usize * 2;
                    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
                } else {
                    data[at + x as usize] = value as u8;
                }
            }
        }
    }
}

/// Fills a packed RGB or RGBA frame; `alpha` is written when there are four channels.
fn fill_rgb(frame: &mut VideoFrame, channels: usize, alpha: u8) {
    let size = (frame.width(), frame.height());
    let stride = frame.stride(0);
    let data = frame.data_mut(0);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let at = y as usize * stride + x as usize * channels;
            data[at..at + 3].copy_from_slice(&PATCHES[patch_of(x, y, size)]);
            if channels == 4 {
                data[at + 3] = alpha;
            }
        }
    }
}

fn unit(rgb: [u8; 3]) -> [f64; 3] {
    rgb.map(|c| c as f64 / 255.0)
}

/// The Y'CbCr at the centre of each patch of the first frame.
fn read_patches(path: &Path) -> Vec<[i32; 3]> {
    let mut reader = VideoReader::open(path).unwrap();
    let frame = reader.frame_at(Time::ZERO).unwrap();
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    (0..8)
        .map(|i| {
            let (x, y) = (
                (i % 4) * width / 4 + width / 8,
                (i / 4) * height / 2 + height / 4,
            );
            [
                frame.data(0)[y * frame.stride(0) + x] as i32,
                frame.data(1)[y / 2 * frame.stride(1) + x / 2] as i32,
                frame.data(2)[y / 2 * frame.stride(2) + x / 2] as i32,
            ]
        })
        .collect()
}

fn differences(got: &[[i32; 3]], expected: &[[i32; 3]], tolerance: i32) -> Option<String> {
    let worst = got
        .iter()
        .zip(expected)
        .flat_map(|(g, e)| g.iter().zip(e).map(|(a, b)| (a - b).abs()))
        .max()
        .unwrap();
    (worst > tolerance).then(|| format!("off by {worst}: got {got:?}, expected {expected:?}"))
}

fn sdr_expected() -> Vec<[i32; 3]> {
    PATCHES
        .iter()
        .map(|&rgb| rgb_to_yuv709(rgb).map(|c| c as i32))
        .collect()
}

/// A Y'CbCr source of the patches.
fn yuv_source(
    path: &Path,
    encoder: &str,
    format: &str,
    (width, height): (u32, u32),
    coding: Coding,
    tags: Tags,
) -> bool {
    let codes: [[u16; 3]; 8] = PATCHES.map(|rgb| coding.code(unit(rgb)));
    let video = Video {
        encoder,
        format,
        width,
        height,
        frames: 3,
        gop: 1,
        tags,
    };
    let written = write_video(path, &video, |_, frame| {
        fill_yuv(frame, &codes, coding.bits)
    })
    .unwrap();
    if !written {
        eprintln!(
            "skipping {}: this FFmpeg has no {encoder} encoder",
            path.display()
        );
    }
    written
}

const fn tags<'a>(
    matrix: Option<&'a str>,
    range: Option<&'a str>,
    primaries: Option<&'a str>,
    transfer: Option<&'a str>,
) -> Tags<'a> {
    Tags {
        matrix,
        range,
        primaries,
        transfer,
    }
}

const UNTAGGED: Tags = tags(None, None, None, None);
const SD: (u32, u32) = (640, 480);
const HD: (u32, u32) = (1280, 720);

#[test]
fn every_kind_of_sdr_source_gives_the_same_numbers() {
    let dir = workspace("color-sdr");
    let expected = sdr_expected();
    let mut failures = Vec::new();
    let mut check = |name: &str, path: PathBuf, written: bool| {
        if written && let Some(problem) = differences(&read_patches(&path), &expected, TOLERANCE) {
            failures.push(format!("{name}: {problem}"));
        }
    };

    for (name, channels) in [("rgb24", 3), ("rgba", 4)] {
        let path = dir.join(format!("{name}.png"));
        let video = Video {
            encoder: "png",
            format: name,
            width: 320,
            height: 180,
            frames: 1,
            gop: 1,
            tags: UNTAGGED,
        };
        let written =
            write_video(&path, &video, |_, frame| fill_rgb(frame, channels, 255)).unwrap();
        check(name, path, written);
    }

    let cases = [
        (
            "BT.601 limited, tagged",
            "yuv420p",
            (320, 240),
            Coding::new(BT601, false, 8),
            tags(
                Some("smpte170m"),
                Some("tv"),
                Some("smpte170m"),
                Some("smpte170m"),
            ),
        ),
        (
            "BT.601 limited, untagged SD",
            "yuv420p",
            SD,
            Coding::new(BT601, false, 8),
            UNTAGGED,
        ),
        (
            "BT.709 limited, untagged HD",
            "yuv420p",
            HD,
            Coding::new(BT709, false, 8),
            UNTAGGED,
        ),
        (
            "BT.709 limited, tagged",
            "yuv420p",
            (320, 180),
            Coding::new(BT709, false, 8),
            tags(Some("bt709"), Some("tv"), Some("bt709"), Some("bt709")),
        ),
        (
            "BT.709 full range",
            "yuv420p",
            (320, 180),
            Coding::new(BT709, true, 8),
            tags(Some("bt709"), Some("pc"), None, None),
        ),
        (
            "BT.601 full range",
            "yuv420p",
            (320, 180),
            Coding::new(BT601, true, 8),
            tags(Some("smpte170m"), Some("pc"), None, None),
        ),
        (
            "10-bit BT.709 limited",
            "yuv420p10le",
            (320, 180),
            Coding::new(BT709, false, 10),
            tags(Some("bt709"), Some("tv"), Some("bt709"), Some("bt709")),
        ),
    ];
    for (n, (name, format, size, coding, tags)) in cases.into_iter().enumerate() {
        let path = dir.join(format!("{n}.mkv"));
        let written = yuv_source(&path, "ffv1", format, size, coding, tags);
        check(name, path, written);
    }

    // What phones and webcams write: yuvj420p, full range by its format alone.
    let path = dir.join("yuvj.mp4");
    let written = yuv_source(
        &path,
        "libx264",
        "yuvj420p",
        (320, 180),
        Coding::new(BT601, true, 8),
        tags(Some("smpte170m"), None, None, None),
    );
    check("yuvj420p, BT.601", path, written);

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// PQ code of display light in cd/m².
fn pq(nits: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let y = (nits.max(0.0) / 10000.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
}

/// HLG code of display light in cd/m² on a 1000 cd/m² display (inverse
/// BT.2100 OOTF, then OETF).
fn hlg(nits: [f64; 3]) -> [f64; 3] {
    let (a, b, c) = (0.178_832_77, 0.284_668_92, 0.559_910_73);
    let light = nits.map(|n| n.max(0.0) / 1000.0);
    let display = 0.2627 * light[0] + 0.6780 * light[1] + 0.0593 * light[2];
    if display <= 0.0 {
        return [0.0; 3];
    }
    let scene = display.powf(1.0 / 1.2);
    light.map(|l| {
        let e = (l / scene.powf(0.2)).clamp(0.0, 1.0);
        match e <= 1.0 / 12.0 {
            true => (3.0 * e).sqrt(),
            false => a * (12.0 * e - b).ln() + c,
        }
    })
}

/// HDR patches: R'G'B' through a gamma of 2.4 times a peak in cd/m², so
/// SDR white is 100 cd/m². No component is near black, where the curve back
/// to SDR is so steep that the rounding of 10-bit input would dominate.
const HDR_PATCHES: [([u8; 3], f64); 8] = [
    ([204, 51, 51], 100.0),
    ([51, 204, 51], 100.0),
    ([51, 51, 204], 100.0),
    ([128, 128, 128], 100.0),
    ([255, 255, 255], 100.0),
    ([0, 0, 0], 100.0),
    ([255, 255, 255], 1000.0),
    ([204, 102, 51], 400.0),
];

/// The patches as BT.2020 display light in cd/m².
fn hdr_light() -> Vec<[f64; 3]> {
    const TO_2020: [[f64; 3]; 3] = [
        [0.6274, 0.3293, 0.0433],
        [0.0691, 0.9195, 0.0114],
        [0.0164, 0.0880, 0.8956],
    ];
    HDR_PATCHES
        .iter()
        .map(|&(rgb, peak)| {
            let light = unit(rgb).map(|v| v.powf(2.4) * peak);
            TO_2020.map(|row| row[0] * light[0] + row[1] * light[1] + row[2] * light[2])
        })
        .collect()
}

/// What FFmpeg 6.1 makes of the PQ source this test writes, with
/// `zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0:peak=10,zscale=t=bt709:m=bt709:r=tv`.
/// The HLG source must give the same, since it holds the same light.
const TONE_MAPPED: [[i32; 3]; 8] = [
    [62, 118, 171],
    [105, 95, 89],
    [50, 171, 124],
    [89, 128, 128],
    [151, 128, 128],
    [16, 128, 128],
    [235, 128, 128],
    [117, 96, 174],
];

#[test]
fn hdr_is_tone_mapped_to_sdr() {
    let dir = workspace("color-hdr");
    let coding = Coding::new(BT2020, false, 10);
    let light = hdr_light();
    let sources: [(&str, &str, Vec<[f64; 3]>); 2] = [
        ("pq", "smpte2084", light.iter().map(|l| l.map(pq)).collect()),
        (
            "hlg",
            "arib-std-b67",
            light.iter().map(|&l| hlg(l)).collect(),
        ),
    ];
    for (name, transfer, signal) in sources {
        let path = dir.join(format!("{name}.mkv"));
        let codes: [[u16; 3]; 8] = std::array::from_fn(|i| coding.code(signal[i]));
        let video = Video {
            encoder: "ffv1",
            format: "yuv420p10le",
            width: 320,
            height: 180,
            frames: 3,
            gop: 1,
            tags: tags(Some("bt2020nc"), Some("tv"), Some("bt2020"), Some(transfer)),
        };
        if !write_video(&path, &video, |_, frame| fill_yuv(frame, &codes, 10)).unwrap() {
            eprintln!("skipping HDR: this FFmpeg has no ffv1 encoder");
            return;
        }
        if let Some(problem) = differences(&read_patches(&path), &TONE_MAPPED, 2) {
            panic!("{name}: {problem}");
        }
        let color = dukcut_media::probe(&path).unwrap().video.unwrap().color;
        assert_eq!(color.hdr.as_deref(), Some(name));
        assert_eq!((color.primaries.as_str(), color.bit_depth), ("bt2020", 10));
    }
}

#[test]
fn transparency_survives_conversion() {
    let dir = workspace("color-alpha");
    let path = dir.join("logo.png");
    let video = Video {
        encoder: "png",
        format: "rgba",
        width: 320,
        height: 180,
        frames: 1,
        gop: 1,
        tags: UNTAGGED,
    };
    assert!(write_video(&path, &video, |_, frame| fill_rgb(frame, 4, 77)).unwrap());
    let mut reader = VideoReader::open(&path).unwrap();
    let frame = reader.frame_at(Time::ZERO).unwrap();
    let (alpha, stride) = alpha_plane(frame).expect("an alpha plane");
    assert_eq!((alpha[0], alpha[100 * stride + 200]), (77, 77));
    if let Some(problem) = differences(&read_patches(&path), &sdr_expected(), TOLERANCE) {
        panic!("colour changed: {problem}");
    }
}

#[test]
fn probe_reports_colour_and_what_was_assumed() {
    let dir = workspace("color-probe");
    let sd = dir.join("sd.mkv");
    let tagged = dir.join("tagged.mkv");
    if !yuv_source(
        &sd,
        "ffv1",
        "yuv420p",
        SD,
        Coding::new(BT601, false, 8),
        UNTAGGED,
    ) || !yuv_source(
        &tagged,
        "ffv1",
        "yuv420p",
        (320, 180),
        Coding::new(BT709, true, 8),
        tags(Some("bt709"), Some("pc"), Some("bt709"), Some("bt709")),
    ) {
        return;
    }
    let color = |path: &Path| dukcut_media::probe(path).unwrap().video.unwrap().color;
    let sd = color(&sd);
    assert_eq!(
        (sd.matrix.as_str(), sd.range.as_str()),
        ("smpte170m", "limited")
    );
    assert_eq!(sd.assumed, ["matrix", "range", "primaries", "transfer"]);
    assert_eq!(sd.hdr, None);
    let tagged = color(&tagged);
    assert_eq!(
        (
            tagged.matrix.as_str(),
            tagged.range.as_str(),
            tagged.transfer.as_str(),
            tagged.bit_depth
        ),
        ("bt709", "full", "bt709", 8)
    );
    assert!(tagged.assumed.is_empty());
}

/// Renders a project showing `source` (of `size`) from 0.1 s for 0.8 s.
fn render_clip(
    dir: &Path,
    source: &str,
    (width, height): (u32, u32),
    reencode: bool,
) -> (PathBuf, i64) {
    let json = format!(
        r#"{{
            "version": 1,
            "output": {{"width": {width}, "height": {height}, "fps": 30}},
            "assets": {{"a": {{"path": "{source}"}}}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
                {{"id": "c", "asset": "a", "start": 0, "in": 0.1, "duration": 0.8}}]}}]
        }}"#
    );
    std::fs::write(dir.join("project.json"), json).unwrap();
    let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
    let output = dir.join(format!("{source}.{reencode}.mp4"));
    let stats = dukcut_engine::render(
        &timeline,
        &output,
        &RenderOptions {
            encode: options(),
            reencode_all: reencode,
            ..Default::default()
        },
    )
    .unwrap();
    (output, stats.copied)
}

/// The patches of every frame.
fn all_patches(path: &Path) -> Vec<Vec<[i32; 3]>> {
    let mut reader = VideoReader::open(path).unwrap();
    let mut frames = Vec::new();
    while let Some((_, frame)) = reader.next_frame().unwrap() {
        let (width, height) = (frame.width() as usize, frame.height() as usize);
        frames.push(
            (0..8)
                .map(|i| {
                    let (x, y) = (
                        (i % 4) * width / 4 + width / 8,
                        (i / 4) * height / 2 + height / 4,
                    );
                    [
                        frame.data(0)[y * frame.stride(0) + x] as i32,
                        frame.data(1)[y / 2 * frame.stride(1) + x / 2] as i32,
                        frame.data(2)[y / 2 * frame.stride(2) + x / 2] as i32,
                    ]
                })
                .collect(),
        );
    }
    frames
}

#[test]
fn stream_copy_only_takes_sources_already_in_the_working_space() {
    let dir = workspace("color-copy");
    let expected = sdr_expected();
    // Untagged HD is taken as BT.709 and copied; untagged SD is taken as
    // BT.601, and full range is full range: both are converted instead.
    let cases = [
        (
            "hd.mp4",
            (768, 578),
            Coding::new(BT709, false, 8),
            UNTAGGED,
            true,
        ),
        (
            "sd.mp4",
            (320, 240),
            Coding::new(BT601, false, 8),
            UNTAGGED,
            false,
        ),
        (
            "full.mp4",
            (320, 180),
            Coding::new(BT709, true, 8),
            tags(Some("bt709"), Some("pc"), Some("bt709"), Some("bt709")),
            false,
        ),
    ];
    for (name, size, coding, tags, copies) in cases {
        let codes: [[u16; 3]; 8] = PATCHES.map(|rgb| coding.code(unit(rgb)));
        let video = Video {
            encoder: "libx264",
            format: "yuv420p",
            width: size.0,
            height: size.1,
            frames: 30,
            gop: 10,
            tags,
        };
        let path = dir.join(name);
        if !write_video(&path, &video, |_, frame| fill_yuv(frame, &codes, 8)).unwrap() {
            eprintln!("skipping stream copy: this FFmpeg has no libx264 encoder");
            return;
        }
        let (copied_output, copied) = render_clip(&dir, name, size, false);
        assert_eq!(copied > 0, copies, "{name}: {copied} frames copied");
        let (encoded_output, _) = render_clip(&dir, name, size, true);
        let (with_copies, encoded) = (all_patches(&copied_output), all_patches(&encoded_output));
        assert_eq!(with_copies.len(), 24);
        for (frame, (a, b)) in with_copies.iter().zip(&encoded).enumerate() {
            for (problem, against) in [
                (differences(a, b, 1), "re-encoded"),
                (differences(a, &expected, 2), "expected"),
            ] {
                if let Some(problem) = problem {
                    panic!("{name} frame {frame} against {against}: {problem}");
                }
            }
        }
    }
}
