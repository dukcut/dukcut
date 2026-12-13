//! Orthographic shadow atlas fitted to the current world bounds.
use super::{Surface, Triangle};
use glam::{Mat3, Vec2, Vec3};

const SIDE: usize = 512;

pub(super) struct Map {
    view: Mat3,
    low: Vec3,
    scale: f32,
    z: Vec<f32>,
    softness: f32,
}
impl Map {
    pub fn new(light: Vec3, world: &[Triangle], surfaces: &[Surface<'_>], softness: f32) -> Self {
        let x = light.any_orthonormal_vector();
        let view = Mat3::from_cols(x, light.cross(x), -light).transpose();
        let (mut low, mut high) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for v in world.iter().flat_map(|tri| tri.vertices) {
            let p = view * v.p;
            low = low.min(p);
            high = high.max(p);
        }
        let scale = (SIDE - 1) as f32 / (high - low).truncate().max_element().max(1e-5);
        let mut map = Self {
            softness,
            view,
            low,
            scale,
            z: vec![f32::INFINITY; SIDE * SIDE],
        };
        for tri in world {
            let surface = &surfaces[tri.object];
            if surface.opacity < 1. {
                continue;
            }
            let points = tri.vertices.map(|v| map.point(v.p));
            let [a, b, c] = points.map(Vec3::truncate);
            let area = (b - a).perp_dot(c - a);
            if area.abs() < 1e-6 {
                continue;
            }
            let min = a.min(b).min(c).as_uvec2();
            let max = a
                .max(b)
                .max(c)
                .ceil()
                .min(Vec2::splat(SIDE as f32))
                .as_uvec2();
            for y in min.y..max.y {
                for x in min.x..max.x {
                    let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let w = Vec3::new(
                        (b - q).perp_dot(c - q),
                        (c - q).perp_dot(a - q),
                        (a - q).perp_dot(b - q),
                    ) / area;
                    if w.min_element() < 0. {
                        continue;
                    }
                    if let Some(tex) = surface.texture {
                        let [u, v, t] = tri.vertices.map(|v| v.uv);
                        if super::texture(tex, u * w.x + v * w.y + t * w.z).w < 0.5 {
                            continue;
                        }
                    }
                    let z = w.dot(Vec3::from_array(points.map(|p| p.z)));
                    let slot = &mut map.z[y as usize * SIDE + x as usize];
                    *slot = slot.min(z);
                }
            }
        }
        map
    }
    fn point(&self, p: Vec3) -> Vec3 {
        (self.view * p - self.low) * self.scale
    }
    // Filter the depth comparisons, never the blocker depths.
    fn filtered(&self, p: Vec3, bias: f32) -> f32 {
        let q = p.truncate() - Vec2::splat(0.5);
        if q.min_element() < -1. || q.max_element() >= SIDE as f32 {
            return 1.;
        }
        let base = q.floor();
        let f = q - base;
        let test = |x: i32, y: i32| {
            let i = base.x as i32 + x;
            let j = base.y as i32 + y;
            if !(0..SIDE as i32).contains(&i)
                || !(0..SIDE as i32).contains(&j)
                || p.z <= self.z[j as usize * SIDE + i as usize] + bias
            {
                1.
            } else {
                0.
            }
        };
        let row = |y| test(0, y) * (1. - f.x) + test(1, y) * f.x;
        row(0) * (1. - f.y) + row(1) * f.y
    }
    pub fn air(&self, p: Vec3) -> f32 {
        self.filtered(self.point(p), 0.25)
    }
    pub fn visibility(&self, world: Vec3, cosine: f32) -> f32 {
        let p = self.point(world);
        let bias = 0.7 + 2.1 * (1. - cosine * cosine).max(0.).sqrt() / cosine.max(0.25);
        if self.softness > 0. {
            let step = self.softness;
            let bias = bias * step.max(1.);
            let mut total = 0.;
            for y in -1i32..=1 {
                for x in -1i32..=1 {
                    let weight = (2 - x.abs()) * (2 - y.abs());
                    total += weight as f32
                        * self.filtered(p + Vec3::new(x as f32, y as f32, 0.) * step, bias);
                }
            }
            return total / 16.;
        }
        let mut visible = 0.;
        for y in -1..=1 {
            for x in -1..=1 {
                let i = (p.x as i32 + x).clamp(0, SIDE as i32 - 1) as usize;
                let j = (p.y as i32 + y).clamp(0, SIDE as i32 - 1) as usize;
                if p.z <= self.z[j * SIDE + i] + bias {
                    visible += 1.;
                }
            }
        }
        visible / 9.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_shadow_crosses_an_edge_continuously_and_air_outside_is_lit() {
        let mut map = Map {
            view: Mat3::IDENTITY,
            low: Vec3::ZERO,
            scale: 1.,
            z: vec![f32::INFINITY; SIDE * SIDE],
            softness: 1.,
        };
        for row in map.z.as_chunks_mut::<SIDE>().0 {
            row[..64].fill(0.);
        }
        let sample = |x| map.visibility(Vec3::new(x, 32., 10.), 1.);
        assert_eq!(sample(60.), 0.);
        assert_eq!(sample(64.), 0.5);
        assert_eq!(sample(68.), 1.);
        assert!(sample(63.9) < sample(64.1));
        assert_eq!(map.air(Vec3::new(-10., 32., 10.)), 1.);
        assert_eq!(map.air(Vec3::new(20., 32., 10.)), 0.);
    }
}
