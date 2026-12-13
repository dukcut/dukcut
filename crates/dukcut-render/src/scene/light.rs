//! Lighting and shader graphs operate in linear RGB. Decode uniform inputs
//! once per frame. The HDR result stays unclipped until after bloom.
use super::{Surface, Triangle, rgb, scalar, shadow};
use dukcut_core::project::{Lighting, MAX_NODES, Material, Scene, ShaderNode};
use glam::{Vec2, Vec3, Vec4};

pub(super) fn linear(v: Vec3) -> Vec3 {
    v.map(|x| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    })
}
pub(super) fn srgb(v: Vec3) -> Vec3 {
    v.clamp(Vec3::ZERO, Vec3::ONE).map(|x| {
        if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        }
    })
}

struct Sky {
    horizon: Vec3,
    density: f32,
    sun: f32,
}
struct Point {
    position: Vec3,
    color: Vec3,
    inv_radius2: f32,
}
pub(super) struct Light {
    atmosphere: Option<Sky>,
    points: Vec<Point>,
    pub fog: Option<super::ocean::Mist>,
    eye: Vec3,
    direction: Vec3,
    color: Vec3,
    ambient: f32,
    sky: Vec3,
    ground: Vec3,
    pub bloom: f32,
    shadows: Option<shadow::Map>,
}
impl Light {
    pub fn has_sky(&self) -> bool {
        self.atmosphere.is_some()
    }

    // The same world-space sky illuminates glossy surfaces and uncovered pixels.
    pub fn sky_color(&self, ray: Vec3, rough: f32) -> Vec3 {
        let Some(a) = &self.atmosphere else {
            return self.ground.lerp(self.sky, 0.5 - 0.5 * ray.y * (1. - rough));
        };
        let pole = if ray.y < 0. { self.sky } else { self.ground };
        let sky = a.horizon.lerp(pole, 1. - (-4. * ray.y.abs()).exp());
        let angle = (1. - ray.dot(self.direction)).max(0.);
        let width = 0.00012 + rough.powi(4) * 0.12;
        let disc = (-angle / width).exp() * (0.00012 / width);
        let halo = 0.07 / (1. + angle * 70.);
        sky + self.color * a.sun * (disc + halo)
    }

    pub fn haze(&self, color: Vec3, position: Vec3) -> Vec3 {
        let Some(a) = &self.atmosphere else {
            return color;
        };
        let delta = position - self.eye;
        let distance = delta.length();
        let transmission = (-distance * a.density).exp();
        color.lerp(
            self.sky_color(delta / distance.max(1e-8), 0.),
            1. - transmission,
        )
    }

    pub fn new(
        scene: &Scene,
        t: f64,
        eye: Vec3,
        world: &[Triangle],
        surfaces: &[Surface<'_>],
    ) -> Self {
        let default = Lighting::default();
        let l = scene.lighting.as_ref().unwrap_or(&default);
        let direction = Vec3::from_array(l.direction.map(|x| x as f32)).normalize();
        Self {
            atmosphere: l.atmosphere.as_ref().map(|a| Sky {
                horizon: linear(rgb(&a.horizon, t)),
                density: scalar(&a.density, t).clamp(0., 16.),
                sun: scalar(&a.sun, t).clamp(0., 16.),
            }),
            points: l
                .points
                .iter()
                .map(|p| Point {
                    position: super::pair(&p.position, t).extend(scalar(&p.depth, t)),
                    color: linear(rgb(&p.color, t)) * scalar(&p.intensity, t).clamp(0., 256.),
                    inv_radius2: 1. / (p.radius as f32).powi(2),
                })
                .collect(),
            fog: scene
                .fog
                .as_ref()
                .map(|f| super::ocean::Mist::new(f, t, scene.time_offset)),
            eye,
            color: linear(rgb(&l.color, t)) * scalar(&l.intensity, t).clamp(0., 16.),
            direction,
            ambient: scalar(&l.ambient, t).clamp(0., 16.),
            sky: linear(rgb(&l.sky, t)),
            ground: linear(rgb(&l.ground, t)),
            bloom: scalar(&l.bloom, t).clamp(0., 16.),
            shadows: l
                .shadows
                .then(|| shadow::Map::new(direction, world, surfaces)),
        }
    }
}

pub(super) struct Paint<'a> {
    map: Option<&'a dukcut_core::timeline::Texture>,
    rough: f32,
    metal: f32,
    emission: f32,
    rim: Vec3,
    nodes: Vec<(&'a ShaderNode, Vec3)>,
}
impl<'a> Paint<'a> {
    pub fn new(
        m: &'a Material,
        t: f64,
        offset: f64,
        map: Option<&'a dukcut_core::timeline::Texture>,
    ) -> Self {
        let nodes = m
            .shader
            .iter()
            .map(|node| {
                let constant = match node {
                    ShaderNode::Color { color } => linear(rgb(color, t)),
                    ShaderNode::Value { value } => Vec3::splat(scalar(value, t)),
                    ShaderNode::Time => Vec3::splat((t + offset) as f32),
                    _ => Vec3::ZERO,
                };
                (node, constant)
            })
            .collect();
        Self {
            map,
            rough: scalar(&m.roughness, t).clamp(0., 1.),
            metal: scalar(&m.metallic, t).clamp(0., 1.),
            emission: scalar(&m.emission, t).clamp(0., 16.),
            rim: linear(rgb(&m.rim_color, t)) * scalar(&m.rim, t).clamp(0., 16.),
            nodes,
        }
    }

