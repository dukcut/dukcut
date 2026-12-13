//! Local-space simulation. Only complete 60 Hz ticks enter the cloth cache.
use super::Vec3;
use dukcut_core::project::{Cloth, Collider, Dynamics, Mesh, Pin, Spring};

const DT: f32 = 1. / 60.;

pub(super) fn offset(target: [f64; 3], spring: Option<&Spring>, clock: f64) -> Vec3 {
    let end = Vec3::from(target.map(|v| v as f32));
    let Some(s) = spring else { return end };
    let t = (clock - s.delay).max(0.) * s.frequency * std::f64::consts::TAU;
    let w = (1. - s.damping * s.damping).sqrt();
    let residual = (-s.damping * t).exp()
        * if w == 0. {
            1. + t
        } else {
            (w * t).cos() + s.damping * (w * t).sin() / w
        };
    end + (Vec3::from(s.from.map(|v| v as f32)) - end) * residual as f32
}

// Project a penetrating point onto the obstacle. Sweep the incoming segment
// against spheres too, so fast particles cannot skip a small obstacle.
fn contact(c: &Collider, old: Vec3, p: &mut Vec3, margin: f32) -> Option<Vec3> {
    match *c {
        Collider::Floor { y } if p.y > y - margin => {
            p.y = y - margin;
            Some(Vec3::NEG_Y)
        }
        Collider::Floor { .. } => None,
        Collider::Sphere { center, radius } => {
            let center = Vec3::from(center);
            let r = radius + margin;
            let a = old - center;
            let v = *p - old;
            // Rounding can leave the previous contact just inside the sphere.
            // Allow an outward step to leave it, including a tangential slide.
            if a.dot(v) >= 0. {
                let dest = *p - center;
                if dest.length_squared() >= r * r {
                    return None;
                }
                let n = dest.try_normalize().unwrap_or(Vec3::NEG_Y);
                *p = center + n * r;
                return Some(n);
            }
            let near = a + v * (-a.dot(v) / v.length_squared().max(1e-20)).clamp(0., 1.);
            if near.length_squared() >= r * r {
                return None;
            }
            let dir = v.normalize_or_zero();
            let proj = a.dot(dir);
            let hit = a + dir
                * (-proj - (proj * proj - a.length_squared() + r * r).max(0.).sqrt()).max(0.);
            let n = hit.try_normalize().unwrap_or(Vec3::NEG_Y);
            *p = center + n * r;
            Some(n)
        }
    }
}

pub(super) fn trajectory(
    d: &Dynamics,
    origin: Vec3,
    mut v: Vec3,
    gravity: Vec3,
    drag: f32,
    radius: f32,
    age: f32,
) -> Vec3 {
    let mut p = origin;
    let ticks = age * 60.;
    for i in 0..ticks.ceil() as u32 {
        let dt = (ticks - i as f32).min(1.) * DT;
        let mut acc = gravity + (origin - p) * d.spring;
        for f in &d.fields {
            let r = Vec3::from(f.center) - p;
            let strength = (1. - r.length() / f.radius).max(0.);
            let n = r.normalize_or_zero();
            acc += strength * (n * f.attraction + n.cross(Vec3::Z) * f.swirl);
        }
        v = (v + acc * dt) / (1. + drag * dt);
        let old = p;
        p += dt * v;
        for c in &d.colliders {
            if let Some(n) = contact(c, old, &mut p, radius) {
                let vn = v.dot(n);
                if vn < 0. {
                    v = (v - vn * n) * (1. - d.friction) - n * vn * d.restitution;
                }
            }
        }
    }
    p
}

#[derive(Default, Clone)]
pub(super) struct Sheet {
    tick: u32,
    points: Vec<Vec3>,
    prev: Vec<Vec3>,
    free: Vec<f32>,
    links: Vec<(usize, usize, f32, f32)>,
    uv: Vec<[f32; 2]>,
    triangles: Vec<[u32; 3]>,
}

