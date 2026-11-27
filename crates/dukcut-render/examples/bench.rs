//! Compositor throughput, case by case:
//! `cargo run --release -p dukcut-render --example bench [-- options] [filter]`.
//!
//! Options: `--threads N` (0, the default, for every core), `--samples N`,
//! `--gpu` to time the GPU compositor as well. Each case is timed `samples`
//! times and its minimum and median printed, one line per case, as
//! `case threads min_us median_us`.

use std::time::Instant;

use dukcut_render::cpu::{self, Rect, Shadow, Yuv420Mut};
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

enum Op {
    Clear,
    Draw(usize, Rect, f32),
    Rotated(usize, Rect, f32, f32),
    Shadow(usize, Rect, f32, Shadow),
    /// `look::apply` of a picture.
    Look(usize, Look<'static>),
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
    let (width, height) = (1920u32, 1080u32);
    let pictures = [
        Picture::new(1920, 1080, false),
        Picture::new(1920, 1080, true),
        Picture::new(1280, 720, false),
        Picture::new(800, 40, true),
    ];
    let (full, masked, small, caption) = (0, 1, 2, 3);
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

    // One thread runs as the engine's piece renderer does: inside a pool of
    // its own. More are called from outside the pool, like a lone render.
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build()?;
    let alone = threads == 1;
    if !alone {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build_global()?;
    }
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
            if let Op::Look(p, changes) = op {
                look::apply(&pictures[*p].layer(), changes, &mut looked);
                return;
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
                Op::Look(..) => unreachable!("applied above"),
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
