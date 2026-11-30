//! Golden output of the CPU compositor: every public function in `cpu`,
//! `look` and `flow` (motion blur's `Exposure` and `smear` among them) is
//! driven over a seeded spread of cases, and a hash of
//! every output buffer (stride padding included) is compared with the
//! hashes in `golden.txt`.
//!
//! The hashes were recorded from the compositor as it was before it was
//! optimised; any change to them is a change of output. To record them
//! again, run with `DUKCUT_BLESS=1`.

use std::f32::consts::{FRAC_PI_2, PI};
use std::fmt::Write as _;

use dukcut_render::Yuv420;
use dukcut_render::cpu::{self, Rect, Shadow, Yuv420Mut};
use dukcut_render::flow::{self, Moment, Motion, Pyramid};
use dukcut_render::look;

/// SplitMix64: small, seedable, and the same everywhere.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// In `low..=high`.
    fn int(&mut self, low: i64, high: i64) -> i64 {
        low + (self.next() % (high - low + 1) as u64) as i64
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn float(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
    fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.int(0, items.len() as i64 - 1) as usize]
    }
    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

fn fnv(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= b as u64;
        *hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
}

/// Plane sizes of a `width`×`height` 4:2:0 picture.
fn sizes(width: u32, height: u32) -> [(usize, usize); 3] {
    let chroma = (width.div_ceil(2) as usize, height.div_ceil(2) as usize);
    [(width as usize, height as usize), chroma, chroma]
}

struct Canvas {
    width: u32,
    height: u32,
    planes: [Vec<u8>; 3],
    strides: [u32; 3],
}

impl Canvas {
    fn random(rng: &mut Rng, width: u32, height: u32) -> Self {
        let padded = rng.chance(0.3);
        let short_last_row = rng.chance(0.3);
        let strides;
        let planes = sizes(width, height).map(|(w, h)| {
            let stride = w + if padded { rng.int(1, 40) as usize } else { 0 };
            let len = if short_last_row && h > 0 {
                stride * (h - 1) + w
            } else {
                stride * h
            };
            (stride, rng.bytes(len))
        });
        let planes = {
            let [(s0, p0), (s1, p1), (s2, p2)] = planes;
            strides = [s0 as u32, s1 as u32, s2 as u32];
            [p0, p1, p2]
        };
        Canvas {
            width,
            height,
            planes,
            strides,
        }
    }

    fn target(&mut self) -> Yuv420Mut<'_> {
        let [y, u, v] = &mut self.planes;
        Yuv420Mut {
            width: self.width,
            height: self.height,
            planes: [y, u, v],
            strides: self.strides,
        }
    }

    fn hash(&self) -> u64 {
        let mut hash = 0xCBF2_9CE4_8422_2325;
        for plane in &self.planes {
            fnv(&mut hash, plane);
        }
        hash
    }
}

/// A layer's pixels and mask, owned.
struct Picture {
    width: u32,
    height: u32,
    planes: [Vec<u8>; 3],
    strides: [u32; 3],
    alpha: Option<(Vec<u8>, u32)>,
}

impl Picture {
    fn random(rng: &mut Rng, width: u32, height: u32, with_alpha: bool) -> Self {
        let padded = rng.chance(0.3);
        let smooth = rng.chance(0.3);
        let mut strides = [0u32; 3];
        let mut planes: [Vec<u8>; 3] = Default::default();
        for (p, (w, h)) in sizes(width, height).into_iter().enumerate() {
            let stride = w + if padded { rng.int(1, 9) as usize } else { 0 };
            strides[p] = stride as u32;
            planes[p] = if smooth {
                let (a, b) = (rng.int(0, 7) as usize, rng.int(0, 7) as usize);
                (0..stride * h)
                    .map(|i| ((i % stride) * a + (i / stride) * b) as u8)
                    .collect()
            } else {
                rng.bytes(stride * h)
            };
        }
        let alpha = with_alpha.then(|| {
            let (w, h) = (width as usize, height as usize);
            let stride = w + if rng.chance(0.3) {
                rng.int(1, 9) as usize
            } else {
                0
            };
            let mode = rng.int(0, 4);
            let data = (0..stride * h)
                .map(|i| match mode {
                    0 => rng.next() as u8,
                    1 => 255,
                    2 => {
                        if (i % stride) * 2 < w {
                            255
                        } else {
                            0
                        }
                    }
                    3 => {
                        if rng.chance(0.9) {
                            255
                        } else {
                            rng.next() as u8
                        }
                    }
                    _ => rng.pick(&[0, 255]),
                })
                .collect();
            (data, stride as u32)
        });
        Picture {
            width,
            height,
            planes,
            strides,
            alpha,
        }
    }

    fn layer(&self) -> Yuv420<'_> {
        Yuv420 {
            width: self.width,
            height: self.height,
            planes: [&self.planes[0], &self.planes[1], &self.planes[2]],
            strides: self.strides,
            alpha: self
                .alpha
                .as_ref()
                .map(|(data, stride)| (&data[..], *stride)),
        }
    }
}

fn dimension(rng: &mut Rng, large: u32) -> u32 {
    match rng.int(0, 9) {
        0 => rng.int(1, 3) as u32,
        1..=6 => rng.int(1, 90) as u32,
        7 | 8 => rng.int(90, 260) as u32,
        _ => rng.int(260, large as i64) as u32,
    }
}

