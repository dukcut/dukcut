//! Arc-length correspondence for two closed silhouettes. Keep the union of
//! both sets of corners, so resampling never cuts off the tip of a star.
use super::Contour;

struct Ring<'a> {
    points: &'a Contour,
    knots: Vec<f64>,
    area: f64,
}
impl<'a> Ring<'a> {
    fn new(points: &'a Contour) -> Result<Self, String> {
        let mut lengths = Vec::with_capacity(points.len());
        let (mut total, mut area) = (0., 0.);
        for (i, &[x, y]) in points.iter().enumerate() {
            let [u, v] = points[(i + 1) % points.len()];
            lengths.push(total);
            total += (x - u).hypot(y - v);
            area += x * v - u * y;
        }
        if !total.is_finite() || total <= 0. || !area.is_finite() {
            return Err("expected nonempty finite contours".into());
        }
        for t in &mut lengths {
            *t /= total;
        }
        Ok(Self {
            points,
            knots: lengths,
            area,
        })
    }
    fn at(&self, t: f64) -> [f64; 2] {
        let t = t.rem_euclid(1.);
        let i = self.knots.partition_point(|&k| k <= t) - 1;
        let j = (i + 1) % self.points.len();
        let end = self.knots.get(i + 1).copied().unwrap_or(1.);
        if end <= self.knots[i] {
            return self.points[i];
        }
        let f = (t - self.knots[i]) / (end - self.knots[i]);
        std::array::from_fn(|k| self.points[i][k] * (1. - f) + self.points[j][k] * f)
    }
}

/// Pair contours in drawing order, reversing winding and aligning starts.
/// Reject mixed reversals to preserve compound nonzero fills.
pub fn match_contours(a: &mut [Contour], b: &mut [Contour]) -> Result<(), String> {
    if a.len() != b.len() || a.len() > 64 {
        return Err("automatic morph requires equal contour counts, up to 64".into());
    }
    let mut winding = None;
    for (from, to) in a.iter_mut().zip(b) {
        let (x, y) = (Ring::new(from)?, Ring::new(to)?);
        let reverse = x.area.is_sign_negative() != y.area.is_sign_negative();
        if x.area != 0. && y.area != 0. && winding.replace(reverse).is_some_and(|r| r != reverse) {
            return Err("use consistent winding across corresponding contours".into());
        }
        let sign = if reverse { -1. } else { 1. };
        // A bounded cyclic search avoids quadratic work on large SVGs.
        const N: usize = 64;
        let samples = |ring: &Ring<'_>, s: f64| -> [[f64; 2]; N] {
            std::array::from_fn(|i| ring.at(s * i as f64 / N as f64))
        };
        let (p, q) = (samples(&x, 1.), samples(&y, sign));
        let cost = |shift: usize| -> f64 {
            p.iter()
                .enumerate()
                .map(|(i, [a, b])| {
                    let [c, d] = q[(i + shift) % N];
                    (a - c).powi(2) + (b - d).powi(2)
                })
                .sum()
        };
        let best = (0..N)
            .map(|i| (i, cost(i)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0;
        let offset = best as f64 / N as f64;
        let mut knots = x.knots.clone();
        knots.extend(y.knots.iter().map(|t| (sign * t - offset).rem_euclid(1.)));
        knots.sort_unstable_by(f64::total_cmp);
        knots.dedup();
        let (left, right) = knots
            .into_iter()
            .map(|t| (x.at(t), y.at(sign * (t + offset))))
            .unzip();
        *from = left;
        *to = right;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::parse;
    #[test]
    fn corners_and_reversed_starts_survive_alignment() {
        let mut a = parse("M0 0 H10 V10 H0Z").unwrap();
        let mut b = parse("M10 10 V0 H0 V10Z").unwrap();
        match_contours(&mut a, &mut b).unwrap();
        assert_eq!(a, b);
        let mut c = parse("M0 0 Q5 10 10 0 L5 12Z").unwrap();
        match_contours(&mut a, &mut c).unwrap();
        assert_eq!(a[0].len(), c[0].len());
        assert!(a[0].contains(&[10., 10.]));
        assert!(c[0].iter().any(|p| (p[1] - 12.).abs() < 1e-8));
        assert!(match_contours(&mut a, &mut []).is_err());
    }
}
