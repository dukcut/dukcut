//! SVG path data, the `d` attribute of a `<path>`, as outlines made of
//! straight edges.

mod match_contours;
pub use match_contours::match_contours;
use std::f64::consts::PI;

/// The corners of one outline, in the path's own coordinates. Its last
/// corner joins the first.
pub type Contour = Vec<[f64; 2]>;

/// Straight steps a curve, or a quarter turn of an arc, is cut into.
const STEPS: usize = 32;

struct Scanner<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scanner<'_> {
    fn skip_separators(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b',')
        {
            self.at += 1;
        }
    }

    fn number(&mut self) -> Result<f64, String> {
        self.skip_separators();
        let start = self.at;
        let digits = |me: &mut Self| {
            let from = me.at;
            while me.bytes.get(me.at).is_some_and(u8::is_ascii_digit) {
                me.at += 1;
            }
            me.at - from
        };
        if matches!(self.bytes.get(self.at), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let mut found = digits(self);
        if self.bytes.get(self.at) == Some(&b'.') {
            self.at += 1;
            found += digits(self);
        }
        if found > 0 && matches!(self.bytes.get(self.at), Some(b'e' | b'E')) {
            let before = self.at;
            self.at += 1;
            if matches!(self.bytes.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if digits(self) == 0 {
                self.at = before;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or("");
        match text.parse::<f64>() {
            Ok(value) if found > 0 && value.is_finite() => Ok(value),
            _ => Err(format!("expected a number at character {}", start + 1)),
        }
    }

    /// One of an arc's two flags: a single `0` or `1`, which may run
    /// straight into the next number.
    fn flag(&mut self) -> Result<bool, String> {
        self.skip_separators();
        let flag = match self.bytes.get(self.at) {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(format!("expected 0 or 1 at character {}", self.at + 1)),
        };
        self.at += 1;
        Ok(flag)
    }

    fn pair(&mut self) -> Result<[f64; 2], String> {
        Ok([self.number()?, self.number()?])
    }
}

/// Reads SVG path data: every command (`M L H V C S Q T A Z`, absolute or
/// relative), with curves and arcs cut into short straight edges. Every
/// outline is closed, as it is when a path is filled.
pub fn parse(data: &str) -> Result<Vec<Contour>, String> {
    parse_with(data, &mut |_, _| {})
}

fn parse_with(data: &str, record: &mut impl FnMut(u8, usize)) -> Result<Vec<Contour>, String> {
    let mut scanner = Scanner {
        bytes: data.as_bytes(),
        at: 0,
    };
    let mut contours: Vec<Contour> = Vec::new();
    let mut current: Contour = Vec::new();
    let (mut at, mut start) = ([0.0; 2], [0.0; 2]);
    let mut command = None;
    // The last control point of the curve before, and whether it was a
    // cubic one, for the smooth commands that mirror it.
    let mut control: Option<([f64; 2], bool)> = None;
    let finish = |contours: &mut Vec<Contour>, current: &mut Contour| {
        let done = std::mem::take(current);
        if done.len() > 1 {
            contours.push(done);
        }
    };
    loop {
        scanner.skip_separators();
        let Some(&byte) = scanner.bytes.get(scanner.at) else {
            break;
        };
        if byte.is_ascii_alphabetic() && !matches!(byte, b'e' | b'E') {
            if !b"MLHVCSQTAZ".contains(&byte.to_ascii_uppercase()) {
                return Err(format!(
                    "unknown command {:?} at character {}",
                    byte as char,
                    scanner.at + 1
                ));
            }
            command = Some(byte);
            scanner.at += 1;
        } else if matches!(command, None | Some(b'Z' | b'z')) {
            return Err(format!(
                "expected a command at character {}",
                scanner.at + 1
            ));
        }
        let letter = command.unwrap_or(b'M');
        let relative = letter.is_ascii_lowercase();
        let from = match relative {
            true => at,
            false => [0.0; 2],
        };
        let point = |scanner: &mut Scanner| -> Result<[f64; 2], String> {
            let [x, y] = scanner.pair()?;
            Ok([from[0] + x, from[1] + y])
        };
        let kind = letter.to_ascii_uppercase();
        if kind != b'M' && current.is_empty() {
            return Err("a path must begin with M".into());
        }
        let before = current.len();
        let mut mirrored = None;
        match kind {
            b'M' => {
                let to = point(&mut scanner)?;
                finish(&mut contours, &mut current);
                current.push(to);
                (at, start) = (to, to);
                // More pairs after a move are lines.
                command = Some(if relative { b'l' } else { b'L' });
            }
            b'Z' => {
                finish(&mut contours, &mut current);
                current.push(start);
                at = start;
            }
            b'L' => {
                at = point(&mut scanner)?;
                current.push(at);
            }
            b'H' => {
                at[0] = from[0] + scanner.number()?;
                current.push(at);
            }
            b'V' => {
                at[1] = from[1] + scanner.number()?;
                current.push(at);
            }
            b'C' | b'S' => {
                let first = match kind {
                    b'C' => point(&mut scanner)?,
                    _ => match control {
                        Some((c, true)) => [2.0 * at[0] - c[0], 2.0 * at[1] - c[1]],
                        _ => at,
                    },
                };
                let second = point(&mut scanner)?;
                let to = point(&mut scanner)?;
                current.extend((1..=STEPS).map(|step| {
                    let t = step as f64 / STEPS as f64;
                    let u = 1.0 - t;
                    [0, 1].map(|i| {
                        u * u * u * at[i]
                            + 3.0 * u * u * t * first[i]
                            + 3.0 * u * t * t * second[i]
                            + t * t * t * to[i]
                    })
                }));
                at = to;
                mirrored = Some((second, true));
            }
            b'Q' | b'T' => {
                let bend = match kind {
                    b'Q' => point(&mut scanner)?,
                    _ => match control {
                        Some((c, false)) => [2.0 * at[0] - c[0], 2.0 * at[1] - c[1]],
                        _ => at,
                    },
                };
                let to = point(&mut scanner)?;
                current.extend((1..=STEPS).map(|step| {
                    let t = step as f64 / STEPS as f64;
                    let u = 1.0 - t;
                    [0, 1].map(|i| u * u * at[i] + 2.0 * u * t * bend[i] + t * t * to[i])
                }));
                at = to;
                mirrored = Some((bend, false));
            }
            _ => {
                let radii = scanner.pair()?;
                let turn = scanner.number()?.to_radians();
                let (large, sweep) = (scanner.flag()?, scanner.flag()?);
                let to = point(&mut scanner)?;
                arc(&mut current, at, to, radii, turn, large, sweep);
                at = to;
            }
        }
        record(kind, current.len().saturating_sub(before));
        control = mirrored;
    }
    finish(&mut contours, &mut current);
    Ok(contours)
}

/// Matching commands and tessellation keep corresponding vertices paired.
pub fn compatible(from: &str, to: &str) -> Result<(), String> {
    let signature = |data: &str| {
        let mut commands = Vec::new();
        parse_with(data, &mut |kind, n| commands.push((kind, n)))?;
        Ok::<_, String>(commands)
    };
    let (a, b) = (signature(from)?, signature(to)?);
    if let Some(i) = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)) {
        return Err(format!(
            "incompatible SVG segment {}: match commands and arc subdivisions",
            i + 1
        ));
    }
    Ok(())
}

/// Adds an elliptical arc from `from` to `to`, as SVG defines it by its
/// end points.
fn arc(
    out: &mut Contour,
    from: [f64; 2],
    to: [f64; 2],
    radii: [f64; 2],
    turn: f64,
    large: bool,
    sweep: bool,
) {
    let (mut rx, mut ry) = (radii[0].abs(), radii[1].abs());
    if from == to {
        return;
    }
    if rx == 0.0 || ry == 0.0 {
        out.push(to);
        return;
    }
    let (sin, cos) = turn.sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x, y) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    // Radii too small to reach are grown until they just do.
    let short = (x / rx).powi(2) + (y / ry).powi(2);
    if short > 1.0 {
        (rx, ry) = (rx * short.sqrt(), ry * short.sqrt());
    }
    let span = (rx * y).powi(2) + (ry * x).powi(2);
    let side = if large == sweep { -1.0 } else { 1.0 };
    let reach = side * (((rx * ry).powi(2) - span) / span).max(0.0).sqrt();
    let (cx, cy) = (reach * rx * y / ry, -reach * ry * x / rx);
    let center = [
        cos * cx - sin * cy + (from[0] + to[0]) / 2.0,
        sin * cx + cos * cy + (from[1] + to[1]) / 2.0,
    ];
    let begin = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut swept = ((-y - cy) / ry).atan2((-x - cx) / rx) - begin;
    if sweep && swept < 0.0 {
        swept += 2.0 * PI;
    } else if !sweep && swept > 0.0 {
        swept -= 2.0 * PI;
    }
    let steps = ((swept.abs() / (PI / 2.0) * STEPS as f64).ceil() as usize).max(1);
    out.extend((1..steps).map(|step| {
        let (s, c) = (begin + swept * step as f64 / steps as f64).sin_cos();
        [
            center[0] + cos * rx * c - sin * ry * s,
            center[1] + sin * rx * c + cos * ry * s,
        ]
    }));
    out.push(to);
}