/// A position along an axis of `canvas` pixels for something `extent` long.
fn position(rng: &mut Rng, canvas: f32, extent: f32) -> f32 {
    let p = match rng.int(0, 7) {
        0 => 0.0,
        1 => (canvas - extent) / 2.0,
        2 => rng.float(-extent * 1.2, 0.0),
        3 => rng.float(canvas - extent, canvas + 5.0),
        4 => rng.float(-2.0 * canvas - extent, 3.0 * canvas),
        _ => rng.float(-extent * 0.3, canvas),
    };
    if rng.chance(0.4) { p.round() } else { p }
}

fn extent(rng: &mut Rng, canvas: f32, source: f32) -> f32 {
    let e = match rng.int(0, 11) {
        0..=2 => source,
        3 => canvas,
        4 => 0.0,
        5 => rng.float(-20.0, 1.0),
        6 => rng.float(0.5, 3.0),
        7 => source * rng.float(0.02, 0.3),
        8 => source * rng.float(3.0, 30.0),
        9 => source * rng.pick(&[0.5, 2.0, 0.8, 1.5, 0.25, 4.0]),
        _ => source * rng.float(0.3, 3.0),
    };
    if rng.chance(0.3) { e.round() } else { e }
}

fn opacity(rng: &mut Rng) -> f32 {
    match rng.int(0, 9) {
        0..=3 => 1.0,
        4 => 0.0,
        5 => rng.pick(&[-0.5, 1.7, 1.0 / 512.0, 0.999, 0.998, 0.5, 1.0 / 256.0]),
        _ => rng.unit(),
    }
}

fn angle(rng: &mut Rng) -> f32 {
    match rng.int(0, 9) {
        0 => 0.0,
        1 => FRAC_PI_2,
        2 => PI,
        3 => -FRAC_PI_2,
        4 => 3.0 * FRAC_PI_2,
        5 => rng.pick(&[1e-4, -1e-4, 2.0 * PI, 10f32.to_radians(), PI / 4.0]),
        _ => rng.float(-7.0, 7.0),
    }
}

/// Builds a random case from `seed` and returns the canvas after it.
fn case(seed: u64, kind: u64) -> Canvas {
    let mut rng = Rng::new(seed);
    let big = rng.chance(0.03);
    let (cw, ch) = if big {
        (rng.int(600, 1300) as u32, rng.int(300, 730) as u32)
    } else {
        (dimension(&mut rng, 400), dimension(&mut rng, 300))
    };
    let mut canvas = Canvas::random(&mut rng, cw, ch);
    let (lw, lh) = match rng.int(0, 5) {
        0 => (cw, ch),
        1 => (rng.int(1, 2) as u32, rng.int(1, 2) as u32),
        _ => (dimension(&mut rng, 500), dimension(&mut rng, 400)),
    };
    let with_alpha = rng.chance(0.4);
    let picture = Picture::random(&mut rng, lw, lh, with_alpha);
    let rect = {
        let width = extent(&mut rng, cw as f32, lw as f32);
        let height = if rng.chance(0.5) && lw > 0 {
            width * lh as f32 / lw as f32
        } else {
            extent(&mut rng, ch as f32, lh as f32)
        };
        Rect {
            x: position(&mut rng, cw as f32, width),
            y: position(&mut rng, ch as f32, height),
            width,
            height,
        }
    };
    // The commonest placement: the layer's own size on whole pixels.
    let rect = if rng.chance(0.3) {
        Rect {
            x: rect.x.round(),
            y: rect.y.round(),
            width: lw as f32,
            height: lh as f32,
        }
    } else {
        rect
    };
    let opacity = opacity(&mut rng);
    match kind {
        0 => {
            let color = [rng.next() as u8, rng.next() as u8, rng.next() as u8];
            cpu::clear(&mut canvas.target(), color);
        }
        1 => cpu::draw(&mut canvas.target(), &picture.layer(), rect, opacity),
        2 => {
            let angle = angle(&mut rng);
            cpu::draw_rotated(&mut canvas.target(), &picture.layer(), rect, angle, opacity);
        }
        _ => {
            let angle = angle(&mut rng);
            let shadow = Shadow {
                color: [rng.next() as u8, rng.next() as u8, rng.next() as u8],
                opacity: if rng.chance(0.5) { 1.0 } else { opacity },
                offset: match rng.int(0, 3) {
                    0 => [0.0, 0.0],
                    1 => [rng.float(-4.0, 4.0), rng.float(-4.0, 4.0)],
                    2 => [
                        rng.float(-3.0, 3.0) * cw as f32,
                        rng.float(-3.0, 3.0) * ch as f32,
                    ],
                    _ => [
                        rng.float(-30.0, 30.0).round(),
                        rng.float(-30.0, 30.0).round(),
                    ],
                },
                blur: match rng.int(0, 5) {
                    0 => 0.0,
                    1 => rng.pick(&[0.5, 1.0, 1.5, 2.0, 3.0, -4.0]),
                    2 => rng.float(30.0, 80.0),
                    _ => rng.float(0.0, 25.0),
                },
            };
            let alpha = picture
                .alpha
                .as_ref()
                .map(|(data, stride)| (&data[..], *stride));
            cpu::draw_shadow(&mut canvas.target(), alpha, (lw, lh), rect, angle, &shadow);
        }
    }
    canvas
}

/// Cases of each kind: clear, draw, draw_rotated, draw_shadow.
const CASES: [(u64, &str, u64); 4] = [
    (0, "clear", 40),
    (1, "draw", 1500),
    (2, "rotated", 500),
    (3, "shadow", 400),
];