impl Sheet {
    fn new(c: &Cloth) -> Self {
        let mut s = Self::default();
        let stride = c.columns + 1;
        for j in 0..=c.rows {
            for i in 0..=c.columns {
                let a = j * stride + i;
                let u = i as f32 / c.columns as f32;
                let v = j as f32 / c.rows as f32;
                s.points.push(Vec3::new(u - 0.5, v - 0.5, 0.));
                s.uv.push([u, v]);
                let pinned = match c.pin {
                    Pin::Top => j == 0,
                    Pin::Left => i == 0,
                    Pin::Corners => j == 0 && (i == 0 || i == c.columns),
                };
                s.free.push(if pinned { 0. } else { 1. });
                if i < c.columns && j < c.rows {
                    let b = a + stride;
                    s.triangles.extend([[a, b + 1, a + 1], [a, b, b + 1]]);
                }
                // Structural, diagonal shear and two-cell bending constraints.
                for (ok, delta, k) in [
                    (i > 0, 1, 1.),
                    (j > 0, stride, 1.),
                    (i > 0 && j > 0, stride + 1, 0.65),
                    (i < c.columns && j > 0, stride - 1, 0.65),
                    (i > 1, 2, 0.18),
                    (j > 1, 2 * stride, 0.18),
                ] {
                    if ok {
                        let (a, b) = (a as usize, (a - delta) as usize);
                        s.links.push((a, b, s.points[a].distance(s.points[b]), k));
                    }
                }
            }
        }
        s.prev.clone_from(&s.points);
        s
    }
    fn step(&mut self, c: &Cloth) {
        let t = self.tick as f32 * DT;
        for (i, p) in self.points.iter_mut().enumerate() {
            if self.free[i] == 0. {
                continue;
            }
            let [u, v] = self.uv[i];
            let gust = 0.55
                + 0.65 * (5. * t - 8. * u - 3. * v).sin()
                + 0.28 * (9. * t - 13. * v + 2. * u).sin();
            let vel = (*p - self.prev[i]) * 0.982;
            self.prev[i] = *p;
            *p += vel + (Vec3::from(c.gravity) + gust * Vec3::from(c.wind)) * DT * DT;
        }
        for _ in 0..5 {
            for &(a, b, rest, k) in &self.links {
                let d = self.points[b] - self.points[a];
                let w = self.free[a] + self.free[b];
                if w == 0. {
                    continue;
                }
                let corr = d * ((1. - rest / d.length().max(1e-8)) * k / w);
                self.points[a] += self.free[a] * corr;
                self.points[b] -= self.free[b] * corr;
            }
            if !c.colliders.is_empty() {
                for (i, p) in self.points.iter_mut().enumerate() {
                    if self.free[i] > 0. {
                        for collider in &c.colliders {
                            contact(collider, self.prev[i], p, 0.);
                        }
                    }
                }
            }
        }
        self.tick += 1;
    }
    pub(super) fn sample(&mut self, c: &Cloth, time: f64) -> Mesh {
        let ticks = time.clamp(0., c.duration) * 60.;
        let tick = ticks.floor() as u32;
        if self.points.is_empty() || tick < self.tick {
            *self = Self::new(c);
        }
        while self.tick < tick {
            self.step(c);
        }
        let mut points = self.points.clone();
        if ticks.fract() > 0. {
            let mut next = self.clone();
            next.step(c);
            for (p, q) in points.iter_mut().zip(next.points) {
                *p = p.lerp(q, ticks.fract() as f32);
            }
        }
        let mut normals = vec![Vec3::ZERO; points.len()];
        for tri in &self.triangles {
            let [a, b, c] = tri.map(|i| points[i as usize]);
            let n = (b - a).cross(c - a);
            for &i in tri {
                normals[i as usize] += n;
            }
        }
        Mesh {
            vertices: points.iter().map(Vec3::to_array).collect(),
            normals: normals
                .iter()
                .map(|n| n.try_normalize().unwrap_or(Vec3::NEG_Z).to_array())
                .collect(),
            uv: self.uv.clone(),
            triangles: self.triangles.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dukcut_core::project::ForceField;
    #[test]
    fn spring_holds_then_overshoots_or_settles() {
        let mut s = Spring {
            from: [0.; 3],
            frequency: 1.,
            delay: 1.,
            damping: 0.2,
        };
        let pos = |s: &Spring, t| offset([1., 0., 0.], Some(s), t).x;
        assert_eq!(pos(&s, 0.9), 0.);
        assert!(pos(&s, 1.5) > 1.);
        s.damping = 1.;
        assert!(pos(&s, 1.5) < 1.);
        assert_eq!(pos(&s, 10.), 1.);
    }
    #[test]
    fn fields_bounce_and_restoring_force() {
        let mut d = Dynamics {
            fields: vec![],
            colliders: vec![Collider::Floor { y: 0.5 }],
            restitution: 1.,
            friction: 0.,
            spring: 0.,
        };
        let run = |d: &Dynamics, v| trajectory(d, Vec3::ZERO, v, Vec3::ZERO, 0., 0.05, 0.8);
        assert!(run(&d, Vec3::Y).y < 0.15);
        d.colliders = vec![Collider::Sphere {
            center: [0., 1., 0.],
            radius: 0.1,
        }];
        assert!(run(&d, Vec3::Y * 120.).y < 0.);
        d.colliders.clear();
        d.spring = 16.;
        assert!(run(&d, Vec3::X).x.abs() < 0.05);
        d.spring = 0.;
        d.fields.push(ForceField {
            center: [2., 0., 0.],
            radius: 4.,
            attraction: 1.,
            swirl: 1.,
        });
        let p = run(&d, Vec3::ZERO);
        assert!(p.x > 0. && p.y < 0.);
    }
    #[test]
    fn cloth_pins_contacts_and_subframes_survive_seek() {
        let c = Cloth {
            columns: 6,
            rows: 4,
            pin: Pin::Top,
            duration: 1.,
            gravity: [0., 3., 0.],
            wind: [0., 0., 6.],
            colliders: vec![Collider::Floor { y: 0.47 }],
        };
        let mut sheet = Sheet::default();
        let rest = sheet.sample(&c, -1.);
        let a = sheet.sample(&c, 0.313);
        assert_eq!(a.triangles.len(), 48);
        assert_eq!(&a.vertices[..7], &rest.vertices[..7]);
        assert!(a.vertices.iter().all(|p| p[1] <= 0.47));
        assert!(a.vertices.iter().any(|p| p[2].abs() > 0.01));
        assert_eq!(sheet.sample(&c, 1.), sheet.sample(&c, 99.));
        assert_eq!(a, sheet.sample(&c, 0.313));
    }
}