/// The smallest box around every outline, as `[x, y, width, height]`.
pub fn bounds(contours: &[Contour]) -> [f64; 4] {
    let mut points = contours.iter().flatten();
    let Some(first) = points.next() else {
        return [0.0; 4];
    };
    let (mut low, mut high) = (*first, *first);
    for point in points {
        for i in [0, 1] {
            low[i] = low[i].min(point[i]);
            high[i] = high[i].max(point[i]);
        }
    }
    [low[0], low[1], high[0] - low[0], high[1] - low[1]]
}

/// What is wrong with path data, or with the `view` box it is shown
/// through, if anything: it has to parse and to cover some area.
pub fn problem(data: &str, view: Option<[f64; 4]>) -> Option<String> {
    let contours = match parse(data) {
        Ok(contours) => contours,
        Err(problem) => return Some(problem),
    };
    let [.., width, height] = bounds(&contours);
    match view {
        _ if contours.is_empty() || width.max(height) <= 0.0 => Some("draws nothing".into()),
        Some(view) if !view.iter().all(|v| v.is_finite()) || view[2] <= 0.0 || view[3] <= 0.0 => {
            Some("has a view without a width and a height above 0".into())
        }
        None if width <= 0.0 || height <= 0.0 => {
            Some("is flat: it needs a view to be sized by".into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn lines_are_read_absolute_and_relative_and_however_they_are_spaced() {
        let square = vec![vec![[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]]];
        for data in [
            "M 10 10 L 30 10 L 30 30 L 10 30 Z",
            "M10,10 30,10 30,30 10,30z",
            "m10 10h20v20h-20z",
            "M10 10H30V30H10",
            "M1e1 10l20 0 0 2e1-20 0",
        ] {
            assert_eq!(parse(data).unwrap(), square, "{data}");
        }
        assert_eq!(bounds(&square), [10.0, 10.0, 20.0, 20.0]);
        // Numbers may run into each other, and a path may hold several outlines.
        let two = parse("M.5.5l1-1 1 1zm4 0 1-1 1 1").unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two[0], [[0.5, 0.5], [1.5, -0.5], [2.5, 0.5]]);
        // A relative move after closing starts from the outline's first point.
        assert_eq!(two[1], [[4.5, 0.5], [5.5, -0.5], [6.5, 0.5]]);
    }

    #[test]
    fn curves_and_arcs_follow_their_shape() {
        // A quadratic curve passes halfway between its ends and its bend.
        let curve = &parse("M0 0Q10 20 20 0").unwrap()[0];
        assert_eq!(curve.len(), STEPS + 1);
        assert!(close(curve[STEPS / 2], [10.0, 10.0]));
        // The smooth commands mirror the control point before them.
        let smooth = &parse("M0 0Q5 10 10 0T20 0").unwrap()[0];
        assert!(close(smooth[STEPS + STEPS / 2], [15.0, -5.0]));
        let cubic = &parse("M0 0C0 10 10 10 10 0S20 -10 20 0").unwrap()[0];
        assert!(close(cubic[STEPS / 2], [5.0, 7.5]));
        assert!(close(cubic[STEPS + STEPS / 2], [15.0, -7.5]));

        // Two half turns make a circle of radius 10 about (10, 10); flags
        // may be written without spaces.
        let circle = &parse("M0 10a10 10 0 1020 0a10 10 0 10-20 0z").unwrap()[0];
        assert!(
            circle
                .iter()
                .all(|p| ((p[0] - 10.0).hypot(p[1] - 10.0) - 10.0).abs() < 1e-9)
        );
        let [x, y, w, h] = bounds(std::slice::from_ref(circle));
        assert!(
            x.abs() < 1e-9 && y.abs() < 1e-9 && (w - 20.0).abs() < 1e-9 && (h - 20.0).abs() < 1e-9
        );
        // The sweep flag picks the side: clockwise on screen goes up first.
        let up = &parse("M0 0A10 10 0 0 1 20 0").unwrap()[0];
        assert!(close(up[up.len() / 2], [10.0, -10.0]));
        let down = &parse("M0 0A10 10 0 0 0 20 0").unwrap()[0];
        assert!(close(down[down.len() / 2], [10.0, 10.0]));
    }

    #[test]
    fn what_is_wrong_with_a_path_is_said() {
        assert_eq!(
            parse("M 10 10 L 20").unwrap_err(),
            "expected a number at character 13"
        );
        assert_eq!(
            parse("M 0 0 X 1 1").unwrap_err(),
            "unknown command 'X' at character 7"
        );
        assert_eq!(parse("L 1 1").unwrap_err(), "a path must begin with M");
        assert_eq!(
            parse("10 10").unwrap_err(),
            "expected a command at character 1"
        );
        assert_eq!(
            parse("M0 0A5 5 0 2 0 1 1").unwrap_err(),
            "expected 0 or 1 at character 12"
        );
        assert_eq!(problem("", None).unwrap(), "draws nothing");
        assert_eq!(problem("M5 5", None).unwrap(), "draws nothing");
        assert!(problem("M0 0H10", None).unwrap().contains("flat"));
        assert_eq!(problem("M0 0H10", Some([0.0, -5.0, 10.0, 10.0])), None);
        assert!(
            problem("M0 0H10V10z", Some([0.0, 0.0, 0.0, 10.0]))
                .unwrap()
                .contains("view")
        );
        assert_eq!(problem("M0 0H10V10z", None), None);
    }
}
