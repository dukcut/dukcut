//! Compositor throughput, case by case:
//! `cargo run --release -p dukcut-render --example bench [-- options] [filter]`.
//!
//! Options: `--threads N` (0, the default, for every core), `--samples N`,
//! `--gpu` to time the GPU compositor as well. Each case is timed `samples`
//! times and its minimum and median printed, one line per case, as
//! `case threads min_us median_us`.

use std::time::Instant;

use dukcut_render::cpu::{self, Rect, Shadow, Yuv420Mut};
use dukcut_render::flow::{self, Moment, Motion};
use dukcut_render::look::{self, Glow, Look, Spin, Split, Streak, Zoom};
use dukcut_render::{Compositor, Placement, Yuv420};

struct Picture {
    width: u32,
    height: u32,
    planes: [Vec<u8>; 3],
    alpha: Option<Vec<u8>>,
}

impl Picture {
    fn new(width: u32, height: u32, alpha: bool) -> Self {
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let pattern = |w: u32, h: u32, k: u32| -> Vec<u8> {
            (0..w * h)
                .map(|i| ((i % w) * k + (i / w) * 3 + i % 7) as u8)
                .collect()
        };
        Picture {
            width,
            height,
            planes: [
                pattern(width, height, 1),
                pattern(cw, ch, 2),
                pattern(cw, ch, 5),
            ],
            // Opaque in the middle, soft at the edges, clear in the corners,
            // like text or a picture with rounded corners.
            alpha: alpha.then(|| {
                (0..width * height)
                    .map(|i| {
                        let (x, y) = ((i % width) as i64, (i / width) as i64);
                        let edge = x
                            .min(y)
                            .min(width as i64 - 1 - x)
                            .min(height as i64 - 1 - y);
                        (edge * 40).min(255) as u8
                    })
                    .collect()
            }),
        }
    }