/// Cases that are hand-picked rather than random: the shapes the engine
/// draws most, on a canvas the size of a small video.
fn fixed_cases() -> Vec<(String, Canvas)> {
    let mut out = Vec::new();
    let mut rng = Rng::new(7);
    let (cw, ch) = (320u32, 180u32);
    let pictures = [
        Picture::random(&mut rng, cw, ch, false),
        Picture::random(&mut rng, cw, ch, true),
        Picture::random(&mut rng, 213, 120, false),
        Picture::random(&mut rng, 640, 360, true),
        Picture::random(&mut rng, 97, 31, true),
    ];
    let rects = [
        Rect {
            x: 0.0,
            y: 0.0,
            width: cw as f32,
            height: ch as f32,
        },
        Rect {
            x: 32.0,
            y: 18.0,
            width: 256.0,
            height: 144.0,
        },
        Rect {
            x: -10.0,
            y: 7.0,
            width: cw as f32,
            height: ch as f32,
        },
        Rect {
            x: 10.25,
            y: -3.5,
            width: cw as f32,
            height: ch as f32,
        },
        Rect {
            x: 100.0,
            y: 140.0,
            width: 97.0,
            height: 31.0,
        },
        Rect {
            x: 100.5,
            y: 140.0,
            width: 97.0,
            height: 31.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 160.0,
            height: 90.0,
        },
    ];
    for (p, picture) in pictures.iter().enumerate() {
        for (r, &rect) in rects.iter().enumerate() {
            for &opacity in &[1.0, 0.6] {
                let mut canvas = Canvas::random(&mut rng, cw, ch);
                cpu::draw(&mut canvas.target(), &picture.layer(), rect, opacity);
                out.push((format!("fixed draw {p} {r} {opacity}"), canvas));
                for &angle in &[FRAC_PI_2, 0.3] {
                    let mut canvas = Canvas::random(&mut rng, cw, ch);
                    cpu::draw_rotated(&mut canvas.target(), &picture.layer(), rect, angle, opacity);
                    out.push((format!("fixed rotated {p} {r} {opacity} {angle}"), canvas));
                }
                let shadow = Shadow {
                    color: [16, 128, 128],
                    opacity,
                    offset: [3.0, 4.5],
                    blur: 9.0,
                };
                let mut canvas = Canvas::random(&mut rng, cw, ch);
                let alpha = picture.alpha.as_ref().map(|(d, s)| (&d[..], *s));
                let size = (picture.width, picture.height);
                cpu::draw_shadow(&mut canvas.target(), alpha, size, rect, 0.2, &shadow);
                out.push((format!("fixed shadow {p} {r} {opacity}"), canvas));
            }
        }
    }
    out
}

/// Number of seeded cases for each `look` function.
const LOOK_CASES: [(u64, &str, u64); 17] = [
    (0, "look::grade", 120),
    (1, "look::sharpen", 60),
    (2, "look::vignette", 60),
    (3, "look::blur", 80),
    (4, "look::apply", 40),
    (5, "look::tone", 60),
    (6, "look::chroma_key", 60),
    (7, "look::lens", 40),
    (8, "look::rgb_split", 40),
    (9, "look::glow", 50),
    (10, "look::directional_blur", 50),
    (11, "look::zoom_blur", 40),
    (12, "look::spin_blur", 40),
    (13, "look::apply effects", 40),
    (14, "look::pixelate", 60),
    (15, "look::apply pixelate", 30),
    (16, "look::luma_key", 40),
];

/// A random mosaic: blocks from none to larger than the picture, laid
/// out from anywhere around it.
fn mosaic(rng: &mut Rng) -> look::Pixelate {
    look::Pixelate {
        size: match rng.int(0, 3) {
            0 => rng.float(0.0, 3.0),
            1 => rng.float(0.0, 200.0),
            _ => rng.float(2.0, 24.0),
        },
        origin: [rng.float(-300.0, 300.0), rng.float(-300.0, 300.0)],
    }
}

/// Random curve points: none, or two to five with rising inputs.
fn points(rng: &mut Rng) -> Vec<[f64; 2]> {
    if rng.chance(0.4) {
        return Vec::new();
    }
    let count = rng.int(2, 5) as usize;
    let mut xs: Vec<f64> = (0..count).map(|_| rng.unit() as f64).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    xs.into_iter().map(|x| [x, rng.unit() as f64]).collect()
}

/// A random color correction, each setting left alone half of the time.
fn grade(rng: &mut Rng) -> look::Grade {
    let mut setting = |neutral: f32, low: f32, high: f32| match rng.chance(0.5) {
        true => neutral,
        false => rng.float(low, high),
    };
    look::Grade {
        brightness: setting(0.0, -1.0, 1.0),
        contrast: setting(1.0, 0.0, 4.0),
        gamma: setting(1.0, 0.1, 10.0),
        saturation: setting(1.0, 0.0, 4.0),
        hue: setting(0.0, -720.0, 720.0),
        temperature: setting(0.0, -1.0, 1.0),
        tint: setting(0.0, -1.0, 1.0),
    }
}

fn split(rng: &mut Rng) -> look::Split {
    look::Split {
        distance: rng.float(0.0, 12.0),
        angle: rng.float(-360.0, 360.0),
    }
}

fn glow(rng: &mut Rng) -> look::Glow {
    look::Glow {
        amount: rng.float(0.0, 4.0),
        radius: rng.float(0.0, 40.0),
        threshold: rng.float(0.0, 1.0),
    }
}

fn streak(rng: &mut Rng) -> look::Streak {
    look::Streak {
        length: rng.float(0.0, 80.0),
        angle: rng.float(-360.0, 360.0),
    }
}

