//! Sparse diffuse samples in triangle coordinates. Coordinates stay fixed
//! when the camera moves or clips the original triangle at the near plane.
use super::Triangle;
use glam::{Vec2, Vec3, Vec4};
use std::sync::Mutex;

const SLOTS: usize = 1 << 17;

#[derive(Default)]
pub(super) struct Grid {
    signature: Vec<Vec3>,
    slots: Vec<Mutex<Option<(u64, Vec4)>>>,
}

impl Grid {
    pub fn prepare(&mut self, signature: Vec<Vec3>) {
        if self.signature != signature || self.slots.is_empty() {
            self.signature = signature;
            self.slots = (0..SLOTS).map(|_| Mutex::new(None)).collect();
        }
    }

    // Direct mapping bounds memory even on very large meshes. A collision
    // can cause a recomputation but never changes the returned value.
    fn lookup(&self, key: u64, compute: impl FnOnce() -> Vec4) -> Vec4 {
        let index = key.wrapping_mul(0x9e3779b97f4a7c15) >> (64 - SLOTS.ilog2());
        let mut slot = self.slots[index as usize].lock().unwrap();
        if let Some((stored, v)) = *slot
            && stored == key
        {
            return v;
        }
        let value = compute();
        *slot = Some((key, value));
        value
    }

    pub fn sample(
        &self,
        id: usize,
        tri: &Triangle,
        spacing: f32,
        p: Vec3,
        n: Vec3,
        compute: impl Fn(Vec3, Vec3) -> Vec4,
    ) -> Vec4 {
        let [a, b, c] = tri.vertices;
        let (ab, ac) = (b.p - a.p, c.p - a.p);
        let face = ab.cross(ac);
        let denom = face.length_squared();
        if denom <= 1e-20 {
            return compute(p, n);
        }
        let longest = ab
            .length_squared()
            .max(ac.length_squared())
            .max((c.p - b.p).length_squared())
            .sqrt();
        let steps = (longest / spacing).ceil().clamp(1., 65534.);
        let delta = p - a.p;
        let mut xy =
            Vec2::new(delta.cross(ac).dot(face), ab.cross(delta).dot(face)) * (steps / denom);
        xy = xy.clamp(Vec2::ZERO, Vec2::splat(steps));
        let back = face.dot(n) < 0.;
        let probe = |coord: Vec2| {
            let x = coord.x.min(steps);
            let y = coord.y.min(steps - x);
            let key = ((id as u64) << 33) | ((back as u64) << 32) | ((x as u64) << 16) | y as u64;
            self.lookup(key, || {
                let (u, v) = (x / steps, y / steps);
                let mut normal = (a.n * (1. - u - v) + b.n * u + c.n * v)
                    .try_normalize()
                    .unwrap_or_else(|| face.normalize());
                if (normal.dot(face) < 0.) != back {
                    normal = -normal;
                }
                compute(a.p + ab * u + ac * v, normal)
            })
        };
        let base = xy.floor();
        let f = xy - base;
        let (corner, weight) = if f.x + f.y <= 1. {
            (base, f)
        } else {
            (base + Vec2::ONE, Vec2::ONE - Vec2::new(f.y, f.x))
        };
        probe(corner) * (1. - weight.x - weight.y)
            + probe(base + Vec2::X) * weight.x
            + probe(base + Vec2::Y) * weight.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Vertex;
    use std::cell::Cell;

    #[test]
    fn both_cell_halves_interpolate_and_changed_lighting_invalidates_samples() {
        let mut grid = Grid::default();
        grid.prepare(vec![Vec3::ZERO]);
        let tri = Triangle {
            object: 0,
            vertices: [Vec3::ZERO, Vec3::X, Vec3::Y].map(|p| Vertex {
                p,
                n: Vec3::Z,
                ..Default::default()
            }),
        };
        let calls = Cell::new(0);
        let compute = |p: Vec3, n: Vec3| {
            calls.set(calls.get() + 1);
            p.extend(n.z)
        };
        for p in [Vec3::new(0.02, 0.04, 0.), Vec3::new(0.12, 0.15, 0.)] {
            let value = grid.sample(0, &tri, 0.25, p, Vec3::Z, compute);
            assert!(value.abs_diff_eq(p.extend(1.), 1e-5));
            let count = calls.get();
            grid.prepare(vec![Vec3::ZERO]);
            assert_eq!(grid.sample(0, &tri, 0.25, p, Vec3::Z, compute), value);
            assert_eq!(calls.get(), count);
        }
        assert_eq!(
            grid.sample(0, &tri, 0.25, Vec3::ZERO, -Vec3::Z, compute).w,
            -1.
        );
        grid.prepare(vec![Vec3::X]);
        assert_eq!(
            grid.sample(0, &tri, 0.25, Vec3::ZERO, Vec3::Z, |_, _| Vec4::ZERO),
            Vec4::ZERO
        );
    }
}