    /// Footage-like detail at several scales, panned by `shift`, with a
    /// square of its own moving twice as far over it.
    fn scene(width: u32, height: u32, shift: (i64, i64)) -> Self {
        let noise = |x: i64, y: i64, cell: i64, seed: u64| {
            let mut z = ((x.div_euclid(cell) as u64) << 32 ^ y.div_euclid(cell) as u64)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ seed;
            z = (z ^ (z >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            (z >> 56) as u32
        };
        let luma = |x: i64, y: i64| -> u8 {
            let (sx, sy) = (x - 2 * shift.0 - 800, y - 2 * shift.1 - 400);
            if (0..160).contains(&sx) && (0..160).contains(&sy) {
                return (40 + noise(sx, sy, 3, 7) * 3 / 4) as u8;
            }
            let (x, y) = (x - shift.0, y - shift.1);
            (16 + noise(x, y, 64, 1) / 3 + noise(x, y, 16, 2) / 4 + noise(x, y, 4, 3) / 6) as u8
        };
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let plane = |w: u32, h: u32, scale: i64, f: &dyn Fn(i64, i64) -> u8| -> Vec<u8> {
            (0..w * h)
                .map(|i| f((i % w) as i64 * scale, (i / w) as i64 * scale))
                .collect()
        };
        Picture {
            width,
            height,
            planes: [
                plane(width, height, 1, &luma),
                plane(cw, ch, 2, &|x, y| luma(x, y) / 2 + 64),
                plane(cw, ch, 2, &|x, y| 192 - luma(x, y) / 2),
            ],
            alpha: None,
        }
    }

    fn layer(&self) -> Yuv420<'_> {
        let (w, cw) = (self.width, self.width.div_ceil(2));
        Yuv420 {
            width: self.width,
            height: self.height,
            planes: [&self.planes[0], &self.planes[1], &self.planes[2]],
            strides: [w, cw, cw],
            alpha: self.alpha.as_deref().map(|a| (a, w)),
        }
    }
}

// A list of a few dozen, made once: the size of `Look` does not matter.
#[allow(clippy::large_enum_variant)]
enum Op {
    Clear,
    Draw(usize, Rect, f32),
    Rotated(usize, Rect, f32, f32),
    Shadow(usize, Rect, f32, Shadow),
    /// `look::apply` of a picture.
    Look(usize, Look<'static>),
    /// The motion between two 1080p frames, both ways.
    Estimate,
    /// A moment between them, the motion found.
    Between,
    /// The motion at that moment alone.
    Moment,
    /// Motion blur of a full-frame picture panning `.1` pixels during the
    /// exposure, drawn at `.0` moments (with what each covers) and put on
    /// the canvas, as the engine draws a moving clip.
    Pan(usize, f32),
    /// Motion blur of the canvas zoomed from 1 by `.1` during the exposure,
    /// drawn at `.0` moments and averaged, as an adjustment clip does.
    Punch(usize, f32),
    /// The first frame smeared along the motion found, by half the way.
    Smear,
}

fn main() -> anyhow::Result<()> {
    let mut threads = 0;
    let mut samples = 60;
    let mut gpu = false;
    let mut filter = String::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--threads" => threads = args.next().unwrap_or_default().parse()?,
            "--samples" => samples = args.next().unwrap_or_default().parse()?,
            "--gpu" => gpu = true,
            _ => filter = arg,
        }
    }
    // Before anything uses the global pool. One thread runs as the engine's piece renderer does: inside a pool of
    // its own. More are called from outside the pool, like a lone render.
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build()?;
    let alone = threads == 1;
    if !alone {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build_global()?;
    }
    let (width, height) = (1920u32, 1080u32);
    // What an adjustment clip blurring a 300-pixel region of a 1080p
    // frame works on: the region and the blur's reach around it.
    let region_blur = Look {
        blur: 32.4,
        ..Default::default()
    };
    let part = 300 + 2 * look::reach(&region_blur).unwrap_or(0);
    let pictures = [
        Picture::new(1920, 1080, false),
        Picture::new(1920, 1080, true),
        Picture::new(1280, 720, false),
        Picture::new(800, 40, true),
        Picture::new(part, part, false),
    ];
    let (full, masked, small, caption, region) = (0, 1, 2, 3, 4);
    let mosaic = Look {
        pixelate: look::Pixelate {
            size: 32.4,
            origin: [960.0, 540.0],
        },
        ..Default::default()
    };
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: width as f32,
        height: height as f32,
    };
    let shrunk = Rect {
        x: 192.0,
        y: 108.0,
        width: 1536.0,
        height: 864.0,
    };
    let line = Rect {
        x: 560.0,
        y: 960.0,
        width: 800.0,
        height: 40.0,
    };
    let line_scaled = Rect {
        x: 520.3,
        y: 958.1,
        width: 880.0,
        height: 44.0,
    };
    let shadow = Shadow {
        color: [16, 128, 128],
        opacity: 0.5,
        offset: [0.0, 10.8],
        blur: 10.8,
    };
    let cases: Vec<(&str, Op)> = vec![
        ("clear", Op::Clear),
        ("same_opaque", Op::Draw(full, whole, 1.0)),
        ("same_opacity", Op::Draw(full, whole, 0.7)),
        (
            "same_fractional",
            Op::Draw(
                full,
                Rect {
                    x: 0.5,
                    y: 0.25,
                    ..whole
                },
                1.0,
            ),
        ),
        ("down", Op::Draw(full, shrunk, 1.0)),
        ("down_opacity", Op::Draw(full, shrunk, 0.7)),
        ("up", Op::Draw(small, whole, 1.0)),
        ("mask", Op::Draw(masked, whole, 1.0)),
        ("mask_down", Op::Draw(masked, shrunk, 0.8)),
        (
            "rotated",
            Op::Rotated(full, shrunk, 10f32.to_radians(), 1.0),
        ),
        (
            "rotated_mask",
            Op::Rotated(masked, shrunk, 10f32.to_radians(), 0.8),
        ),
        ("shadow", Op::Shadow(full, shrunk, 0.0, shadow)),
        (
            "shadow_mask_turned",
            Op::Shadow(masked, shrunk, 10f32.to_radians(), shadow),
        ),
        ("caption", Op::Draw(caption, line, 1.0)),
        ("caption_scaled", Op::Draw(caption, line_scaled, 0.9)),
        (
            "caption_rotated",
            Op::Rotated(caption, line, 5f32.to_radians(), 1.0),
        ),
        (
            "caption_shadow",
            Op::Shadow(
                caption,
                line,
                0.0,
                Shadow {
                    offset: [2.0, 2.0],
                    blur: 4.0,
                    ..shadow
                },
            ),
        ),
        // Effects at 1080p with typical settings, in pixels of the picture.
        (
            "look_blur",
            Op::Look(
                full,
                Look {
                    blur: 32.4,
                    ..Default::default()
                },
            ),
        ),
        ("look_blur_region", Op::Look(region, region_blur)),
        ("look_pixelate", Op::Look(full, mosaic)),
        ("look_pixelate_region", Op::Look(region, mosaic)),
        (
            "look_lens",
            Op::Look(
                full,
                Look {
                    lens: 0.3,
                    ..Default::default()
                },
            ),
        ),
        (
            "look_rgb_split",
            Op::Look(
                full,
                Look {
                    rgb_split: Split {
                        distance: 5.4,
                        angle: 0.0,
                    },
                    ..Default::default()
                },
            ),
        ),
        (
            "look_glow",
            Op::Look(
                full,
                Look {
                    glow: Glow {
                        amount: 0.6,
                        radius: 32.4,
                        threshold: 0.6,
                    },
                    ..Default::default()
                },
            ),
        ),
        (
            "look_directional_blur",
            Op::Look(
                full,
                Look {
                    directional_blur: Streak {
                        length: 54.0,
                        angle: 0.0,
                    },
                    ..Default::default()
                },
            ),
        ),
        (
            "look_directional_blur_30",
            Op::Look(
                full,
                Look {
                    directional_blur: Streak {
                        length: 54.0,
                        angle: 30.0,
                    },
                    ..Default::default()
                },
            ),
        ),
        (
            "look_zoom_blur",
            Op::Look(
                full,
                Look {
                    zoom_blur: Zoom {
                        amount: 0.2,
                        center: [0.0, 0.0],
                    },
                    ..Default::default()
                },
            ),
        ),
        (
            "look_spin_blur",
            Op::Look(
                full,
                Look {
                    spin_blur: Spin {
                        angle: 8.0,
                        center: [0.0, 0.0],
                    },
                    ..Default::default()
                },
            ),
        ),
        (
            "look_glow_mask",
            Op::Look(
                masked,
                Look {
                    glow: Glow {
                        amount: 0.6,
                        radius: 32.4,
                        threshold: 0.6,
                    },
                    ..Default::default()
                },
            ),
        ),
    ];
    let mut looked = look::Picture::default();
    let (before, after) = (
        Picture::scene(width, height, (0, 0)),
        Picture::scene(width, height, (24, -10)),
    );
    let mut motion = Motion::default();
    motion.estimate(&before.layer(), &after.layer());
    let mut found = Motion::default();
    let mut moment = Moment::default();
    let mut cases = cases;
    cases.push(("flow_estimate", Op::Estimate));
    cases.push(("flow_between", Op::Between));
    cases.push(("flow_moment", Op::Moment));
    // 40 pixels a frame at a half-frame shutter: 20 moments a pixel apart.
    cases.push(("motion_blur_pan", Op::Pan(20, 20.0)));
    // A zoom punch from 1 to 1.3 in 0.2 s, at its middle: 0.025 in half a
    // frame, 28 pixels at the corners.
    cases.push(("motion_blur_punch", Op::Punch(28, 0.025)));
    cases.push(("motion_blur_smear", Op::Smear));
    let mut exposure = cpu::Exposure::default();
    let mut mix = cpu::Mix::default();
    let mut exposed = look::Picture::default();
    let white = Picture {
        width,
        height,
        planes: [0, 1, 2].map(|p| vec![255; pictures[full].planes[p].len()]),
        alpha: None,
    };
    let mut moved = Picture::new(width, height, false);

    let threads = if alone {
        1
    } else {
        rayon::current_num_threads()
    };
    let (cw, ch) = (width / 2, height / 2);
    let mut y = vec![16u8; (width * height) as usize];
    let mut u = vec![128u8; (cw * ch) as usize];
    let mut v = vec![128u8; (cw * ch) as usize];
    for (name, op) in &cases {
        if !name.contains(filter.as_str()) {
            continue;
        }
        let mut run = || {
            match op {
                Op::Look(p, changes) => {
                    look::apply(&pictures[*p].layer(), changes, &mut looked);
                    return;
                }
                Op::Estimate => {
                    found.estimate(&before.layer(), &after.layer());
                    return;
                }
                Op::Between => {
                    let (a, b) = (before.layer(), after.layer());
                    flow::between(&a, &b, &motion, (2048, 2048), &mut moment, &mut looked);
                    return;
                }
                Op::Moment => {
                    let (a, b) = (before.layer(), after.layer());
                    moment.find(&a, &b, &motion, (2048, 2048));
                    return;
                }
                Op::Smear => {
                    let (a, b) = (before.layer(), after.layer());
                    flow::smear(&a, (&a, &b), &motion, flow::Along::First, 128, &mut looked);
                    return;
                }
                Op::Punch(count, zoom) => {
                    mix.start(width, height, false);
                    for i in 0..*count {
                        let scale = 1.0 + zoom * (i as f32 + 0.5) / *count as f32;
                        let (w, h) = (width as f32 * scale, height as f32 * scale);
                        let rect = Rect {
                            x: (width as f32 - w) / 2.0,
                            y: (height as f32 - h) / 2.0,
                            width: w,
                            height: h,
                        };
                        let cw = width.div_ceil(2);
                        let [py, pu, pv] = &mut moved.planes;
                        let mut canvas = Yuv420Mut {
                            width,
                            height,
                            planes: [py, pu, pv],
                            strides: [width, cw, cw],
                        };
                        cpu::draw(&mut canvas, &pictures[full].layer(), rect, 1.0);
                        mix.add(&moved.layer(), 1);
                    }
                    mix.finish(&mut looked);
                    return;
                }
                _ => {}
            }
            let mut target = Yuv420Mut {
                width,
                height,
                planes: [&mut y, &mut u, &mut v],
                strides: [width, cw, cw],
            };
            match op {
                Op::Clear => cpu::clear(&mut target, [16, 128, 128]),
                Op::Draw(p, rect, opacity) => {
                    cpu::draw(&mut target, &pictures[*p].layer(), *rect, *opacity)
                }
                Op::Rotated(p, rect, angle, opacity) => {
                    cpu::draw_rotated(&mut target, &pictures[*p].layer(), *rect, *angle, *opacity)
                }
                Op::Shadow(p, rect, angle, shadow) => {
                    let picture = &pictures[*p];
                    let alpha = picture.alpha.as_deref().map(|a| (a, picture.width));
                    cpu::draw_shadow(
                        &mut target,
                        alpha,
                        (picture.width, picture.height),
                        *rect,
                        *angle,
                        shadow,
                    )
                }
                Op::Pan(count, distance) => {
                    exposure.start(width, height);
                    for i in 0..*count {
                        let (mut picture, mut cover) = exposure.moment();
                        let rect = Rect {
                            x: distance * ((i as f32 + 0.5) / *count as f32 - 0.5),
                            y: 0.0,
                            width: width as f32,
                            height: height as f32,
                        };
                        cpu::draw(&mut picture, &pictures[full].layer(), rect, 1.0);
                        cpu::draw(&mut cover, &white.layer(), rect, 1.0);
                    }
                    exposure.finish(&mut exposed);
                    let whole = Rect {
                        x: 0.0,
                        y: 0.0,
                        width: width as f32,
                        height: height as f32,
                    };
                    cpu::draw(&mut target, &exposed.layer(), whole, 1.0);
                }
                Op::Look(..)
                | Op::Estimate
                | Op::Between
                | Op::Moment
                | Op::Smear
                | Op::Punch(..) => {
                    unreachable!("done above")
                }
            }
        };
        // Small cases repeat within a sample so the clock can see them.
        let repeat = if name.starts_with("caption") { 20 } else { 1 };
        let mut time = || {
            (0..samples + 3)
                .map(|_| {
                    let started = Instant::now();
                    for _ in 0..repeat {
                        run();
                    }
                    started.elapsed().as_secs_f64() * 1e6 / repeat as f64
                })
                .skip(3)
                .collect::<Vec<f64>>()
        };
        let mut times = match alone {
            true => pool.install(time),
            false => time(),
        };
        times.sort_by(f64::total_cmp);
        println!(
            "{name} {threads} {:.1} {:.1}",
            times[0],
            times[times.len() / 2]
        );
    }

    if gpu {
        let frame = pictures[full].layer();
        let placement = Placement {
            scale: [0.8, 0.8],
            ..Default::default()
        };
        let mut compositor = Compositor::new(width, height)?;
        let mut out = vec![0u8; (width * height * 4) as usize];
        for _ in 0..10 {
            compositor.render(&frame, placement, &mut out)?;
        }
        let frames = 200;
        let started = Instant::now();
        for _ in 0..frames {
            compositor.render(&frame, placement, &mut out)?;
        }
        let ms = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("{}", compositor.adapter());
        println!("{width}x{height}: {ms:.2} ms/frame upload + composite + readback");
    }
    Ok(())
}