fn center(rng: &mut Rng) -> [f32; 2] {
    [rng.float(-1.0, 1.0), rng.float(-1.0, 1.0)]
}

fn zoom(rng: &mut Rng) -> look::Zoom {
    look::Zoom {
        amount: rng.float(0.0, 1.0),
        center: center(rng),
    }
}

fn spin(rng: &mut Rng) -> look::Spin {
    look::Spin {
        angle: rng.float(0.0, 90.0),
        center: center(rng),
    }
}

/// One `look` function applied to a random picture: a hash of the result,
/// its size and how much it grew.
fn look_case(seed: u64, kind: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let big = rng.chance(0.05);
    let (w, h) = match big {
        true => (rng.int(600, 1300) as u32, rng.int(300, 730) as u32),
        false => (dimension(&mut rng, 300), dimension(&mut rng, 300)),
    };
    let with_alpha = rng.chance(0.4);
    let source = Picture::random(&mut rng, w, h, with_alpha);
    let mut picture = look::Picture::default();
    picture.copy_from(&source.layer());
    let radius = |rng: &mut Rng| match rng.int(0, 3) {
        0 => rng.float(0.0, 2.0),
        1 => rng.float(0.0, 200.0),
        _ => rng.float(0.0, 30.0),
    };
    let grown = match kind {
        0 => {
            look::grade(&mut picture, &grade(&mut rng));
            0
        }
        1 => {
            look::sharpen(&mut picture, rng.float(0.0, 4.0));
            0
        }
        2 => {
            look::vignette(&mut picture, rng.float(0.0, 1.0));
            0
        }
        3 => look::blur(&mut picture, radius(&mut rng)),
        4 => {
            let changes = look::Look {
                grade: grade(&mut rng),
                sharpen: rng.pick(&[0.0, 0.5, 2.0]),
                vignette: rng.pick(&[0.0, 0.3, 1.0]),
                blur: radius(&mut rng),
                ..Default::default()
            };
            look::apply(&source.layer(), &changes, &mut picture)
        }
        7 => look::lens(&mut picture, rng.float(-1.0, 1.0)),
        8 => look::rgb_split(&mut picture, &split(&mut rng)),
        9 => look::glow(&mut picture, &glow(&mut rng)),
        10 => look::directional_blur(&mut picture, &streak(&mut rng)),
        11 => look::zoom_blur(&mut picture, &zoom(&mut rng)),
        12 => look::spin_blur(&mut picture, &spin(&mut rng)),
        14 => {
            look::pixelate(&mut picture, &mosaic(&mut rng));
            0
        }
        15 => {
            let changes = look::Look {
                grade: grade(&mut rng),
                lens: rng.pick(&[0.0, 0.3]),
                blur: rng.pick(&[0.0, 4.0]),
                pixelate: mosaic(&mut rng),
                ..Default::default()
            };
            look::apply(&source.layer(), &changes, &mut picture)
        }
        13 => {
            let maybe = |rng: &mut Rng| rng.chance(0.5);
            let changes = look::Look {
                lens: if maybe(&mut rng) {
                    rng.float(-1.0, 1.0)
                } else {
                    0.0
                },
                rgb_split: if maybe(&mut rng) {
                    split(&mut rng)
                } else {
                    Default::default()
                },
                sharpen: rng.pick(&[0.0, 0.5]),
                glow: if maybe(&mut rng) {
                    glow(&mut rng)
                } else {
                    Default::default()
                },
                vignette: rng.pick(&[0.0, 0.3]),
                blur: rng.pick(&[0.0, 4.0]),
                directional_blur: if maybe(&mut rng) {
                    streak(&mut rng)
                } else {
                    Default::default()
                },
                zoom_blur: if maybe(&mut rng) {
                    zoom(&mut rng)
                } else {
                    Default::default()
                },
                spin_blur: if maybe(&mut rng) {
                    spin(&mut rng)
                } else {
                    Default::default()
                },
                ..Default::default()
            };
            look::apply(&source.layer(), &changes, &mut picture)
        }
        6 => {
            let key = look::ChromaKey {
                color: match rng.int(0, 2) {
                    0 => [0x00, 0xb1, 0x40],
                    1 => [0x00, 0x47, 0xbb],
                    _ => [rng.next() as u8, rng.next() as u8, rng.next() as u8],
                },
                tolerance: {
                    let any = rng.unit();
                    rng.pick(&[0.0, 0.15, 0.4, any])
                },
                softness: {
                    let any = rng.unit();
                    rng.pick(&[0.0, 0.1, any])
                },
                spill: {
                    let any = rng.unit();
                    rng.pick(&[0.0, 0.5, 1.0, any])
                },
            };
            look::chroma_key(&mut picture, &key);
            0
        }
        16 => {
            let key = look::LumaKey {
                keep_dark: rng.chance(0.5),
                threshold: {
                    let any = rng.unit();
                    rng.pick(&[0.0, 0.1, 0.5, any])
                },
                softness: {
                    let any = rng.unit();
                    rng.pick(&[0.0, 0.2, 1.0, any])
                },
                unmultiply: rng.chance(0.7),
            };
            look::luma_key(&mut picture, &key);
            0
        }
        _ => {
            let curves = [0; 4].map(|_| points(&mut rng));
            let three_d = rng.chance(0.7);
            let size = rng.int(2, 17) as usize;
            let entries = if three_d { size * size * size } else { size };
            let table: Vec<[f32; 3]> = (0..entries)
                .map(|_| [0; 3].map(|_| rng.float(-0.1, 1.1)))
                .collect();
            let low = rng.float(-0.2, 0.2);
            let any = rng.unit();
            let tone = look::Tone {
                curves: look::Curves {
                    master: &curves[0],
                    r: &curves[1],
                    g: &curves[2],
                    b: &curves[3],
                },
                lut: rng.chance(0.7).then_some(look::Lut {
                    three_d,
                    size,
                    domain: [[low; 3], [low + rng.float(0.5, 1.5); 3]],
                    table: &table,
                }),
                intensity: rng.pick(&[0.0, 0.5, 1.0, any]),
            };
            look::tone(&mut picture, &tone);
            0
        }
    };
    let mut hash = 0xCBF2_9CE4_8422_2325;
    fnv(
        &mut hash,
        &[picture.width, picture.height, grown]
            .map(u32::to_le_bytes)
            .concat(),
    );
    for plane in &picture.planes {
        fnv(&mut hash, plane);
    }
    if let Some(alpha) = &picture.alpha {
        fnv(&mut hash, alpha);
    }
    hash
}

