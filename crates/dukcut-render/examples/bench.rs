//! Compositor-only throughput: `cargo run --release -p dukcut-render --example bench [width height]`.

use std::time::Instant;

use dukcut_render::cpu::{self, Rect, Yuv420Mut};
use dukcut_render::{Compositor, Placement, Yuv420};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u32>());
    let width = args.next().transpose()?.unwrap_or(1920);
    let height = args.next().transpose()?.unwrap_or(1080);

    let luma: Vec<u8> = (0..width * height).map(|i| (i % 251) as u8).collect();
    let chroma = vec![128u8; (width / 2 * height / 2) as usize];
    let frame = Yuv420 {
        width,
        height,
        planes: [&luma, &chroma, &chroma],
        strides: [width, width / 2, width / 2],
        alpha: None,
    };
    let placement = Placement {
        scale: [0.8, 0.8],
        ..Default::default()
    };
    let frames = 200;
    let (mut y, mut u, mut v) = (luma.clone(), chroma.clone(), chroma.clone());
    let rect = Rect {
        x: width as f32 * 0.1,
        y: height as f32 * 0.1,
        width: width as f32 * 0.8,
        height: height as f32 * 0.8,
    };
    let started = Instant::now();
    for _ in 0..frames {
        let mut target = Yuv420Mut {
            width,
            height,
            planes: [&mut y, &mut u, &mut v],
            strides: [width, width / 2, width / 2],
        };
        cpu::clear(&mut target, [16, 128, 128]);
        cpu::draw(&mut target, &frame, rect, 1.0);
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!("CPU, {} threads", rayon::current_num_threads());
    println!(
        "{width}x{height}: {ms:.2} ms/frame ({:.0} fps) composite",
        1000.0 / ms
    );

    // The same layer turned, and with a soft shadow under it.
    let started = Instant::now();
    for _ in 0..frames {
        let mut target = Yuv420Mut {
            width,
            height,
            planes: [&mut y, &mut u, &mut v],
            strides: [width, width / 2, width / 2],
        };
        cpu::clear(&mut target, [16, 128, 128]);
        cpu::draw_rotated(&mut target, &frame, rect, 10f32.to_radians(), 1.0);
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!(
        "{width}x{height}: {ms:.2} ms/frame ({:.0} fps) composite turned 10°",
        1000.0 / ms
    );
    let shadow = cpu::Shadow {
        color: [16, 128, 128],
        opacity: 0.5,
        offset: [0.0, height as f32 * 0.01],
        blur: height as f32 * 0.01,
    };
    let started = Instant::now();
    for _ in 0..frames {
        let mut target = Yuv420Mut {
            width,
            height,
            planes: [&mut y, &mut u, &mut v],
            strides: [width, width / 2, width / 2],
        };
        cpu::clear(&mut target, [16, 128, 128]);
        cpu::draw_shadow(&mut target, None, (width, height), rect, 0.0, &shadow);
        cpu::draw(&mut target, &frame, rect, 1.0);
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!(
        "{width}x{height}: {ms:.2} ms/frame ({:.0} fps) composite with a shadow",
        1000.0 / ms
    );

    let mut compositor = Compositor::new(width, height)?;
    let mut out = vec![0u8; (width * height * 4) as usize];

    for _ in 0..10 {
        compositor.render(&frame, placement, &mut out)?;
    }
    let started = Instant::now();
    for _ in 0..frames {
        compositor.render(&frame, placement, &mut out)?;
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!("{}", compositor.adapter());
    println!(
        "{width}x{height}: {ms:.2} ms/frame ({:.0} fps) upload + composite + readback",
        1000.0 / ms
    );
    Ok(())
}
