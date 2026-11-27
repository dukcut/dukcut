use super::*;
use crate::cpu::mix_pair;
use crate::look::Picture;

const WIDTH: u32 = 256;
const HEIGHT: u32 = 144;
const HALF: (u32, u32) = (2048, 2048);

/// The same pseudo-random byte for the same arguments everywhere.
fn hash(x: i64, y: i64, seed: u64) -> u8 {
    let mut z = (x as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
        .wrapping_add(seed.wrapping_mul(0x1656_67B1_9E37_79F9));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u8
}

/// A background with detail at several scales, defined everywhere.
fn ground(x: i64, y: i64) -> u8 {
    let (fx, fy) = (x as f64, y as f64);
    let waves = 120.0 + 40.0 * (fx / 9.3 + fy / 13.1).sin() + 25.0 * (fx / 4.1 - fy / 6.7).sin();
    (waves + (hash(x, y, 1) as f64 - 128.0) / 8.0).clamp(16.0, 235.0) as u8
}

/// A square with a contrasting pattern of 8×8 and 2×2 cells, at `(x, y)`
/// of its own.
fn tile(x: i64, y: i64) -> u8 {
    let coarse = hash(x / 8, y / 8, 7) as u32 * 130 / 255;
    let fine = hash(x / 2, y / 2, 8) as u32 * 80 / 255;
    (25 + coarse + fine) as u8
}

/// An owned picture.
struct Owned {
    width: u32,
    height: u32,
    planes: [Vec<u8>; 3],
}

impl Owned {
    /// A picture whose luma at `(x, y)` is `luma(x, y)` and whose chroma
    /// follows it.
    fn new(width: u32, height: u32, luma: impl Fn(i64, i64) -> u8) -> Self {
        let (w, h) = (width as i64, height as i64);
        let (cw, ch) = ((w + 1) / 2, (h + 1) / 2);
        let y = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| luma(x, y))
            .collect();
        let chroma = |shift: u8| {
            (0..ch)
                .flat_map(|y| (0..cw).map(move |x| (x, y)))
                .map(|(x, y)| luma(2 * x, 2 * y) / 2 + shift)
                .collect()
        };
        Owned {
            width,
            height,
            planes: [y, chroma(30), chroma(60)],
        }
    }

    fn view(&self) -> Yuv420<'_> {
        let cw = self.width.div_ceil(2);
        Yuv420 {
            width: self.width,
            height: self.height,
            planes: [&self.planes[0], &self.planes[1], &self.planes[2]],
            strides: [self.width, cw, cw],
            alpha: None,
        }
    }
}

/// The background with a `size` square at `at` over it.
fn scene(at: (i64, i64), size: i64) -> Owned {
    Owned::new(WIDTH, HEIGHT, |x, y| {
        let (sx, sy) = (x - at.0, y - at.1);
        match (0..size).contains(&sx) && (0..size).contains(&sy) {
            true => tile(sx, sy),
            false => ground(x, y),
        }
    })
}

fn motion_of(a: &Owned, b: &Owned) -> Motion {
    let mut motion = Motion::default();
    motion.estimate(&a.view(), &b.view());
    motion
}

fn draw(a: &Owned, b: &Owned, motion: &Motion, weights: (u32, u32)) -> Picture {
    let mut out = Picture::default();
    between(
        &a.view(),
        &b.view(),
        motion,
        weights,
        &mut Moment::default(),
        &mut out,
    );
    out
}

fn crossfade(a: &Owned, b: &Owned, weights: (u32, u32)) -> Picture {
    let mut out = Picture::default();
    mix_pair(&a.view(), &b.view(), weights, &mut out);
    out
}

/// Mean absolute difference of luma over the pixels `within` keeps.
fn error(found: &Picture, expected: &Owned, within: impl Fn(i64, i64) -> bool) -> f64 {
    let within = &within;
    let (mut sum, mut count) = (0u64, 0u64);
    for y in 0..HEIGHT as i64 {
        for x in 0..WIDTH as i64 {
            if within(x, y) {
                let i = (y * WIDTH as i64 + x) as usize;
                sum += found.planes[0][i].abs_diff(expected.planes[0][i]) as u64;
                count += 1;
            }
        }
    }
    sum as f64 / count.max(1) as f64
}