const BLENDS: [cpu::Blend; 9] = [
    cpu::Blend::Normal,
    cpu::Blend::Multiply,
    cpu::Blend::Screen,
    cpu::Blend::Overlay,
    cpu::Blend::SoftLight,
    cpu::Blend::Darken,
    cpu::Blend::Lighten,
    cpu::Blend::Add,
    cpu::Blend::Difference,
];

/// `cpu::blend` of a random layer the canvas's size onto it, with or
/// without a cover for the canvas, in a random mode.
fn blend_case(seed: u64) -> Canvas {
    let mut rng = Rng::new(seed);
    let (cw, ch) = match rng.chance(0.03) {
        true => (rng.int(600, 1300) as u32, rng.int(300, 730) as u32),
        false => (dimension(&mut rng, 400), dimension(&mut rng, 300)),
    };
    let mut canvas = Canvas::random(&mut rng, cw, ch);
    let with_alpha = rng.chance(0.7);
    let picture = Picture::random(&mut rng, cw, ch, with_alpha);
    let cover = rng.chance(0.4).then(|| {
        let sizes = sizes(cw, ch);
        [
            rng.bytes(sizes[0].0 * sizes[0].1),
            rng.bytes(sizes[1].0 * sizes[1].1),
        ]
    });
    let mode = rng.pick(&BLENDS);
    let backdrop = cover
        .as_ref()
        .map(|[luma, chroma]| [(&luma[..], cw), (&chroma[..], cw.div_ceil(2))]);
    cpu::blend(&mut canvas.target(), &picture.layer(), backdrop, mode);
    canvas
}

/// `cpu::Mix` of one to five random pictures of one size, with random
/// weights, with or without transparency.
fn mix_case(seed: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let (w, h) = match rng.chance(0.03) {
        true => (rng.int(600, 1300) as u32, rng.int(300, 730) as u32),
        false => (dimension(&mut rng, 400), dimension(&mut rng, 300)),
    };
    let transparent = rng.chance(0.4);
    let mut mix = cpu::Mix::default();
    mix.start(w, h, transparent);
    let mut left = cpu::Mix::MOST;
    for _ in 0..rng.int(1, 5) {
        let with_alpha = transparent && rng.chance(0.8);
        let picture = Picture::random(&mut rng, w, h, with_alpha);
        let weight = rng.int(0, left.min(8192) as i64) as u32;
        left -= weight;
        mix.add(&picture.layer(), weight);
    }
    let mut out = look::Picture::default();
    mix.finish(&mut out);
    let mut hash = 0xCBF2_9CE4_8422_2325;
    for plane in &out.planes {
        fnv(&mut hash, plane);
    }
    if let Some(alpha) = &out.alpha {
        fnv(&mut hash, alpha);
    }
    hash
}

/// `cpu::mix_pair` of two random pictures of one size with random
/// weights, each with or without transparency.
fn mix_pair_case(seed: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let (w, h) = match rng.chance(0.03) {
        true => (rng.int(600, 1300) as u32, rng.int(300, 730) as u32),
        false => (dimension(&mut rng, 400), dimension(&mut rng, 300)),
    };
    let alpha = [rng.chance(0.3), rng.chance(0.3)];
    let a = Picture::random(&mut rng, w, h, alpha[0]);
    let b = Picture::random(&mut rng, w, h, alpha[1]);
    let first = rng.int(0, 8192) as u32;
    let second = rng.int((first == 0) as i64, 8192) as u32;
    let mut out = look::Picture::default();
    cpu::mix_pair(&a.layer(), &b.layer(), (first, second), &mut out);
    let mut hash = 0xCBF2_9CE4_8422_2325;
    for plane in &out.planes {
        fnv(&mut hash, plane);
    }
    if let Some(alpha) = &out.alpha {
        fnv(&mut hash, alpha);
    }
    hash
}

