use super::*;
use crate::project::GradientStop;

fn keys(json: &str) -> Animated<f64> {
    serde_json::from_str(json).unwrap()
}

#[test]
fn a_speed_adds_up_to_the_source_it_plays() {
    assert_eq!(Animated::Fixed(2.0).integral(1.5), 3.0);
    // 1× until 1 s, up to 3× by 3 s, 3× from then on; also before 0.
    let ramp = keys(r#"[{"t": 1, "v": 1}, {"t": 3, "v": 3}]"#);
    for (seconds, played) in [(-2.0, -2.0), (1.0, 1.0), (2.0, 2.5), (3.0, 5.0), (4.0, 8.0)] {
        assert!((ramp.integral(seconds) - played).abs() < 1e-12, "{seconds}");
        assert!(
            (ramp.seconds_for(played) - seconds).abs() < 1e-9,
            "{seconds}"
        );
    }
    // Every ease adds up to what its own curve gives, step by step.
    for ease in ["linear", "in", "out", "in_out", "hold"] {
        let ramp = keys(&format!(
            r#"[{{"t": 0.5, "v": 0.5, "ease": "{ease}"}}, {{"t": 2.5, "v": 4}}]"#
        ));
        let steps = 200_000;
        let summed: f64 = (0..steps)
            .map(|n| ramp.at((n as f64 + 0.5) * 3.0 / steps as f64).unwrap() * 3.0 / steps as f64)
            .sum();
        assert!((ramp.integral(3.0) - summed).abs() < 1e-4, "{ease}");
    }
}

fn ease(json: &str) -> Ease {
    serde_json::from_str(json).unwrap()
}

/// Every named curve, as written.
const NAMES: [&str; 35] = [
    "linear",
    "in",
    "out",
    "in_out",
    "hold",
    "in_sine",
    "out_sine",
    "in_out_sine",
    "in_quad",
    "out_quad",
    "in_out_quad",
    "in_cubic",
    "out_cubic",
    "in_out_cubic",
    "in_quart",
    "out_quart",
    "in_out_quart",
    "in_quint",
    "out_quint",
    "in_out_quint",
    "in_expo",
    "out_expo",
    "in_out_expo",
    "in_circ",
    "out_circ",
    "in_out_circ",
    "in_back",
    "out_back",
    "in_out_back",
    "in_elastic",
    "out_elastic",
    "in_out_elastic",
    "in_bounce",
    "out_bounce",
    "in_out_bounce",
];

/// The easings.net formulas, written out again independently.
fn reference(name: &str, x: f64) -> f64 {
    use std::f64::consts::PI;
    let (c1, c4, c5) = (1.70158, 2.0 * PI / 3.0, 2.0 * PI / 4.5);
    let (c2, c3) = (c1 * 1.525, c1 + 1.0);
    let out_bounce = |x: f64| {
        let (n1, d1) = (7.5625, 2.75);
        if x < 1.0 / d1 {
            n1 * x * x
        } else if x < 2.0 / d1 {
            n1 * (x - 1.5 / d1) * (x - 1.5 / d1) + 0.75
        } else if x < 2.5 / d1 {
            n1 * (x - 2.25 / d1) * (x - 2.25 / d1) + 0.9375
        } else {
            n1 * (x - 2.625 / d1) * (x - 2.625 / d1) + 0.984375
        }
    };
    let p = f64::powf;
    match name {
        "linear" => x,
        "in_sine" => 1.0 - (x * PI / 2.0).cos(),
        "out_sine" => (x * PI / 2.0).sin(),
        "in_out_sine" => -((PI * x).cos() - 1.0) / 2.0,
        "in_quad" => x * x,
        "out_quad" => 1.0 - (1.0 - x) * (1.0 - x),
        "in_out_quad" if x < 0.5 => 2.0 * x * x,
        "in_out_quad" => 1.0 - p(-2.0 * x + 2.0, 2.0) / 2.0,
        "in" | "in_cubic" => x * x * x,
        "out" | "out_cubic" => 1.0 - p(1.0 - x, 3.0),
        "in_out" | "in_out_cubic" if x < 0.5 => 4.0 * x * x * x,
        "in_out" | "in_out_cubic" => 1.0 - p(-2.0 * x + 2.0, 3.0) / 2.0,
        "in_quart" => p(x, 4.0),
        "out_quart" => 1.0 - p(1.0 - x, 4.0),
        "in_out_quart" if x < 0.5 => 8.0 * p(x, 4.0),
        "in_out_quart" => 1.0 - p(-2.0 * x + 2.0, 4.0) / 2.0,
        "in_quint" => p(x, 5.0),
        "out_quint" => 1.0 - p(1.0 - x, 5.0),
        "in_out_quint" if x < 0.5 => 16.0 * p(x, 5.0),
        "in_out_quint" => 1.0 - p(-2.0 * x + 2.0, 5.0) / 2.0,
        "in_expo" => p(2.0, 10.0 * x - 10.0),
        "out_expo" => 1.0 - p(2.0, -10.0 * x),
        "in_out_expo" if x < 0.5 => p(2.0, 20.0 * x - 10.0) / 2.0,
        "in_out_expo" => (2.0 - p(2.0, -20.0 * x + 10.0)) / 2.0,
        "in_circ" => 1.0 - (1.0 - x * x).sqrt(),
        "out_circ" => (1.0 - (x - 1.0) * (x - 1.0)).sqrt(),
        "in_out_circ" if x < 0.5 => (1.0 - (1.0 - 4.0 * x * x).sqrt()) / 2.0,
        "in_out_circ" => ((1.0 - p(-2.0 * x + 2.0, 2.0)).sqrt() + 1.0) / 2.0,
        "in_back" => c3 * x * x * x - c1 * x * x,
        "out_back" => 1.0 + c3 * p(x - 1.0, 3.0) + c1 * p(x - 1.0, 2.0),
        "in_out_back" if x < 0.5 => p(2.0 * x, 2.0) * ((c2 + 1.0) * 2.0 * x - c2) / 2.0,
        "in_out_back" => (p(2.0 * x - 2.0, 2.0) * ((c2 + 1.0) * (x * 2.0 - 2.0) + c2) + 2.0) / 2.0,
        "in_elastic" => -p(2.0, 10.0 * x - 10.0) * ((x * 10.0 - 10.75) * c4).sin(),
        "out_elastic" => p(2.0, -10.0 * x) * ((x * 10.0 - 0.75) * c4).sin() + 1.0,
        "in_out_elastic" if x < 0.5 => {
            -(p(2.0, 20.0 * x - 10.0) * ((20.0 * x - 11.125) * c5).sin()) / 2.0
        }
        "in_out_elastic" => p(2.0, -20.0 * x + 10.0) * ((20.0 * x - 11.125) * c5).sin() / 2.0 + 1.0,
        "in_bounce" => 1.0 - out_bounce(1.0 - x),
        "out_bounce" => out_bounce(x),
        "in_out_bounce" if x < 0.5 => (1.0 - out_bounce(1.0 - 2.0 * x)) / 2.0,
        "in_out_bounce" => (1.0 + out_bounce(2.0 * x - 1.0)) / 2.0,
        _ => unreachable!("{name}"),
    }
}

#[test]
fn named_eases_follow_the_easings_net_formulas() {
    for name in NAMES.into_iter().filter(|name| *name != "hold") {
        let curve = ease(&format!("{name:?}"));
        assert_eq!(curve.apply(0.0), 0.0, "{name}");
        assert_eq!(curve.apply(1.0), 1.0, "{name}");
        for n in 1..1000 {
            let x = n as f64 / 1000.0;
            assert!(
                (curve.apply(x) - reference(name, x)).abs() < 1e-12,
                "{name} at {x}: {} instead of {}",
                curve.apply(x),
                reference(name, x)
            );
        }
        // A curve that neither overshoots nor bounces never turns back.
        if !curve.overshoots() && !name.contains("bounce") {
            for n in 0..1000 {
                let (a, b) = (n as f64 / 1000.0, (n + 1) as f64 / 1000.0);
                assert!(curve.apply(b) >= curve.apply(a), "{name} at {a}");
            }
        }
        // Bounces stay between the keys; only back and elastic leave them.
        let leaves = (0..=1000)
            .map(|n| curve.apply(n as f64 / 1000.0))
            .any(|v| !(0.0..=1.0).contains(&v));
        assert_eq!(leaves, curve.overshoots(), "{name}");
    }
    // A few values worked out by hand.
    for (name, x, value) in [
        ("in_quad", 0.5, 0.25),
        ("out_quad", 0.5, 0.75),
        ("in_out_quad", 0.25, 0.125),
        ("in_quart", 0.5, 0.0625),
        ("out_quint", 0.5, 1.0 - 1.0 / 32.0),
        ("in_expo", 0.5, 1.0 / 32.0),
        ("out_expo", 0.5, 1.0 - 1.0 / 32.0),
        ("in_out_sine", 0.5, 0.5),
        ("out_circ", 0.5, 0.75f64.sqrt()),
        ("in_back", 0.5, 2.70158 / 8.0 - 1.70158 / 4.0),
        ("out_bounce", 0.5, 0.765625),
    ] {
        assert!(
            (ease(&format!("{name:?}")).apply(x) - value).abs() < 1e-12,
            "{name}"
        );
    }
    assert_eq!(ease(r#""hold""#).apply(0.7), 0.0);
    // Out of their range, progress is held at the ends.
    assert_eq!(ease(r#""out_back""#).apply(1.5), 1.0);
    assert_eq!(ease(r#""out_back""#).apply(-0.5), 0.0);
}

#[test]
fn the_first_eases_are_the_cubic_ones_and_unchanged() {
    // Values of `apply` and `area` as they were before more eases came,
    // to the bit.
    let pinned: [(&str, f64, u64, u64); 9] = [
        ("in", 0.1, 0x3f50624dd2f1a9fd, 0x3efa36e2eb1c4330),
        ("in", 1.0 / 3.0, 0x3fa2f684bda12f68, 0x3f6948b0fcd6e9e0),
        ("in", 0.7, 0x3fd5f3b645a1cabf, 0x3faebb98c7e2823e),
        ("out", 1.0 / 3.0, 0x3fe684bda12f684b, 0x3fc0fcd6e9e06523),
        ("out", 0.7, 0x3fef22d0e5604189, 0x3fdcedfa43fe5c91),
        ("out", 0.9, 0x3feff7ced916872b, 0x3fe4cd013a92a306),
        ("in_out", 0.1, 0x3f70624dd2f1a9fd, 0x3f1a36e2eb1c4330),
        ("in_out", 1.0 / 3.0, 0x3fc2f684bda12f68, 0x3f8948b0fcd6e9e0),
        ("in_out", 0.7, 0x3fec8b4395810624, 0x3fcaa305532617c0),
    ];
    for (name, x, apply, area) in pinned {
        for name in [name.to_string(), format!("{name}_cubic")] {
            let curve = ease(&format!("{name:?}"));
            assert_eq!(curve.apply(x).to_bits(), apply, "{name} at {x}");
            assert_eq!(curve.area(x).to_bits(), area, "{name} at {x}");
        }
    }
    assert_eq!(ease(r#""linear""#).area(0.1).to_bits(), 0x3f747ae147ae147c);
    assert_eq!(ease(r#""hold""#).area(0.5), 0.0);
    let ramp = keys(
        r#"[{"t": 0, "v": 1, "ease": "in_out"}, {"t": 1, "v": 4, "ease": "hold"}, {"t": 2, "v": 4, "ease": "out"}, {"t": 3, "v": 1, "ease": "in"}, {"t": 4, "v": 2}]"#,
    );
    for (seconds, played, back) in [
        (0.3, 0x3fd4c154c985f06f, 0x3fd3333333333332),
        (1.7, 0x4015333333333333, 0x3ffb333333333332),
        (2.5, 0x401ed00000000000, 0x4004000000000000),
        (3.3, 0x40211aa305532618, 0x400a666666666666),
        (5.0, 0x4027000000000000, 0x4014000000000000),
    ] {
        let total = ramp.integral(seconds);
        assert_eq!(total.to_bits(), played, "{seconds}");
        assert_eq!(ramp.seconds_for(total).to_bits(), back, "{seconds}");
    }
    // Cache keys are made from this.
    assert_eq!(
        format!("{ramp:?}"),
        "Keys([Key { t: 0.0, v: 1.0, ease: InOut }, Key { t: 1.0, v: 4.0, ease: Hold }, Key { t: 2.0, v: 4.0, ease: Out }, Key { t: 3.0, v: 1.0, ease: In }, Key { t: 4.0, v: 2.0, ease: Linear }])"
    );
    // And they are still written as they were.
    assert_eq!(
        serde_json::to_string(&ramp).unwrap(),
        r#"[{"t":0.0,"v":1.0,"ease":"in_out"},{"t":1.0,"v":4.0,"ease":"hold"},{"t":2.0,"v":4.0,"ease":"out"},{"t":3.0,"v":1.0,"ease":"in"},{"t":4.0,"v":2.0}]"#
    );
}

/// x of a CSS cubic bezier at `t`, and the `t` of `x` by plain bisection.
fn css(points: [f64; 4], x: f64) -> f64 {
    let along = |a: f64, b: f64, t: f64| {
        3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0f64, 1.0f64);
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        match along(points[0], points[2], middle) < x {
            true => low = middle,
            false => high = middle,
        }
    }
    along(points[1], points[3], (low + high) / 2.0)
}

#[test]
fn beziers_match_css() {
    let ease_css = [0.25, 0.1, 0.25, 1.0];
    let in_out_css = [0.42, 0.0, 0.58, 1.0];
    for points in [
        ease_css,
        in_out_css,
        [0.0, 0.0, 1.0, 1.0],
        [0.68, -0.6, 0.32, 1.6],
        [0.0, 1.0, 0.0, 1.0],
        [1.0, 0.0, 1.0, 0.0],
    ] {
        let curve = Ease::Bezier(points);
        assert_eq!(curve.apply(0.0), 0.0);
        assert_eq!(curve.apply(1.0), 1.0);
        for n in 1..200 {
            let x = n as f64 / 200.0;
            assert!(
                (curve.apply(x) - css(points, x)).abs() < 1e-6,
                "{points:?} at {x}"
            );
        }
    }
    // `ease` halfway, as browsers have it; `ease-in-out` is symmetric.
    assert!((Ease::Bezier(ease_css).apply(0.5) - 0.802_403_4).abs() < 1e-6);
    let in_out = Ease::Bezier(in_out_css);
    assert!((in_out.apply(0.5) - 0.5).abs() < 1e-12);
    for x in [0.1, 0.25, 0.4] {
        assert!((in_out.apply(x) + in_out.apply(1.0 - x) - 1.0).abs() < 1e-12);
    }
    // Control points a third of the way along are a straight line.
    let straight = Ease::Bezier([1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0]);
    for x in [0.1, 0.37, 0.8] {
        assert!((straight.apply(x) - x).abs() < 1e-12);
    }
    assert!(!Ease::Bezier(in_out_css).overshoots());
    assert!(Ease::Bezier([0.68, -0.6, 0.32, 1.6]).overshoots());
}

#[test]
fn springs_land_on_the_next_key() {
    let peak = |bounce: f64| {
        let spring = ease(&format!(r#"{{"kind": "spring", "bounce": {bounce}}}"#));
        assert_eq!(spring.apply(0.0), 0.0);
        assert_eq!(spring.apply(1.0), 1.0);
        // Arrived to within a hair before the end.
        assert!((spring.apply(0.999) - 1.0).abs() < 1e-2, "{bounce}");
        (0..=1000)
            .map(|n| spring.apply(n as f64 / 1000.0))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    // Without bounce it glides in and never goes past.
    let still = ease(r#"{"kind": "spring", "bounce": 0}"#);
    assert!(!still.overshoots());
    for n in 0..1000 {
        let (a, b) = (
            still.apply(n as f64 / 1000.0),
            still.apply((n + 1) as f64 / 1000.0),
        );
        assert!(b >= a && b <= 1.0, "{n}");
    }
    assert_eq!(peak(0.0), 1.0);
    let peaks = [0.1, 0.3, 0.6, 0.9].map(peak);
    assert!(peaks[0] > 1.0);
    assert!(peaks.windows(2).all(|pair| pair[1] > pair[0]), "{peaks:?}");
    // 0.3 when left out, and then not written.
    let default = ease(r#"{"kind": "spring"}"#);
    assert_eq!(default, Ease::Shaped(Shaped::Spring { bounce: 0.3 }));
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        r#"{"kind":"spring"}"#
    );
    assert!(default.overshoots());
}

#[test]
fn steps_jump_in_equal_parts() {
    let steps = ease(r#"{"kind": "steps", "count": 4}"#);
    let at = [0.0, 0.1, 0.25, 0.3, 0.5, 0.74, 0.75, 0.99, 1.0].map(|x| steps.apply(x));
    assert_eq!(at, [0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0]);
    assert!(!steps.overshoots());
    // One step holds, as `hold` does.
    let one = ease(r#"{"kind": "steps", "count": 1}"#);
    assert_eq!(one.apply(0.9), 0.0);
    assert_eq!(one.area(0.9), 0.0);
}

#[test]
fn eases_are_written_and_read_back() {
    for json in [
        r#""out_back""#,
        r#"[0.2,0.8,0.2,1.0]"#,
        r#"{"kind":"spring","bounce":0.5}"#,
        r#"{"kind":"spring"}"#,
        r#"{"kind":"steps","count":6}"#,
    ] {
        assert_eq!(serde_json::to_string(&ease(json)).unwrap(), json);
    }
    assert_eq!(format!("{:?}", ease(r#""in_out_back""#)), "InOutBack");
    assert_eq!(
        format!("{:?}", ease("[0.2, 0.8, 0.2, 1]")),
        "Bezier([0.2, 0.8, 0.2, 1.0])"
    );
    assert_eq!(
        format!("{:?}", ease(r#"{"kind": "steps", "count": 3}"#)),
        "Steps { count: 3 }"
    );
    assert_eq!(ease(r#""out_back""#).name(), "out_back");
    assert_eq!(ease("[0.2, 0.8, 0.2, 1]").name(), "bezier(0.2,0.8,0.2,1)");
    assert_eq!(ease(r#"{"kind": "spring"}"#).name(), "spring(0.3)");
    let wrong = |json: &str| serde_json::from_str::<Ease>(json).unwrap_err().to_string();
    assert!(
        wrong(r#""bouncy""#).contains("out_bounce"),
        "{}",
        wrong(r#""bouncy""#)
    );
    assert!(wrong("[0.2, 0.8, 0.2]").contains("4"));
    assert!(wrong(r#"{"kind": "spring", "stiffness": 3}"#).contains("stiffness"));
    assert!(wrong(r#"{"kind": "steps"}"#).contains("count"));
    assert!(wrong("3").contains("cubic bezier"));
    // Keys that are unusable say why.
    let problem = |ease: &str| {
        keys(&format!(
            r#"[{{"t": 0, "v": 0, "ease": {ease}}}, {{"t": 1, "v": 1}}]"#
        ))
        .problem()
    };
    assert_eq!(problem(r#""out_back""#), None);
    assert_eq!(problem("[0.1, 2, 0.2, -1]"), None);
    assert!(problem("[1.2, 0, 0.5, 1]").unwrap().contains("x1 or x2"));
    assert!(problem("[0.2, 0, -0.1, 1]").unwrap().contains("x1 or x2"));
    assert!(
        problem(r#"{"kind": "spring", "bounce": 1}"#)
            .unwrap()
            .contains("bounce")
    );
    assert!(
        problem(r#"{"kind": "spring", "bounce": -0.1}"#)
            .unwrap()
            .contains("bounce")
    );
    assert!(
        problem(r#"{"kind": "steps", "count": 0}"#)
            .unwrap()
            .contains("count")
    );
}

/// Every kind of ease, as written in a key.
fn every_ease() -> Vec<String> {
    NAMES
        .iter()
        .map(|name| format!("{name:?}"))
        .chain([
            "[0.25, 0.1, 0.25, 1]".to_string(),
            "[0.68, -0.6, 0.32, 1.6]".to_string(),
            "[0, 1, 0, 1]".to_string(),
            r#"{"kind": "spring", "bounce": 0}"#.to_string(),
            r#"{"kind": "spring", "bounce": 0.6}"#.to_string(),
            r#"{"kind": "steps", "count": 5}"#.to_string(),
        ])
        .collect()
}

#[test]
fn every_ease_adds_up_to_the_area_under_its_curve() {
    for json in every_ease() {
        let curve = ease(&json);
        // A fine midpoint sum, the slow and simple way.
        let steps = 400_000;
        let mut summed = 0.0;
        for n in 0..steps {
            summed += curve.apply((n as f64 + 0.5) / steps as f64) / steps as f64;
            let x = (n + 1) as f64 / steps as f64;
            if (n + 1) % 40_000 == 0 {
                assert!(
                    (curve.area(x) - summed).abs() < 2e-6,
                    "{json} at {x}: {} instead of {summed}",
                    curve.area(x)
                );
            }
        }
        assert_eq!(curve.area(0.0), 0.0, "{json}");
    }
}

#[test]
fn smooth_curves_are_integrated_to_well_under_a_sample() {
    // Composite Simpson on 2^16 panels as the reference.
    let simpson = |curve: Ease, u: f64| {
        let n = 1 << 16;
        let h = u / n as f64;
        let inner: f64 = (1..n)
            .map(|i| curve.apply(i as f64 * h) * if i % 2 == 1 { 4.0 } else { 2.0 })
            .sum();
        // Just inside the ends, where elastic curves jump to their formulas.
        let end = curve.apply(u * (1.0 - f64::EPSILON));
        h / 3.0 * (curve.apply(f64::MIN_POSITIVE) + inner + end)
    };
    for json in [
        r#""in_elastic""#,
        r#""out_elastic""#,
        r#""in_out_elastic""#,
        r#"{"kind": "spring", "bounce": 0}"#,
        r#"{"kind": "spring", "bounce": 0.3}"#,
        r#"{"kind": "spring", "bounce": 0.9}"#,
    ] {
        let curve = ease(json);
        for u in [0.013, 0.25, 0.5, 0.731, 1.0] {
            let (area, exact) = (curve.area(u), simpson(curve, u));
            assert!(
                (area - exact).abs() < 1e-10,
                "{json} at {u}: {area} instead of {exact}"
            );
        }
    }
}

#[test]
fn ramps_with_every_ease_play_back_and_forth_alike() {
    for json in every_ease() {
        if ease(&json).overshoots() {
            continue;
        }
        let ramp = keys(&format!(
            r#"[{{"t": 0.5, "v": 0.5, "ease": {json}}}, {{"t": 2.5, "v": 4}}]"#
        ));
        let steps = 300_000;
        let summed: f64 = (0..steps)
            .map(|n| ramp.at((n as f64 + 0.5) * 3.0 / steps as f64).unwrap() * 3.0 / steps as f64)
            .sum();
        assert!((ramp.integral(3.0) - summed).abs() < 1e-4, "{json}");
        // The source played only grows, and the way back finds the same
        // moment to well under a sample at 48 kHz.
        let mut last = f64::NEG_INFINITY;
        for n in 0..=600 {
            let seconds = -0.5 + n as f64 * 4.0 / 600.0;
            let played = ramp.integral(seconds);
            assert!(played > last, "{json} at {seconds}");
            last = played;
            assert!(
                (ramp.seconds_for(played) - seconds).abs() < 1e-9,
                "{json} at {seconds}"
            );
        }
    }
}

#[test]
fn overshooting_eases_are_found_and_swept() {
    let plain =
        keys(r#"[{"t": 0, "v": 0, "ease": "out_bounce"}, {"t": 1, "v": 1, "ease": "out_back"}]"#);
    // The last key's ease leads nowhere.
    assert!(!plain.overshoots());
    assert_eq!(plain.swept(), plain.values());
    let back = keys(r#"[{"t": 0, "v": 0, "ease": "out_back"}, {"t": 1, "v": 1}]"#);
    assert!(back.overshoots());
    let swept = back.swept();
    assert_eq!(swept.len(), 65);
    let highest = swept.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(highest > 1.09 && highest < 1.11, "{highest}");
}

#[test]
fn overshooting_colors_and_stop_opacities_stay_in_range() {
    let color: Animated<Color> = serde_json::from_str(
        r##"[{"t": 0, "v": "#000000", "ease": "out_back"}, {"t": 1, "v": "#ff8000"}]"##,
    )
    .unwrap();
    // Past the end, red stops at 255 while green goes past 128.
    let [r, g, b] = color.at(0.6).unwrap().0;
    assert_eq!((r, b), (255, 0));
    assert!(g > 128, "{g}");
    let stop: GradientStop = serde_json::from_str(
        r##"{"color": "#ffffff", "opacity": [{"t": 0, "v": 0, "ease": "out_elastic"}, {"t": 1, "v": 1}]}"##,
    )
    .unwrap();
    let opacities: Vec<f64> = (0..100)
        .map(|n| stop.opacity_at(n as f64 / 100.0))
        .collect();
    assert!(opacities.iter().all(|v| (0.0..=1.0).contains(v)));
    assert!(opacities.contains(&1.0));
}

#[test]
fn crops_and_colors_take_keyframes() {
    let crop: Animated<[f64; 4]> =
        serde_json::from_str(r#"[{"t": 0, "v": [0, 0, 1, 1]}, {"t": 2, "v": [0.5, 0, 0.5, 1]}]"#)
            .unwrap();
    assert_eq!(crop.at(1.0), Some([0.25, 0.0, 0.75, 1.0]));
    let color: Animated<Color> =
        serde_json::from_str(r##"[{"t": 0, "v": "#000000"}, {"t": 1, "v": "#ff8000"}]"##).unwrap();
    assert_eq!(color.at(0.5), Some(Color([128, 64, 0])));
    let fixed: Animated<Color> = serde_json::from_str(r##""#ff0000""##).unwrap();
    assert_eq!(fixed.fixed(), Some(Color([255, 0, 0])));
    assert_eq!(serde_json::to_string(&fixed).unwrap(), r##""#ff0000""##);
}