/// Whether a pixel is inside the rectangle `(x, y, width, height)` shrunk
/// by `margin` on every side (grown when negative).
fn within((x, y, w, h): (i64, i64, i64, i64), margin: i64) -> impl Fn(i64, i64) -> bool {
    move |px, py| {
        (x + margin..x + w - margin).contains(&px) && (y + margin..y + h - margin).contains(&py)
    }
}

fn everywhere(_: i64, _: i64) -> bool {
    true
}

#[test]
fn a_translating_square_is_found_and_drawn_halfway() {
    for (dx, dy) in [(8, 0), (24, -12), (60, 40)] {
        let size = 48;
        let start = (60, 60 - dy.max(0));
        let (a, b) = (
            scene(start, size),
            scene((start.0 + dx, start.1 + dy), size),
        );
        let motion = motion_of(&a, &b);
        assert!(motion.is_usable(), "({dx}, {dy})");
        // Every block wholly inside the square, to within half a pixel.
        let (cols, rows) = motion.forward.grid();
        let mut inside = 0;
        for row in 0..rows {
            for col in 0..cols {
                let (x, y) = ((col * BLOCK) as i64, (row * BLOCK) as i64);
                if x < start.0 || y < start.1 || x + 8 > start.0 + size || y + 8 > start.1 + size {
                    continue;
                }
                inside += 1;
                let v = motion.forward.vector(col, row);
                let off = [v[0] - dx as i32 * UNIT, v[1] - dy as i32 * UNIT];
                assert!(
                    off[0].abs() <= UNIT / 2 && off[1].abs() <= UNIT / 2,
                    "({dx}, {dy}): block ({col}, {row}) moves {v:?}"
                );
            }
        }
        assert!(inside >= 16);
        let halfway = scene((start.0 + dx / 2, start.1 + dy / 2), size);
        let drawn = draw(&a, &b, &motion, HALF);
        let faded = crossfade(&a, &b, HALF);
        // Over the stretch both squares span, where the two differ.
        let span = within(
            (
                start.0.min(start.0 + dx),
                start.1.min(start.1 + dy),
                size + dx.abs(),
                size + dy.abs(),
            ),
            0,
        );
        let (flow, blend) = (
            error(&drawn, &halfway, &span),
            error(&faded, &halfway, &span),
        );
        let inside = error(
            &drawn,
            &halfway,
            within((start.0 + dx / 2, start.1 + dy / 2, size, size), 2),
        );
        assert!(
            flow < 4.0 && flow * 6.0 < blend && inside < 1.0,
            "({dx}, {dy}): flow is {flow:.2} off ({inside:.2} inside the square), the cross-fade {blend:.2}"
        );
    }
}

#[test]
fn a_pan_moves_the_whole_picture() {
    let (dx, dy) = (16, -8);
    let at =
        |shift: (i64, i64)| Owned::new(WIDTH, HEIGHT, move |x, y| ground(x - shift.0, y - shift.1));
    let (a, b, halfway) = (at((0, 0)), at((dx, dy)), at((dx / 2, dy / 2)));
    let motion = motion_of(&a, &b);
    let drawn = draw(&a, &b, &motion, HALF);
    // Away from the edges, where content comes into the picture.
    let inner = |x: i64, y: i64| {
        (16..WIDTH as i64 - 16).contains(&x) && (16..HEIGHT as i64 - 16).contains(&y)
    };
    let (flow, blend) = (
        error(&drawn, &halfway, inner),
        error(&crossfade(&a, &b, HALF), &halfway, inner),
    );
    assert!(
        flow < 1.0 && flow * 8.0 < blend,
        "flow {flow:.2}, cross-fade {blend:.2}"
    );
    // A quarter of the way, from the other weights.
    let quarter = draw(&a, &b, &motion, (3072, 1024));
    let quarter_way = at((dx / 4, dy / 4));
    let (flow, blend) = (
        error(&quarter, &quarter_way, inner),
        error(&crossfade(&a, &b, (3072, 1024)), &quarter_way, inner),
    );
    assert!(
        flow < 1.0 && flow * 8.0 < blend,
        "a quarter of the way: flow {flow:.2}, cross-fade {blend:.2}"
    );
}