/// A picture with detail at a few scales, as footage has, moved by
/// `shift`, with a square of its own at `square` over it.
fn footage(
    width: u32,
    height: u32,
    seed: u64,
    shift: (i64, i64),
    square: Option<(i64, i64, i64)>,
) -> Picture {
    let cell = |x: i64, y: i64, size: i64, salt: u64| {
        let mut rng = Rng::new(
            seed ^ salt ^ ((x.div_euclid(size) as u64) << 20) ^ (y.div_euclid(size) as u64) << 40,
        );
        rng.next() as u32 & 0xff
    };
    let luma = |x: i64, y: i64| -> u8 {
        if let Some((sx, sy, size)) = square
            && (0..size).contains(&(x - sx))
            && (0..size).contains(&(y - sy))
        {
            return (20 + cell(x - sx, y - sy, 2, 9) * 3 / 4) as u8;
        }
        let (x, y) = (x - shift.0, y - shift.1);
        (16 + cell(x, y, 16, 1) / 3 + cell(x, y, 4, 2) / 4 + cell(x, y, 1, 3) / 16) as u8
    };
    let [(w, h), (cw, ch), _] = sizes(width, height);
    let plane = |pw: usize, ph: usize, scale: i64, f: &dyn Fn(i64, i64) -> u8| -> Vec<u8> {
        (0..pw * ph)
            .map(|i| f((i % pw) as i64 * scale, (i / pw) as i64 * scale))
            .collect()
    };
    Picture {
        width,
        height,
        planes: [
            plane(w, h, 1, &luma),
            plane(cw, ch, 2, &|x, y| luma(x, y) / 2 + 40),
            plane(cw, ch, 2, &|x, y| 200 - luma(x, y) / 2),
        ],
        strides: [w as u32, cw as u32, cw as u32],
        alpha: None,
    }
}

fn hash_field(hash: &mut u64, field: &flow::Field) {
    let (cols, rows) = field.grid();
    for row in 0..rows {
        for col in 0..cols {
            let v = field.vector(col, row);
            fnv(hash, &v[0].to_le_bytes());
            fnv(hash, &v[1].to_le_bytes());
            fnv(hash, &field.cost(col, row).to_le_bytes());
            fnv(hash, &[field.is_reliable(col, row) as u8]);
        }
    }
}

/// `flow`: pyramids, the motion between two pictures both ways (a pan,
/// a square moving over it, unrelated pictures, random noise, pictures
/// with transparency), the motion at a moment and the picture drawn there.
fn flow_case(seed: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let (w, h) = match rng.int(0, 9) {
        0 => (rng.int(1, 20) as u32, rng.int(1, 20) as u32),
        _ => (rng.int(16, 220) as u32, rng.int(16, 130) as u32),
    };
    let shift = (rng.int(-20, 20), rng.int(-12, 12));
    let size = rng.int(8, 40);
    let start = (rng.int(-10, w as i64), rng.int(-10, h as i64));
    let moved = (start.0 + rng.int(-30, 30), start.1 + rng.int(-20, 20));
    let (a, b) = match rng.int(0, 5) {
        // Unrelated.
        0 => (
            footage(w, h, seed, (0, 0), None),
            footage(w, h, seed + 1, (0, 0), None),
        ),
        1 => {
            let alpha = rng.chance(0.3);
            (
                Picture::random(&mut rng, w, h, alpha),
                Picture::random(&mut rng, w, h, false),
            )
        }
        _ => (
            footage(w, h, seed, (0, 0), Some((start.0, start.1, size))),
            footage(w, h, seed, shift, Some((moved.0, moved.1, size))),
        ),
    };
    let mut hash = 0xCBF2_9CE4_8422_2325;
    let mut pyramid = Pyramid::default();
    pyramid.build(&a.layer());
    for level in pyramid.levels() {
        fnv(&mut hash, &level.data);
    }
    let mut motion = Motion::default();
    motion.estimate(&a.layer(), &b.layer());
    fnv(&mut hash, &[motion.is_usable() as u8]);
    let background = motion.background();
    fnv(&mut hash, &background[0].to_le_bytes());
    fnv(&mut hash, &background[1].to_le_bytes());
    hash_field(&mut hash, &motion.forward);
    hash_field(&mut hash, &motion.backward);
    if motion.forward.grid().0 > 0 {
        let v = motion.forward.at(
            rng.int(0, w as i64 - 1) as u32,
            rng.int(0, h as i64 - 1) as u32,
        );
        fnv(&mut hash, &v[0].to_le_bytes());
        fnv(&mut hash, &v[1].to_le_bytes());
    }
    let first = rng.int(0, 4096) as u32;
    let weights = (first, rng.int((first == 0) as i64, 4096) as u32);
    let mut moment = Moment::default();
    let mut out = look::Picture::default();
    flow::between(
        &a.layer(),
        &b.layer(),
        &motion,
        weights,
        &mut moment,
        &mut out,
    );
    for plane in &out.planes {
        fnv(&mut hash, plane);
    }
    if let Some(alpha) = &out.alpha {
        fnv(&mut hash, alpha);
    }
    let (cols, rows) = moment.grid();
    for row in 0..rows {
        for col in 0..cols {
            let (v, shows) = moment.block(col, row);
            fnv(&mut hash, &v[0].to_le_bytes());
            fnv(&mut hash, &v[1].to_le_bytes());
            fnv(&mut hash, &[shows as u8]);
        }
    }
    if cols > 0 {
        let (x, y) = (
            rng.int(0, w as i64 - 1) as u32,
            rng.int(0, h as i64 - 1) as u32,
        );
        let v = moment.vector_at(&a.layer(), &b.layer(), x, y);
        fnv(&mut hash, &v[0].to_le_bytes());
        fnv(&mut hash, &v[1].to_le_bytes());
    }
    hash
}

