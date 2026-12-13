//! Closed-form waves and ballistic particles. No state crosses frame boundaries.
use super::{Mat3, Triangle, Vec2, Vec3, Vec4, Vertex, linear, rgb, scalar};
use dukcut_core::project::{Emitter, Fog, Mesh};

pub(super) fn water(t: f64) -> Mesh {
    const N: u32 = 64;
    let mut mesh = Mesh {
        vertices: vec![],
        normals: vec![],
        uv: vec![],
        triangles: vec![],
    };
    for j in 0..=N {
        for i in 0..=N {
            let u = i as f32 / N as f32;
            let v = j as f32 / N as f32;
            let (mut y, mut dx, mut dz) = (0., 0., 0.);
            for (kx, kz, speed, amp) in [
                (20., 31., 1.7, 0.021),
                (-34., 53., -2.3, 0.012),
                (68., 15., 3.3, 0.006),
                (35., 92., 4.7, 0.004),
            ] {
                let phase = kx * u + kz * v + (speed * t).rem_euclid(std::f64::consts::TAU) as f32;
                let (s, c) = phase.sin_cos();
                y += amp * s;
                dx += amp * kx * c;
                dz += amp * kz * c;
            }
            mesh.vertices.push([u - 0.5, y, v - 0.5]);
            mesh.normals.push([dx, -1., dz]);
            mesh.uv.push([u, v]);
            if i < N && j < N {
                let a = j * (N + 1) + i;
                let b = a + N + 1;
                mesh.triangles.extend([[a, a + 1, b], [b, a + 1, b + 1]]);
            }
        }
    }
    mesh
}

fn random(mut x: u64) -> f32 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((x ^ (x >> 31)) >> 40) as f32 / 16777216.
}

pub(super) fn particles(
    out: &mut Vec<Triangle>,
    object: usize,
    e: &Emitter,
    t: f64,
    center: Vec3,
    size: Vec3,
    camera: Mat3,
) {
    let end = (t * e.rate).floor() as i64;
    let start = ((t - e.life) * e.rate).floor() as i64 + 1;
    let (start, end) = match e.burst {
        Some(n) => (start.max(0), end.min(i64::from(n) - 1)),
        None => (start, end),
    };
    for id in start..=end {
        let age = (t - id as f64 / e.rate) as f32;
        let phase = age / e.life as f32;
        let key = (id as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ u64::from(e.seed);
        let r = |k: u64| random(key.wrapping_add(k));
        let origin = center + size * (Vec3::new(r(1), r(2), r(3)) - Vec3::splat(0.5));
        let velocity = Vec3::from(e.velocity)
            + Vec3::from(e.spread) * (2. * Vec3::new(r(5), r(6), r(7)) - Vec3::ONE);
        // Integrate dv/dt = gravity - drag * v analytically for random access.
        let gravity = Vec3::from(e.gravity);
        let pos = if let Some(d) = &e.dynamics {
            center
                + super::physics::trajectory(
                    d,
                    origin - center,
                    velocity,
                    gravity,
                    e.drag,
                    e.radius * (0.45 + 0.9 * r(4)),
                    age,
                )
        } else if e.drag * age < 1e-5 {
            origin + age * (velocity + 0.5 * age * gravity)
        } else {
            let drag = f64::from(e.drag);
            let dt = -(-drag * f64::from(age)).exp_m1() / drag;
            origin + velocity * dt as f32 + gravity * ((f64::from(age) - dt) / drag) as f32
        };
        let radius = e.radius * (0.45 + 0.9 * r(4)) * (phase.min(1. - phase) * 8.).clamp(0., 1.);
        let corners = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|uv| Vertex {
            p: pos + camera * ((uv * 2. - Vec2::ONE) * radius).extend(0.),
            n: -camera.z_axis,
            uv,
        });
        for indices in [[0, 2, 1], [0, 3, 2]] {
            out.push(Triangle {
                object,
                vertices: indices.map(|i| corners[i]),
            });
        }
    }
}

pub(super) struct Mist {
    color: Vec3,
    density: f32,
    rays: f32,
    phase: f32,
}
impl Mist {
    pub fn new(f: &Fog, t: f64, offset: f64) -> Self {
        Self {
            color: linear(rgb(&f.color, t)),
            density: scalar(&f.density, t).clamp(0., 16.),
            rays: scalar(&f.rays, t).clamp(0., 16.),
            phase: ((t + offset) * 0.47) as f32,
        }
    }
    pub fn scatter(&self, color: Vec3, z: f32) -> Vec3 {
        let trans = (Vec3::new(1.65, 1.05, 0.82) * (-self.density * z)).exp();
        self.color + (color - self.color) * trans
    }
    pub fn background(&self, pixels: &mut [Vec4], w: u32, h: u32) {
        for (i, p) in pixels.iter_mut().enumerate() {
            let y = (i as u32 / w) as f32 / h as f32;
            let x = (i as u32 % w) as f32 / h as f32 + 0.38 * y;
            let shafts = if self.rays > 0. {
                let a = (x * 14. + self.phase + (x * 9. - self.phase).sin()).sin();
                let b = (x * 37. - self.phase).sin();
                (0.5 + 0.3 * a + 0.2 * b).powi(4) * (1. - y).powi(2) * self.rays
            } else {
                0.
            };
            let sky = self.color * (1.65 - 1.45 * y);
            *p = (p.truncate()
                + sky * (1. - p.w)
                + Vec3::new(0.48, 0.88, 1.) * shafts * (1. - 0.8 * p.w))
                .extend(1.);
        }
    }
}