#[test]
fn a_still_picture_is_the_cross_fade() {
    let a = Owned::new(WIDTH, HEIGHT, ground);
    let b = Owned::new(WIDTH, HEIGHT, |x, y| {
        ground(x, y).saturating_add(hash(x, y, 9) % 3)
    });
    let motion = motion_of(&a, &b);
    assert!(motion.is_usable());
    for weights in [HALF, (1000, 3096), (4095, 1), (3, 5)] {
        let (drawn, faded) = (draw(&a, &b, &motion, weights), crossfade(&a, &b, weights));
        assert!(drawn.planes == faded.planes, "{weights:?}");
    }
    // With weight on one picture only, that picture.
    let only = draw(&a, &b, &motion, (4096, 0));
    assert_eq!(only.planes, a.planes);
}

#[test]
fn a_static_overlay_stays_where_it_is_over_a_moving_background() {
    let (dx, dy) = (12, 4);
    // A bright frame with dark marks in it, as a score or a health bar.
    let hud = |x: i64, y: i64| -> Option<u8> {
        let (hx, hy) = (x - 24, y - 100);
        ((0..96).contains(&hx) && (0..24).contains(&hy)).then(|| {
            match (hx / 3) % 4 == 0 && (6..18).contains(&hy) {
                true => 30,
                false => 220,
            }
        })
    };
    let at = |shift: (i64, i64)| {
        Owned::new(WIDTH, HEIGHT, move |x, y| {
            hud(x, y).unwrap_or_else(|| ground(x - shift.0, y - shift.1))
        })
    };
    let (a, b, halfway) = (at((0, 0)), at((dx, dy)), at((dx / 2, dy / 2)));
    let motion = motion_of(&a, &b);
    let drawn = draw(&a, &b, &motion, HALF);
    // The overlay to the pixel away from its edges, where a pixel or two
    // of what it covers on one side may show; the background moved
    // halfway.
    let on = |x: i64, y: i64| hud(x, y).is_some();
    let (whole, inside) = (
        error(&drawn, &halfway, on),
        error(&drawn, &halfway, within((24, 100, 96, 24), 2)),
    );
    assert!(
        inside == 0.0 && whole < 2.0,
        "the overlay is {inside:.2} off inside, {whole:.2} in all"
    );
    let inner = |x: i64, y: i64| {
        (16..WIDTH as i64 - 16).contains(&x) && (16..HEIGHT as i64 - 16).contains(&y) && !on(x, y)
    };
    let background = error(&drawn, &halfway, inner);
    assert!(background < 2.0, "the background is {background:.2} off");
}

#[test]
fn unrelated_pictures_are_cross_faded() {
    // A cut in the source: noise, then other noise.
    let a = Owned::new(WIDTH, HEIGHT, |x, y| hash(x, y, 5));
    let b = Owned::new(WIDTH, HEIGHT, |x, y| hash(x, y, 6));
    let motion = motion_of(&a, &b);
    assert!(!motion.is_usable());
    for weights in [HALF, (1000, 3096)] {
        assert!(draw(&a, &b, &motion, weights).planes == crossfade(&a, &b, weights).planes);
    }
    // Two unrelated scenes with detail.
    let c = scene((40, 40), 48);
    let d = Owned::new(WIDTH, HEIGHT, |x, y| tile(x * 3 + 7, y * 2 + 1));
    let motion = motion_of(&c, &d);
    assert!(!motion.is_usable());
    assert!(draw(&c, &d, &motion, HALF).planes == crossfade(&c, &d, HALF).planes);
}