    fn program(&self, uv: Vec2, texture: Vec3, fresnel: f32) -> Vec3 {
        if self.nodes.is_empty() {
            return texture;
        }
        let mut slots = [Vec3::ZERO; MAX_NODES];
        for (index, &(node, k)) in self.nodes.iter().enumerate() {
            let value = match *node {
                ShaderNode::Uv => uv.extend(0.),
                ShaderNode::Texture => texture,
                ShaderNode::Fresnel => Vec3::splat(fresnel),
                ShaderNode::Value { .. } | ShaderNode::Color { .. } | ShaderNode::Time => k,
                ShaderNode::Sin { input } => slots[input].map(f32::sin),
                ShaderNode::Noise { input } => Vec3::splat(noise(slots[input])),
                ShaderNode::Add { a, b } => slots[a] + slots[b],
                ShaderNode::Multiply { a, b } => slots[a] * slots[b],
                ShaderNode::Mix { a, b, amount } => {
                    slots[a].lerp(slots[b], slots[amount].x.clamp(0., 1.))
                }
            };
            slots[index] = value.clamp(Vec3::splat(-1e5), Vec3::splat(1e5));
        }
        slots[self.nodes.len() - 1].max(Vec3::ZERO)
    }

    fn factors(&self, uv: Vec2) -> (f32, f32) {
        // glTF packs linear data in G and B, independent of RGB color encoding.
        let factors = self
            .map
            .map_or(Vec4::ONE, |tex| super::bilinear(tex, uv, |p| p));
        let rough = (self.rough * factors.y).max(0.05);
        let metal = self.metal * factors.z;
        (rough, metal)
    }

    pub fn shade(
        &self,
        l: &Light,
        position: Vec3,
        normal: Vec3,
        uv: Vec2,
        tex: Vec3,
        tint: Vec3,
    ) -> Vec3 {
        let (rough, metal) = self.factors(uv);
        let view = (l.eye - position).normalize_or_zero();
        let n = if normal.dot(view) < 0. {
            -normal
        } else {
            normal
        };
        let nv = n.dot(view).clamp(0., 1.);
        let nl = n.dot(l.direction).max(0.);
        let fresnel = (1. - nv).powi(5);
        let base = tint * self.program(uv, tex, fresnel);
        let f0 = Vec3::splat(0.04).lerp(base, metal);
        let diffuse = base * (1. - metal);
        let illuminate = |direction: Vec3, radiance: Vec3, nl: f32| {
            let half = (view + direction).normalize_or_zero();
            let nh = n.dot(half).clamp(0., 1.);
            let vh = view.dot(half).clamp(0., 1.);
            let f = f0 + (Vec3::ONE - f0) * (1. - vh).powi(5);
            // GGX with Schlick visibility and a Lambert diffuse term.
            let a2 = rough.powi(4);
            let d = a2 / (std::f32::consts::PI * (nh * nh * (a2 - 1.) + 1.).powi(2)).max(1e-8);
            let k = (rough + 1.).powi(2) / 8.;
            let g = |cos: f32| cos / (cos * (1. - k) + k);
            let spec = f * (d * g(nv) * g(nl) / (4. * nl * nv).max(1e-5));
            ((Vec3::ONE - f) * diffuse + spec) * radiance * nl
        };
        let shadow = l
            .shadows
            .as_ref()
            .map_or(1., |map| map.visibility(position, nl));
        let mut direct = illuminate(l.direction, l.color, nl) * shadow;
        for point in &l.points {
            let offset = point.position - position;
            let d2 = offset.length_squared();
            let u = d2 * point.inv_radius2;
            if u >= 1. || d2 <= 1e-16 {
                continue;
            }
            let direction = offset / d2.sqrt();
            let cosine = n.dot(direction);
            if cosine > 0. {
                // Bounded inverse-square falloff with a smooth cutoff at the radius.
                let attenuation = (1. - u).powi(2) / (1. + 25. * u);
                direct += illuminate(direction, point.color * attenuation, cosine);
            }
        }
        let reflected = 2. * nv * n - view;
        let env = l.sky_color(reflected, rough);
        direct
            + diffuse * l.ambient
            + env * (f0 + (Vec3::ONE - f0) * fresnel) * (1. - 0.7 * rough)
            + base * self.emission
            + self.rim * fresnel
    }
}

// Smooth, deterministic lattice noise. The third component can carry time.
fn noise(p: Vec3) -> f32 {
    let base = p.floor().as_ivec3();
    let q = p - p.floor();
    let s = q * q * (Vec3::splat(3.) - 2. * q);
    let mut sum = 0.;
    for i in 0..8 {
        let b = glam::IVec3::new(i & 1, (i >> 1) & 1, i >> 2);
        let [x, y, z] = (base + b).as_uvec3().to_array();
        let mut hash =
            x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663) ^ z.wrapping_mul(83492791);
        hash = (hash ^ (hash >> 16)).wrapping_mul(0x7feb352d);
        let weight = Vec3::ONE - (s - b.as_vec3()).abs();
        sum += weight.x * weight.y * weight.z * (hash as f32 / u32::MAX as f32);
    }
    sum
}

