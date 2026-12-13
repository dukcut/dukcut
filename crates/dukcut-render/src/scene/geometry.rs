//! Unit primitives use the same indexing, normals and UVs as imported meshes.
use dukcut_core::project::{Geometry, Mesh};
use glam::Vec3;
use std::sync::LazyLock;

pub(super) fn primitive(kind: Geometry) -> &'static Mesh {
    static SPHERE: LazyLock<Mesh> = LazyLock::new(|| sphere(48, 24));
    static PLANE: LazyLock<Mesh> = LazyLock::new(|| faces(false));
    static CUBE: LazyLock<Mesh> = LazyLock::new(|| faces(true));
    match kind {
        Geometry::Sphere => &SPHERE,
        Geometry::Box => &CUBE,
        Geometry::Plane => &PLANE,
        _ => unreachable!(),
    }
}

fn empty() -> Mesh {
    Mesh {
        vertices: vec![],
        triangles: vec![],
        normals: vec![],
        uv: vec![],
    }
}

fn faces(cube: bool) -> Mesh {
    let mut m = empty();
    for n in [-Vec3::Z, Vec3::Z, Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y] {
        let y = if n.y == 0. { Vec3::Y } else { Vec3::Z };
        let x = n.cross(y);
        let k = m.vertices.len() as u32;
        for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            let center = if cube { n * 0.5 } else { Vec3::ZERO };
            m.vertices
                .push((center + x * (u - 0.5) + y * (v - 0.5)).to_array());
            m.normals.push(n.to_array());
            m.uv.push([u, v]);
        }
        m.triangles.extend([[k, k + 2, k + 1], [k, k + 3, k + 2]]);
        if !cube {
            break;
        }
    }
    m
}
pub(super) fn sphere(cols: u32, rows: u32) -> Mesh {
    let mut m = empty();
    for j in 0..=rows {
        let v = j as f32 / rows as f32;
        let (y, r) = ((v - 0.5) * std::f32::consts::PI).sin_cos();
        for i in 0..=cols {
            let u = i as f32 / cols as f32;
            let (s, c) = ((u - 0.5) * std::f32::consts::TAU).sin_cos();
            let n = Vec3::new(r * s, y, -r * c);
            m.vertices.push((n * 0.5).to_array());
            m.normals.push(n.to_array());
            m.uv.push([u, v]);
            let a = j * (cols + 1) + i;
            let b = a + cols + 1;
            if i < cols && j < rows {
                if j > 0 {
                    m.triangles.push([a, b, a + 1]);
                }
                if j + 1 < rows {
                    m.triangles.push([b, b + 1, a + 1]);
                }
            }
        }
    }
    m
}

pub(super) struct Warp {
    twist: f32,
    amplitude: f32,
    frequency: f32,
    phase: f32,
}
impl Warp {
    pub fn new(d: &dukcut_core::project::Deform, t: f64) -> Self {
        Self {
            twist: super::scalar(&d.twist, t).to_radians(),
            amplitude: super::scalar(&d.amplitude, t),
            frequency: std::f32::consts::TAU * super::scalar(&d.frequency, t),
            phase: std::f32::consts::TAU * super::scalar(&d.phase, t),
        }
    }
    pub fn apply(&self, mut p: Vec3, mut n: Vec3) -> (Vec3, Vec3) {
        // Apply the inverse transpose of each deformation's Jacobian to
        // the normal. Zero normals still request a flat face in geometry().
        let (s, c) = (self.frequency * p.x + self.phase).sin_cos();
        p.z += self.amplitude * s;
        n.x -= n.z * self.amplitude * self.frequency * c;
        n.y -= self.twist * (p.z * n.x - p.x * n.z);
        let r = glam::Mat3::from_rotation_y(self.twist * p.y);
        (r * p, r * n)
    }
}
