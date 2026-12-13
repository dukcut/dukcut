//! Lat-long HDR reflections and low-frequency cosine-weighted irradiance.
use dukcut_core::timeline::{EnvironmentMap, RadianceLevel};
use glam::{Mat3, Vec3};
use std::f32::consts::{PI, TAU};

pub(super) struct Panorama<'a> {
    pub background: bool,
    pub strength: f32,
    pub rotation: Mat3,
    pub map: &'a EnvironmentMap,
    pub diffuse: &'a [Vec3; 9],
}

fn basis(n: Vec3) -> [f32; 9] {
    let [x, y, z] = n.to_array();
    [
        1.,
        x,
        y,
        z,
        x * y,
        y * z,
        x * z,
        x * x - y * y,
        3. * z * z - 1.,
    ]
}

// Project the clamped cosine kernel through degree two. Normalizing by
// solid angle makes a uniform panorama return its original radiance.
pub(super) fn project(map: &EnvironmentMap) -> [Vec3; 9] {
    let level = map
        .levels
        .iter()
        .find(|l| l.width <= 128 && l.height <= 64)
        .unwrap();
    let mut sum = [Vec3::ZERO; 9];
    let mut weight = 0.;
    let (width, height) = (level.width.max(64), level.height.max(32));
    for y in 0..height {
        let v = (y as f32 + 0.5) / height as f32;
        let theta = PI * v;
        let (s, c) = theta.sin_cos();
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let phi = TAU * (u - 0.5);
            let n = Vec3::new(s * phi.sin(), -c, s * phi.cos());
            let color = sample(level, u, v) * s;
            weight += s;
            for (v, b) in sum.iter_mut().zip(basis(n)) {
                *v += color * b;
            }
        }
    }
    for (v, k) in sum
        .iter_mut()
        .zip([1., 2., 2., 2., 3.75, 3.75, 3.75, 0.9375, 0.3125])
    {
        *v *= k / weight;
    }
    sum
}
fn sample(level: &RadianceLevel, u: f32, v: f32) -> Vec3 {
    let (w, h) = (level.width, level.height);
    let x = u * w as f32 - 0.5;
    let y = (v * h as f32 - 0.5).clamp(0., (h - 1) as f32);
    let i = (x.floor() as i32).rem_euclid(w as i32) as usize;
    let row = |j: usize| {
        Vec3::from(level.rgb[j * w + i])
            .lerp(Vec3::from(level.rgb[j * w + (i + 1) % w]), x - x.floor())
    };
    row(y as usize).lerp(row((y as usize + 1).min(h - 1)), y.fract())
}

impl Panorama<'_> {
    pub fn radiance(&self, ray: Vec3, rough: f32) -> Vec3 {
        let d = self.rotation * ray;
        let u = 0.5 + d.x.atan2(d.z) / TAU;
        let v = 0.5 + d.y.clamp(-1., 1.).asin() / PI;
        let levels = &self.map.levels;
        let last = levels.len() - 1;
        let lod = rough * (last as f32);
        let i = lod as usize;
        let a = sample(&levels[i], u, v);
        if lod.fract() == 0. {
            return a * self.strength;
        }
        a.lerp(sample(&levels[(i + 1).min(last)], u, v), lod.fract()) * self.strength
    }
    pub fn irradiance(&self, n: Vec3) -> Vec3 {
        let sum: Vec3 = self
            .diffuse
            .iter()
            .zip(basis(self.rotation * n))
            .map(|(v, b)| *v * b)
            .sum();
        sum.max(Vec3::ZERO) * self.strength
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_radiance_survives_diffuse_projection_and_wraps_at_the_seam() {
        let map = EnvironmentMap {
            digest: 0,
            path: Default::default(),
            levels: vec![RadianceLevel {
                width: 1,
                height: 1,
                rgb: vec![[4., 2., 1.]],
            }],
        };
        let p = Panorama {
            map: &map,
            diffuse: &project(&map),
            background: true,
            strength: 0.5,
            rotation: Mat3::IDENTITY,
        };
        for n in [Vec3::X, Vec3::Y, -Vec3::Z] {
            assert!(p.irradiance(n).abs_diff_eq(Vec3::new(2., 1., 0.5), 0.005));
        }
        let level = RadianceLevel {
            width: 2,
            height: 1,
            rgb: vec![[4., 0., 0.], [0., 0., 2.]],
        };
        assert_eq!(sample(&level, 0., 0.5), Vec3::new(2., 0., 1.));
        assert_eq!(sample(&level, 1., 0.5), sample(&level, 0., 0.5));
    }
}