#[test]
fn a_square_passing_over_a_background_leaves_no_ghost() {
    let size = 40;
    let (start, end, middle) = ((40, 50), (100, 50), (70, 50));
    let (a, b, halfway) = (scene(start, size), scene(end, size), scene(middle, size));
    let motion = motion_of(&a, &b);
    let drawn = draw(&a, &b, &motion, HALF);
    // Where the square was and will be, the background only: away from
    // the square's edges no more than a few levels off on average, where
    // the cross-fade shows half the square.
    let square = |at: (i64, i64), margin: i64| within((at.0, at.1, size, size), margin);
    let now = square(middle, -2);
    let (was, will) = (square(start, 2), square(end, 2));
    let ghost_start = error(&drawn, &halfway, |x, y| was(x, y) && !now(x, y));
    let ghost_end = error(&drawn, &halfway, |x, y| will(x, y) && !now(x, y));
    let faded = crossfade(&a, &b, HALF);
    let blend_ghost = error(&faded, &halfway, |x, y| was(x, y) && !now(x, y));
    assert!(
        ghost_start < 2.0 && ghost_end < 2.0 && blend_ghost > 15.0,
        "ghosts {ghost_start:.2} and {ghost_end:.2} (the cross-fade's {blend_ghost:.2})"
    );
    // The square itself, away from its edges, and everything around.
    let (inside, whole) = (
        error(&drawn, &halfway, square(middle, 2)),
        error(&drawn, &halfway, everywhere),
    );
    assert!(
        inside < 1.0 && whole < 1.0,
        "the square is {inside:.2} off, the picture {whole:.2}"
    );
}

#[test]
fn the_same_on_one_thread_and_on_many() {
    let (a, b) = (scene((50, 40), 48), scene((80, 30), 48));
    let run = || {
        let motion = motion_of(&a, &b);
        let drawn = draw(&a, &b, &motion, (1365, 2731));
        (
            motion.forward.vectors.clone(),
            motion.backward.vectors.clone(),
            drawn.planes,
        )
    };
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let many = rayon::ThreadPoolBuilder::new()
        .num_threads(7)
        .build()
        .unwrap();
    let first = one.install(run);
    assert!(first == many.install(run));
    assert!(first == one.install(run));
    assert!(first == many.install(run));
}

#[test]
fn small_and_odd_pictures_do_not_fail() {
    for (w, h) in [(1, 1), (7, 5), (15, 40), (16, 16), (17, 33), (61, 23)] {
        let a = Owned::new(w, h, |x, y| hash(x, y, 1));
        let b = Owned::new(w, h, |x, y| hash(x + 1, y, 1));
        let motion = motion_of(&a, &b);
        let drawn = draw(&a, &b, &motion, HALF);
        assert_eq!((drawn.width, drawn.height), (w, h));
        assert_eq!(drawn.planes[0].len(), (w * h) as usize);
        assert_eq!(
            drawn.planes[1].len(),
            (w.div_ceil(2) * h.div_ceil(2)) as usize
        );
    }
}

#[test]
fn a_thin_still_outline_over_a_panning_background_stays_whole() {
    // A 4-pixel frame, as a HUD's, over a background that pans 20 pixels
    // a frame: the background's motion matches on both sides of the line
    // too, so only the pixels themselves show it stands still.
    let ring = |x: i64, y: i64| {
        let (bx, by) = (x - 170, y - 20);
        let inside = (0..60).contains(&bx) && (0..60).contains(&by);
        inside && !((4..56).contains(&bx) && (4..56).contains(&by))
    };
    let at = |s: (i64, i64)| {
        Owned::new(WIDTH, HEIGHT, move |x, y| match ring(x, y) {
            true => 81,
            false => ground(x - s.0, y - s.1),
        })
    };
    let (a, b) = (at((0, 0)), at((-20, -5)));
    let motion = motion_of(&a, &b);
    let drawn = draw(&a, &b, &motion, HALF);
    let (mut on, mut kept) = (0, 0);
    for y in 0..HEIGHT as i64 {
        for x in 0..WIDTH as i64 {
            if ring(x, y) {
                on += 1;
                kept += (drawn.planes[0][(y * WIDTH as i64 + x) as usize].abs_diff(81) <= 4) as u32;
            }
        }
    }
    // To within 4 (two samples rounded), nearly all of it.
    assert!(
        kept * 100 >= on * 97,
        "{kept} of {on} pixels of the outline kept"
    );
}