/// `cpu::Exposure` of a random layer drawn at one to twelve random places
/// and turns, each moment with its outline in white, as the engine draws
/// a moving clip; a moment may draw nothing.
fn exposure_case(seed: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let (cw, ch) = (dimension(&mut rng, 400), dimension(&mut rng, 300));
    let (lw, lh) = (dimension(&mut rng, 300), dimension(&mut rng, 300));
    let with_alpha = rng.chance(0.6);
    let layer = Picture::random(&mut rng, lw, lh, with_alpha);
    let white = Picture {
        planes: [0, 1, 2].map(|p| vec![255; layer.planes[p].len()]),
        strides: layer.strides,
        alpha: layer.alpha.clone(),
        ..layer
    };
    let mut exposure = cpu::Exposure::default();
    exposure.start(cw, ch);
    for _ in 0..rng.int(1, 12) {
        let (mut picture, mut cover) = exposure.moment();
        if rng.chance(0.1) {
            continue;
        }
        // Where a moving clip is: about the canvas, partly off it.
        let (w, h) = (
            rng.float(0.5, 2.0 * cw as f32),
            rng.float(0.5, 2.0 * ch as f32),
        );
        let rect = Rect {
            x: rng.float(-w, cw as f32),
            y: rng.float(-h, ch as f32),
            width: w,
            height: h,
        };
        let turn = angle(&mut rng);
        for (onto, what) in [(&mut picture, &layer), (&mut cover, &white)] {
            match turn == 0.0 {
                true => cpu::draw(onto, &what.layer(), rect, 1.0),
                false => cpu::draw_rotated(onto, &what.layer(), rect, turn, 1.0),
            }
        }
    }
    let mut out = look::Picture::default();
    exposure.finish(&mut out);
    let mut hash = 0xCBF2_9CE4_8422_2325;
    for plane in &out.planes {
        fnv(&mut hash, plane);
    }
    fnv(&mut hash, out.alpha.as_deref().unwrap_or_default());
    hash
}

/// `flow::smear` of the first or second of two pictures, or of a moment
/// between them, along the motion between them (a pan, a square moving
/// over it, unrelated pictures, pictures with transparency), by a random
/// share of the time between them.
fn smear_case(seed: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let (w, h) = match rng.int(0, 9) {
        0 => (rng.int(1, 20) as u32, rng.int(1, 20) as u32),
        _ => (rng.int(16, 220) as u32, rng.int(16, 130) as u32),
    };
    let shift = (rng.int(-20, 20), rng.int(-12, 12));
    let size = rng.int(8, 40);
    let start = (rng.int(-10, w as i64), rng.int(-10, h as i64));
    let moved = (start.0 + rng.int(-30, 30), start.1 + rng.int(-20, 20));
    let (a, b) = match rng.int(0, 5) {
        0 => (
            footage(w, h, seed, (0, 0), None),
            footage(w, h, seed + 1, (0, 0), None),
        ),
        1 => {
            let alpha = rng.chance(0.3);
            (
                Picture::random(&mut rng, w, h, alpha),
                Picture::random(&mut rng, w, h, false),
            )
        }
        _ => (
            footage(w, h, seed, (0, 0), Some((start.0, start.1, size))),
            footage(w, h, seed, shift, Some((moved.0, moved.1, size))),
        ),
    };
    let mut motion = Motion::default();
    motion.estimate(&a.layer(), &b.layer());
    let length = match rng.int(0, 5) {
        0 => 0,
        1 => rng.int(1, 40) as u32,
        _ => rng.int(40, 600) as u32,
    };
    let mut moment = Moment::default();
    let mut tween = look::Picture::default();
    let mut out = look::Picture::default();
    let smeared = match rng.int(0, 2) {
        0 => flow::smear(
            &a.layer(),
            (&a.layer(), &b.layer()),
            &motion,
            flow::Along::First,
            length,
            &mut out,
        ),
        1 => flow::smear(
            &b.layer(),
            (&a.layer(), &b.layer()),
            &motion,
            flow::Along::Second,
            length,
            &mut out,
        ),
        _ => {
            let first = rng.int(1, 4095) as u32;
            flow::between(
                &a.layer(),
                &b.layer(),
                &motion,
                (first, 4096 - first),
                &mut moment,
                &mut tween,
            );
            flow::smear(
                &tween.layer(),
                (&a.layer(), &b.layer()),
                &motion,
                flow::Along::Moment(&moment),
                length,
                &mut out,
            )
        }
    };
    let mut hash = 0xCBF2_9CE4_8422_2325;
    fnv(&mut hash, &[smeared as u8]);
    for plane in &out.planes {
        fnv(&mut hash, plane);
    }
    hash
}