/// Compress highlights with a continuous slope at the knee. Scale all
/// channels together to preserve the hue of bright saturated emitters.
pub(super) fn rolloff(rgb: Vec3, strength: f32) -> Vec3 {
    let peak = rgb.max_element();
    let knee = 1. - strength;
    if strength <= 0. || peak <= knee {
        return rgb;
    }
    let mapped = knee - strength * ((knee - peak) / strength).exp_m1();
    rgb * (mapped / peak)
}

/// Two separable box passes over the premultiplied excess above threshold.
pub(super) fn glow(pixels: &mut [Vec4], w: usize, strength: f32, threshold: f32) {
    if strength <= 0. {
        return;
    }
    let h = pixels.len() / w;
    let radius = (h / 40).max(1);
    let mut bright: Vec<Vec3> = pixels
        .iter()
        .map(|p| {
            let rgb = p.truncate();
            rgb * ((rgb.max_element() - threshold * p.w).max(0.) / rgb.max_element().max(1e-6))
        })
        .collect();
    let mut tmp = vec![Vec3::ZERO; pixels.len()];
    for _ in 0..2 {
        for (count, len, step, stride) in [(h, w, 1, w), (w, h, w, 1)] {
            for j in 0..count {
                let at = |i: usize| j * stride + i * step;
                let mut sum = Vec3::ZERO;
                for i in 0..len + radius {
                    if i < len {
                        sum += bright[at(i)];
                    }
                    if i > radius * 2 {
                        sum -= bright[at(i - 2 * radius - 1)];
                    }
                    if i >= radius {
                        tmp[at(i - radius)] = sum / (2 * radius + 1) as f32;
                    }
                }
            }
            std::mem::swap(&mut bright, &mut tmp);
        }
    }
    for (pixel, glow) in pixels.iter_mut().zip(bright) {
        let added = glow.max(Vec3::ZERO) * strength;
        let coverage = added.max_element().min(1.);
        *pixel += added.extend((1. - pixel.w) * coverage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlights_preserve_hue_and_leave_shadows_alone() {
        let c = Vec3::new(3., 1.5, 0.75);
        assert_eq!(rolloff(c, 0.), c);
        assert_eq!(rolloff(c / 10., 0.5), c / 10.);
        let mapped = rolloff(c, 0.5);
        assert!(mapped.x > 0.9 && mapped.x < 1.);
        assert_eq!(mapped.x, mapped.y * 2.);
    }
    #[test]
    fn transfer_round_trips_the_ramp_and_clips_only_for_output() {
        for level in 0..=255 {
            let encoded = Vec3::splat(level as f32 / 255.);
            assert!(srgb(linear(encoded)).abs_diff_eq(encoded, 1e-5));
        }
        assert!(srgb(Vec3::splat(5.)).abs_diff_eq(Vec3::ONE, 1e-5));
    }
    #[test]
    fn packed_pbr_map_uses_linear_green_and_blue_even_with_zero_alpha() {
        let map = dukcut_core::timeline::Texture {
            width: 2,
            height: 1,
            rgba: vec![[255, 0, 255, 0], [0, 255, 0, 255]],
        };
        let material = Material {
            metallic: dukcut_core::project::Animated::Fixed(0.8),
            ..Default::default()
        };
        let paint = Paint::new(&material, 0., 0., Some(&map));
        assert_eq!(paint.factors(Vec2::new(0.25, 0.)), (0.125, 0.6));
        assert_eq!(paint.factors(Vec2::ZERO), (0.05, 0.8));
    }
    #[test]
    fn fresnel_and_noise_depend_on_their_inputs() {
        let material = Material {
            shader: vec![ShaderNode::Fresnel],
            ..Default::default()
        };
        let p = Paint::new(&material, 1., 0., None);
        assert_eq!(p.program(Vec2::ZERO, Vec3::ZERO, 0.75), Vec3::splat(0.75));
        assert_ne!(noise(Vec3::X), noise(Vec3::Y));
        assert_eq!(noise(Vec3::Y), noise(Vec3::Y));
    }
}