/// `picture` smeared from `a` to `b` by `length`, or `None` when there was
/// nothing to follow.
fn smeared(a: &Owned, b: &Owned, along: Along<'_>, length: u32) -> Option<Picture> {
    let motion = motion_of(a, b);
    let picture = match along {
        Along::Second => b.view(),
        _ => a.view(),
    };
    let mut out = Picture::default();
    smear(
        &picture,
        (&a.view(), &b.view()),
        &motion,
        along,
        length,
        &mut out,
    )
    .then_some(out)
}

/// `picture`'s luma averaged along `(dx, dy)` pixels centred on each
/// pixel, finely and bilinearly: a box blur along the motion.
fn boxed(picture: &Owned, (dx, dy): (f64, f64)) -> Owned {
    let (w, h) = (picture.width as i64, picture.height as i64);
    let at = |x: i64, y: i64| {
        picture.planes[0][(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize] as f64
    };
    let bilinear = |x: f64, y: f64| {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
        let bottom = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
        top * (1.0 - fy) + bottom * fy
    };
    const FINE: usize = 64;
    Owned::new(picture.width, picture.height, |x, y| {
        let sum: f64 = (0..FINE)
            .map(|k| {
                let t = (k as f64 + 0.5) / FINE as f64 - 0.5;
                bilinear(x as f64 + dx * t, y as f64 + dy * t)
            })
            .sum();
        (sum / FINE as f64).round() as u8
    })
}

#[test]
fn a_pan_is_smeared_like_a_box_blur_along_it() {
    let shift = (6, 2);
    let a = Owned::new(WIDTH, HEIGHT, ground);
    let b = Owned::new(WIDTH, HEIGHT, |x, y| ground(x - shift.0, y - shift.1));
    // A shutter open the whole way from a to b: 6 by 2 pixels.
    let found = smeared(&a, &b, Along::First, 256).unwrap();
    let expected = boxed(&a, (shift.0 as f64, shift.1 as f64));
    let inside = within((0, 0, WIDTH as i64, HEIGHT as i64), 12);
    let off = error(&found, &expected, &inside);
    let unblurred = error(&found, &a, &inside);
    assert!(
        off < 1.0 && unblurred > 4.0 * off,
        "{off:.2} off the box blur, {unblurred:.2} off the picture"
    );
    // Half the shutter, half as far.
    let half = smeared(&a, &b, Along::First, 128).unwrap();
    let off = error(&half, &boxed(&a, (3.0, 1.0)), &inside);
    assert!(off < 1.0, "{off:.2}");
    // The second picture is smeared along the same motion, the other way.
    let second = smeared(&a, &b, Along::Second, 256).unwrap();
    let off = error(&second, &boxed(&b, (6.0, 2.0)), &inside);
    assert!(off < 1.0, "{off:.2}");
}

/// How far, along row `y`, `found` differs from the background from
/// `from` on: the first and last columns more than `by` off it.
fn extent(found: &Picture, y: i64, by: u8) -> (i64, i64) {
    let off: Vec<i64> = (0..WIDTH as i64)
        .filter(|&x| found.planes[0][(y * WIDTH as i64 + x) as usize].abs_diff(ground(x, y)) > by)
        .collect();
    (off[0], off[off.len() - 1])
}

#[test]
fn a_moving_square_streaks_beyond_its_outline_and_the_ground_stays_sharp() {
    let (size, from, step) = (40, (80, 50), 12);
    let a = scene(from, size);
    let b = scene((from.0 + step, from.1), size);
    // Half a frame's shutter: 6 pixels, 3 each side of where it is, so
    // the square covers the pixel 2 beyond its edges a sixth of the time
    // and the one 3 beyond not at all. Blocks at its edges are matched
    // pixel by pixel, which is right for most rows and off by a few
    // pixels for some: never further than the square moves (into what
    // the next frame covers).
    let found = smeared(&a, &b, Along::First, 128).unwrap();
    let end = from.0 + size - 1;
    let rows: Vec<(i64, i64)> = (from.1 + 2..from.1 + size - 2)
        .map(|y| extent(&found, y, 4))
        .collect();
    let median = |mut values: Vec<i64>| {
        values.sort_unstable();
        values[values.len() / 2]
    };
    let lefts: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let rights: Vec<i64> = rows.iter().map(|r| r.1).collect();
    assert!(
        (from.0 - 3..=from.0 - 2).contains(&median(lefts.clone())),
        "{lefts:?}"
    );
    assert!(
        (end + 2..=end + 3).contains(&median(rights.clone())),
        "{rights:?}"
    );
    let near = |values: &[i64], want: i64| values.iter().filter(|v| (*v - want).abs() <= 1).count();
    assert!(near(&lefts, from.0 - 2) * 3 >= lefts.len() * 2, "{lefts:?}");
    assert!(near(&rights, end + 3) * 3 >= rights.len() * 2, "{rights:?}");
    assert!(
        lefts.iter().all(|x| (from.0 - 3..=from.0 + 2).contains(x)),
        "{lefts:?}"
    );
    assert!(
        rights.iter().all(|x| (end - 1..=end + step).contains(x)),
        "{rights:?}"
    );
    // Inside, each row of the square is its texture smeared 6 pixels.
    let inside = within((from.0, from.1, size, size), 4);
    let off = error(&found, &boxed(&a, (6.0, 0.0)), &inside);
    assert!(off < 2.0, "{off:.2}");
    // The ground away from the square is as it was, to the bit.
    let far = |x: i64, y: i64| !within((from.0, from.1, size, size), -12)(x, y);
    assert_eq!(error(&found, &a, far), 0.0);
}

#[test]
fn a_still_overlay_stays_sharp_over_a_pan_and_unrelated_frames_are_not_smeared() {
    // A bar that stays where it is while the ground pans under it.
    let bar = |x: i64, y: i64| (40..200).contains(&x) && (60..76).contains(&y);
    let frame = |shift: i64| {
        Owned::new(WIDTH, HEIGHT, move |x, y| match bar(x, y) {
            true => 30 + hash(x / 2, y / 2, 5) / 2,
            false => ground(x - shift, y),
        })
    };
    let (a, b) = (frame(0), frame(8));
    let found = smeared(&a, &b, Along::First, 256).unwrap();
    // The bar, but for a pixel at its edges, is as it was.
    let bar_inside = within((40, 60, 160, 16), 1);
    assert_eq!(error(&found, &a, &bar_inside), 0.0);
    // The ground around it is smeared.
    let ground_only = |x: i64, y: i64| {
        !within((40, 60, 160, 16), -6)(x, y)
            && within((0, 0, WIDTH as i64, HEIGHT as i64), 12)(x, y)
    };
    assert!(error(&found, &a, ground_only) > 3.0);
    // Nothing moves: the picture as it is.
    let still = smeared(&a, &a, Along::First, 256).unwrap();
    assert_eq!(error(&still, &a, everywhere), 0.0);
    assert_eq!(still.planes, a.planes);
    // Unrelated pictures, a shutter of 0: nothing to follow.
    let other = Owned::new(WIDTH, HEIGHT, |x, y| hash(x, y, 99));
    assert!(smeared(&a, &other, Along::First, 256).is_none());
    assert!(smeared(&a, &b, Along::First, 0).is_none());
}