fn results() -> String {
    let mut text = String::new();
    let mut colors = 0xCBF2_9CE4_8422_2325;
    let mut rng = Rng::new(99);
    for _ in 0..20_000 {
        let rgb = [rng.next() as u8, rng.next() as u8, rng.next() as u8];
        fnv(&mut colors, &cpu::rgb_to_yuv709(rgb));
    }
    writeln!(text, "rgb_to_yuv709 {colors:016x}").unwrap();
    for (kind, name, count) in CASES {
        for n in 0..count {
            let canvas = case(kind * 1_000_000 + n, kind);
            writeln!(text, "{name} {n} {:016x}", canvas.hash()).unwrap();
        }
    }
    for (name, canvas) in fixed_cases() {
        writeln!(text, "{name} {:016x}", canvas.hash()).unwrap();
    }
    for (kind, name, count) in LOOK_CASES {
        for n in 0..count {
            let hash = look_case(kind * 1_000_000 + n + 7_000_000, kind);
            writeln!(text, "{name} {n} {hash:016x}").unwrap();
        }
    }
    let mut modes = 0xCBF2_9CE4_8422_2325;
    for mode in BLENDS {
        for b in 0..=64 {
            for s in 0..=64 {
                let value = mode.apply(b as f32 / 64.0, s as f32 / 64.0);
                fnv(&mut modes, &value.to_le_bytes());
            }
        }
    }
    writeln!(text, "Blend::apply {modes:016x}").unwrap();
    for n in 0..300 {
        let canvas = blend_case(9_000_000 + n);
        writeln!(text, "blend {n} {:016x}", canvas.hash()).unwrap();
    }
    for n in 0..200 {
        writeln!(text, "mix {n} {:016x}", mix_case(10_000_000 + n)).unwrap();
    }
    for n in 0..200 {
        writeln!(text, "mix_pair {n} {:016x}", mix_pair_case(11_000_000 + n)).unwrap();
    }
    for n in 0..60 {
        writeln!(text, "flow {n} {:016x}", flow_case(12_000_000 + n)).unwrap();
    }
    for n in 0..60 {
        writeln!(text, "exposure {n} {:016x}", exposure_case(13_000_000 + n)).unwrap();
    }
    for n in 0..60 {
        writeln!(text, "smear {n} {:016x}", smear_case(14_000_000 + n)).unwrap();
    }
    for (kind, name, count) in NOISE_CASES {
        for n in 0..count {
            let hash = noise_case(kind * 1_000_000 + n + 15_000_000, kind);
            writeln!(text, "{name} {n} {hash:016x}").unwrap();
        }
    }
    text
}

/// Number of seeded cases for each `look` function that lays noise over a
/// picture, kept apart from [`LOOK_CASES`] and recorded last.
const NOISE_CASES: [(u64, &str, u64); 4] = [
    (0, "look::grain", 40),
    (1, "look::glitch", 40),
    (2, "look::scan_lines", 20),
    (3, "look::apply noise", 20),
];

fn random_grain(rng: &mut Rng) -> look::Grain {
    look::Grain {
        amount: rng.pick(&[0.0, 0.3, 1.0, 1.5]),
        size: match rng.int(0, 3) {
            0 => rng.float(0.0, 1.0),
            1 => rng.float(1.0, 3.0),
            _ => rng.float(3.0, 40.0),
        },
        chroma: rng.pick(&[0.0, 0.5, 1.0]),
        response: rng.float(0.0, 1.0),
        seed: rng.next() as u32,
        frame: rng.int(0, 1000) - 500,
    }
}

fn random_glitch(rng: &mut Rng) -> look::Glitch {
    look::Glitch {
        amount: rng.pick(&[0.0, 0.1, 0.5, 1.0]),
        split: rng.pick(&[0.0, 0.5, 1.0]),
        blocks: rng.pick(&[0.0, 0.5, 1.0]),
        unit: rng.float(10.0, 600.0),
        seed: rng.next() as u32,
        pattern: rng.int(0, 1000) - 500,
    }
}

/// One noise function applied to a random picture: a hash of the result,
/// its size and how much it grew.
fn noise_case(seed: u64, kind: u64) -> u64 {
    let mut rng = Rng::new(seed);
    let (w, h) = (dimension(&mut rng, 300), dimension(&mut rng, 300));
    let with_alpha = rng.chance(0.4);
    let source = Picture::random(&mut rng, w, h, with_alpha);
    let mut picture = look::Picture::default();
    picture.copy_from(&source.layer());
    let grown = match kind {
        0 => {
            look::grain(&mut picture, &random_grain(&mut rng));
            0
        }
        1 => {
            look::glitch(&mut picture, &random_glitch(&mut rng));
            0
        }
        2 => {
            let lines = look::ScanLines {
                amount: rng.float(0.0, 1.0),
                unit: rng.float(100.0, 3000.0),
            };
            look::scan_lines(&mut picture, &lines);
            0
        }
        _ => {
            let changes = look::Look {
                grade: grade(&mut rng),
                blur: rng.pick(&[0.0, 4.0]),
                pixelate: mosaic(&mut rng),
                glitch: random_glitch(&mut rng),
                scan_lines: look::ScanLines {
                    amount: rng.pick(&[0.0, 0.5]),
                    unit: 1080.0,
                },
                grain: random_grain(&mut rng),
                ..Default::default()
            };
            look::apply(&source.layer(), &changes, &mut picture)
        }
    };
    let mut hash = 0xCBF2_9CE4_8422_2325;
    fnv(
        &mut hash,
        &[picture.width, picture.height, grown]
            .map(u32::to_le_bytes)
            .concat(),
    );
    for plane in &picture.planes {
        fnv(&mut hash, plane);
    }
    if let Some(alpha) = &picture.alpha {
        fnv(&mut hash, alpha);
    }
    hash
}

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden.txt");

fn check() {
    let got = results();
    if std::env::var_os("DUKCUT_BLESS").is_some() {
        std::fs::write(GOLDEN, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(GOLDEN).expect("tests/golden.txt");
    let mismatches: Vec<_> = want
        .lines()
        .zip(got.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.rsplit_once(' ').unwrap().0.to_owned())
        .collect();
    assert_eq!(want.lines().count(), got.lines().count(), "number of cases");
    assert!(
        mismatches.is_empty(),
        "{} of {} cases changed output: {:?}",
        mismatches.len(),
        want.lines().count(),
        &mismatches[..mismatches.len().min(40)]
    );
}

#[test]
fn output_matches_the_recorded_hashes() {
    check();
}

/// The same cases with the compositor confined to one thread, as the
/// engine's piece renderer runs it.
#[test]
fn output_matches_the_recorded_hashes_on_one_thread() {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    if std::env::var_os("DUKCUT_BLESS").is_none() {
        pool.install(check);
    }
}
