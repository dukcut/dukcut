//! Lighting and shader graphs operate in linear RGB. Decode uniform inputs
//! once per frame. The HDR result stays unclipped until after bloom.
use super::{Surface, Triangle, rgb, scalar, shadow};
use dukcut_core::project::{Lighting, MAX_NODES, Material, ShaderNode};
use glam::{Vec2, Vec3, Vec4};
use rayon::prelude::*;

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
    air_steps: u8,
    scattering: f32,
    horizon: Vec3,
    density: f32,
    sun: f32,
}
struct Point {
    shadows: bool,
    position: Vec3,
    color: Vec3,
    inv_radius2: f32,
}
#[derive(Default)]
pub(super) struct Cache {
    diffuse: Option<[Vec3; 9]>,
    index: Option<super::trace::Index>,
    shadows: Option<shadow::Map>,
    probes: super::probes::Grid,
}

struct Indirect {
    glossy: Vec<Vec2>,
    tolerance: f32,
    spacing: f32,
    adaptive: f32,
    radius: f32,
    occlusion: f32,
    bounce: f32,
    reflections: f32,
    directions: Vec<Vec3>,
}

pub(super) struct Light<'a> {
    panorama: Option<super::environment::Panorama<'a>>,
    tree: Option<super::trace::Tree<'a>>,
    indirect: Option<Indirect>,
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
    shadows: Option<&'a shadow::Map>,
    probes: &'a super::probes::Grid,
}
fn offset(position: Vec3, n: Vec3) -> Vec3 {
    position + n * (position.abs().max_element().max(1.) * 2e-5)
}
impl<'a> Light<'a> {
    // Estimate outgoing radiance once at the secondary hit. Keep secondary
    // materials diffuse and never recurse into reflections or local shadows.
    fn radiance(&self, hit: &super::trace::Hit<'_>, position: Vec3, dir: Vec3) -> Vec3 {
        let tint = hit.surface.color;
        let Some(paint) = &hit.surface.material else {
            return tint * hit.color;
        };
        let n = hit.normal;
        let base = tint * paint.program(hit.uv, hit.color, (1. + n.dot(dir)).clamp(0., 1.).powi(5));
        let nl = n.dot(self.direction).max(0.);
        let visibility = self
            .shadows
            .as_ref()
            .map_or(1., |m| m.visibility(position, nl));
        let mut irradiance =
            Vec3::splat(self.ambient) + self.color * nl * visibility + self.irradiance(n);
        for p in &self.points {
            let delta = p.position - position;
            let u = delta.length_squared() * p.inv_radius2;
            if u < 1. {
                irradiance += p.color
                    * n.dot(delta.normalize_or_zero()).max(0.)
                    * ((1. - u).powi(2) / (1. + 25. * u));
            }
        }
        base * (irradiance * (1. - paint.factors(hit.uv).1) + Vec3::splat(paint.emission))
    }

    // The hit normal always faces the incoming ray. Follow the same
    // surface to its exit, allowing one internal reflection before stopping.
    fn transmit(
        &self,
        position: Vec3,
        n: Vec3,
        incident: Vec3,
        triangle: usize,
        ior: f32,
        tint: Vec3,
    ) -> Vec3 {
        let mut ray = incident.refract(n, ior.recip()).normalize_or_zero();
        let Some(tree) = &self.tree else {
            return self.environment(ray, 0.) * tint;
        };
        let object = tree.world[triangle].object;
        let mut origin = offset(position, -n);
        let mut length = 0.;
        let mut filter = tint.clamp(Vec3::ZERO, Vec3::ONE);
        for _ in 0..2 {
            let Some(hit) = tree.cast(origin, ray, f32::INFINITY, false) else {
                return self.environment(ray, 0.) * filter;
            };
            let point = origin + ray * hit.distance;
            if !std::ptr::eq(hit.surface, &tree.surfaces[object]) {
                return self.radiance(&hit, point, ray) * filter;
            }
            length += hit.distance;
            filter = tint.clamp(Vec3::ZERO, Vec3::ONE).powf(length);
            let out = ray.refract(hit.normal, ior);
            if out != Vec3::ZERO {
                let dir = out.normalize();
                let start = offset(point, -hit.normal);
                return filter
                    * tree.cast(start, dir, f32::INFINITY, false).map_or_else(
                        || self.environment(dir, 0.),
                        |next| self.radiance(&next, start + dir * next.distance, dir),
                    );
            }
            origin = offset(point, hit.normal);
            ray = ray.reflect(hit.normal);
        }
        Vec3::ZERO
    }

    fn indirect_light(
        &self,
        triangle: usize,
        position: Vec3,
        n: Vec3,
        reflected: Vec3,
        rough: f32,
    ) -> (f32, Vec3, Vec3) {
        let mut env = self.environment(reflected, rough);
        let origin = offset(position, n);
        let (Some(tree), Some(settings)) = (&self.tree, &self.indirect) else {
            return (1., Vec3::ZERO, env);
        };
        if settings.reflections > 0. && rough < 1. {
            let trace = |ray: Vec3| {
                let Some(hit) = tree.cast(origin, ray, settings.radius, false) else {
                    return env;
                };
                let light = self.radiance(&hit, origin + ray * hit.distance, ray);
                let fade = ((1. - hit.distance / settings.radius) * 5.).clamp(0., 1.);
                env.lerp(light, settings.reflections * (1. - rough * rough) * fade)
            };
            env = if settings.glossy.len() < 2 {
                trace(reflected)
            } else {
                let (u, v) = reflected.any_orthonormal_pair();
                let mut sum = Vec3::ZERO;
                let mut count = 0.;
                let mut low = Vec3::splat(f32::INFINITY);
                let mut high = Vec3::splat(f32::NEG_INFINITY);
                for d in &settings.glossy {
                    let ray = (reflected + (u * d.x + v * d.y) * rough.powi(2)).normalize();
                    if ray.dot(n) > 0. {
                        let color = trace(ray);
                        sum += color;
                        count += 1.;
                        if settings.tolerance > 0. {
                            low = low.min(color);
                            high = high.max(color);
                            if count >= 2. && (high - low).max_element() <= settings.tolerance {
                                break;
                            }
                        }
                    }
                }
                if count > 0. { sum / count } else { env }
            };
        }
        if settings.directions.is_empty() {
            return (1., Vec3::ZERO, env);
        }
        let integrate = |p: Vec3, n: Vec3| {
            let origin = offset(p, n);
            let (u, v) = n.any_orthonormal_pair();
            let mut sum = Vec4::ZERO;
            let mut m2 = Vec4::ZERO;
            let mut count = 0.;
            for sample in &settings.directions {
                let ray = u * sample.x + v * sample.y + n * sample.z;
                let mut value = Vec4::ZERO;
                if let Some(hit) = tree.cast(origin, ray, settings.radius, false) {
                    let weight = 1. - hit.distance / settings.radius;
                    if settings.bounce > 0. {
                        value = (self.radiance(&hit, origin + ray * hit.distance, ray) * weight)
                            .extend(weight);
                    } else {
                        value.w = weight;
                    }
                }
                let previous = sum;
                sum += value;
                count += 1.;
                // Welford variance for RGB and occlusion. The prefix is
                // deterministic, including when different workers fill a cell.
                if settings.adaptive > 0. && count > 1. {
                    m2 += (value - previous / (count - 1.)) * (value - sum / count);
                    if count >= 4.
                        && m2.max_element() <= settings.adaptive.powi(2) * count * (count - 1.)
                    {
                        break;
                    }
                }
            }
            sum / count
        };
        let result = if settings.spacing > 0. {
            self.probes.sample(
                triangle,
                &tree.world[triangle],
                settings.spacing,
                position,
                n,
                integrate,
            )
        } else {
            integrate(position, n)
        };
        (
            1. - result.w * settings.occlusion,
            result.truncate() * settings.bounce,
            env,
        )
    }

    pub fn has_sky(&self) -> bool {
        self.atmosphere.is_some() || self.panorama.as_ref().is_some_and(|p| p.background)
    }

    // The same world-space sky illuminates glossy surfaces and uncovered pixels.
    fn irradiance(&self, n: Vec3) -> Vec3 {
        self.panorama
            .as_ref()
            .map_or(Vec3::ZERO, |p| p.irradiance(n))
    }
    fn environment(&self, ray: Vec3, rough: f32) -> Vec3 {
        self.panorama
            .as_ref()
            .map_or_else(|| self.sky_color(ray, rough), |p| p.radiance(ray, rough))
    }
    fn sky_color(&self, ray: Vec3, rough: f32) -> Vec3 {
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

    // Integrate the visible directional light along the camera ray.
    // Equal transmission intervals concentrate steps near the viewer.
    fn scatter(&self, a: &Sky, ray: Vec3, loss: f32) -> Vec3 {
        if a.scattering == 0. || loss <= 0. || a.density <= 0. {
            return Vec3::ZERO;
        }
        let mut visibility = 1.;
        if let Some(map) = self.shadows {
            visibility = 0.;
            let steps = f32::from(a.air_steps);
            for j in 0..a.air_steps {
                let t = -(-(j as f32 + 0.5) * loss / steps).ln_1p() / a.density;
                visibility += map.air(self.eye + ray * t) / steps;
            }
        }
        let phase = 0.12 + 0.88 * ray.dot(self.direction).max(0.).powi(4);
        self.color * (a.scattering * phase * visibility * loss)
    }

    pub fn background(&self, ray: Vec3) -> Vec3 {
        let sky = self
            .panorama
            .as_ref()
            .filter(|p| p.background)
            .map_or_else(|| self.sky_color(ray, 0.), |p| p.radiance(ray, 0.));
        self.atmosphere
            .as_ref()
            .map_or(sky, |a| sky + self.scatter(a, ray, 1.))
    }

    pub fn haze(&self, color: Vec3, position: Vec3) -> Vec3 {
        let Some(a) = &self.atmosphere else {
            return color;
        };
        let delta = position - self.eye;
        let distance = delta.length();
        let transmission = (-distance * a.density).exp();
        let ray = delta / distance.max(1e-8);
        color.lerp(self.sky_color(ray, 0.), 1. - transmission)
            + self.scatter(a, ray, 1. - transmission)
    }

    pub fn new(
        source: &'a dukcut_core::timeline::SceneSource,
        t: f64,
        eye: Vec3,
        world: &'a [Triangle],
        surfaces: &'a [Surface<'a>],
        cache: &'a mut Cache,
    ) -> Self {
        let scene = &source.scene;
        let default = Lighting::default();
        let l = scene.lighting.as_ref().unwrap_or(&default);
        let direction = Vec3::from_array(l.direction.map(|x| x as f32)).normalize();
        let indirect = l
            .indirect
            .as_ref()
            .map(|i| {
                let bounce = scalar(&i.bounce, t).clamp(0., 4.);
                let occlusion = scalar(&i.occlusion, t).clamp(0., 1.);
                let reflections = scalar(&i.reflections, t).clamp(0., 1.);
                let samples = if bounce > 0. || occlusion > 0. {
                    i.samples
                } else {
                    0
                };
                // Fixed cosine-weighted spiral, independent of scheduling and time.
                let directions = (0..samples)
                    .map(|j| {
                        let r = if i.adaptive > 0. {
                            // Radical inverse gives short prefixes full radial coverage.
                            (j + 1).reverse_bits() as f32 / 256.
                        } else {
                            (j as f32 + 0.5) / samples as f32
                        };
                        (Vec2::from_angle(j as f32 * 2.3999631) * r.sqrt()).extend((1. - r).sqrt())
                    })
                    .collect();
                Indirect {
                    tolerance: i.reflection_tolerance as f32,
                    glossy: (0..i.reflection_samples)
                        .map(|j| {
                            // Compare the inner and outer cone before dropping rays.
                            let j = if i.reflection_tolerance > 0. {
                                if j.is_multiple_of(2) {
                                    j / 2
                                } else {
                                    i.reflection_samples - 1 - j / 2
                                }
                            } else {
                                j
                            };
                            let r = (j as f32 + 0.5) / i.reflection_samples as f32;
                            Vec2::from_angle(j as f32 * 2.3999631) * r.sqrt()
                        })
                        .collect(),
                    spacing: i.spacing as f32,
                    adaptive: i.adaptive as f32,
                    radius: i.radius as f32,
                    occlusion,
                    bounce,
                    reflections,
                    directions,
                }
            })
            .filter(|i| i.reflections > 0. || !i.directions.is_empty());
        let panorama = l
            .environment
            .as_ref()
            .zip(source.environment.as_deref())
            .map(|(e, map)| super::environment::Panorama {
                background: e.background,
                strength: scalar(&e.intensity, t).clamp(0., 64.),
                rotation: glam::Mat3::from_rotation_y(-scalar(&e.rotation, t).to_radians()),
                map,
                diffuse: cache
                    .diffuse
                    .get_or_insert_with(|| super::environment::project(map)),
            });
        let tree = (surfaces
            .iter()
            .any(|s| s.material.as_ref().is_some_and(|m| m.transmission > 0.))
            || indirect.is_some()
            || l.points.iter().any(|p| p.shadows))
        .then(|| super::trace::Tree::new(world, surfaces, &mut cache.index));
        if indirect
            .as_ref()
            .is_some_and(|i| i.spacing > 0. && !i.directions.is_empty())
        {
            // Only inputs used by secondary radiance belong here. Camera,
            // exposure and glossy terms are evaluated fresh at every pixel.
            let mut key = vec![
                rgb(&l.color, t),
                Vec3::new(
                    scalar(&l.intensity, t),
                    scalar(&l.ambient, t),
                    indirect.as_ref().unwrap().bounce,
                ),
            ];
            if let Some(env) = &panorama {
                key.push(env.rotation.x_axis);
                key.push(Vec3::splat(env.strength));
            }
            for p in &l.points {
                key.extend([
                    super::pair(&p.position, t).extend(scalar(&p.depth, t)),
                    rgb(&p.color, t),
                    Vec3::splat(scalar(&p.intensity, t)),
                ]);
            }
            for s in surfaces {
                key.push(s.color);
                if let Some(p) = &s.material {
                    key.push(Vec3::new(p.metal, p.emission, 0.));
                    key.extend(p.nodes.iter().map(|(_, v)| *v));
                }
            }
            cache.probes.prepare(key);
        }
        Self {
            panorama,
            probes: &cache.probes,
            tree,
            indirect,
            atmosphere: l.atmosphere.as_ref().map(|a| Sky {
                air_steps: if a.scattering_samples == 0 {
                    8
                } else {
                    a.scattering_samples
                },
                scattering: a.scattering as f32,
                horizon: linear(rgb(&a.horizon, t)),
                density: scalar(&a.density, t).clamp(0., 16.),
                sun: scalar(&a.sun, t).clamp(0., 16.),
            }),
            points: l
                .points
                .iter()
                .map(|p| Point {
                    shadows: p.shadows,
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
            shadows: l.shadows.then(|| {
                &*cache.shadows.get_or_insert_with(|| {
                    shadow::Map::new(direction, world, surfaces, l.shadow_softness as f32)
                })
            }),
        }
    }
}

pub(super) struct Paint<'a> {
    map: Option<&'a dukcut_core::timeline::Texture>,
    transmission: f32,
    ior: f32,
    coat: f32,
    coat_rough: f32,
    anisotropy: f32,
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
            transmission: scalar(&m.transmission, t).clamp(0., 1.),
            ior: m.ior as f32,
            coat: scalar(&m.clearcoat, t).clamp(0., 1.),
            coat_rough: (m.clearcoat_roughness as f32).max(0.05),
            anisotropy: m.anisotropy as f32,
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
        surface: (Vec3, usize, &[super::Vertex; 3]),
    ) -> Vec3 {
        let (tint, triangle, vertices) = surface;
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
        let dielectric = if self.ior == 1.5 {
            0.04
        } else {
            ((self.ior - 1.) / (self.ior + 1.)).powi(2)
        };
        let f0 = Vec3::splat(dielectric).lerp(base, metal);
        let diffuse = base * (1. - metal) * (1. - self.transmission);
        let frame = (self.anisotropy != 0.).then(|| {
            super::tangent_frame(n, *vertices).unwrap_or_else(|| n.any_orthonormal_pair())
        });
        let illuminate = |direction: Vec3, radiance: Vec3, nl: f32| {
            let half = (view + direction).normalize_or_zero();
            let nh = n.dot(half).clamp(0., 1.);
            let vh = view.dot(half).clamp(0., 1.);
            let f = f0 + (Vec3::ONE - f0) * (1. - vh).powi(5);
            // GGX with Schlick visibility and a Lambert diffuse term.
            let a2 = rough.powi(4);
            let distribution = |a2: f32| {
                a2 / (std::f32::consts::PI * (nh * nh * (a2 - 1.) + 1.).powi(2)).max(1e-8)
            };
            let d = if let Some((t, b)) = frame {
                let aspect = (1. - 0.9 * self.anisotropy.abs()).sqrt();
                let scale = if self.anisotropy > 0. {
                    aspect
                } else {
                    1. / aspect
                };
                let q =
                    ((half.dot(t) * scale).powi(2) + (half.dot(b) / scale).powi(2)) / a2 + nh * nh;
                1. / (std::f32::consts::PI * a2 * q * q).max(1e-8)
            } else {
                distribution(a2)
            };
            let k = (rough + 1.).powi(2) / 8.;
            let g = |cos: f32| cos / (cos * (1. - k) + k);
            let spec = f * (d * g(nv) * g(nl) / (4. * nl * nv).max(1e-5));
            let mut lobes = (Vec3::ONE - f) * diffuse + spec;
            if self.coat > 0. {
                let coat_f = self.coat * (0.04 + 0.96 * (1. - vh).powi(5));
                let coat_k = (self.coat_rough + 1.).powi(2) / 8.;
                let vis = |c: f32| c / (c * (1. - coat_k) + coat_k);
                lobes = lobes * (1. - coat_f)
                    + Vec3::splat(
                        coat_f * distribution(self.coat_rough.powi(4)) * vis(nv) * vis(nl)
                            / (4. * nl * nv).max(1e-5),
                    );
            }
            lobes * radiance * nl
        };
        let shadow = l
            .shadows
            .as_ref()
            .map_or(1., |map| map.visibility(position, nl));
        let mut direct = illuminate(l.direction, l.color, nl) * shadow;
        let origin = offset(position, n);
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
                if point.shadows
                    && let Some(tree) = &l.tree
                {
                    let ray = point.position - origin;
                    if tree
                        .cast(origin, ray.normalize_or_zero(), ray.length(), true)
                        .is_some()
                    {
                        continue;
                    }
                }
                // Bounded inverse-square falloff with a smooth cutoff at the radius.
                let attenuation = (1. - u).powi(2) / (1. + 25. * u);
                direct += illuminate(direction, point.color * attenuation, cosine);
            }
        }
        let reflected = 2. * nv * n - view;
        let (ao, fill, env) = l.indirect_light(triangle, position, n, reflected, rough);
        let reflectance = f0 + (Vec3::ONE - f0) * fresnel;
        let mut ambient = diffuse * ((Vec3::splat(l.ambient) + l.irradiance(n)) * ao + fill)
            + env * reflectance * (1. - 0.7 * rough) * ao;
        if self.transmission > 0. && metal < 1. {
            let transmitted = l.transmit(position, n, -view, triangle, self.ior, base);
            ambient += transmitted * (Vec3::ONE - reflectance) * (self.transmission * (1. - metal));
        }
        if self.coat > 0. {
            ambient = ambient.lerp(
                l.environment(reflected, self.coat_rough),
                self.coat * (0.04 + 0.96 * fresnel),
            );
        }
        direct + ambient + base * self.emission + self.rim * fresnel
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
        .par_iter()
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
    pixels.par_iter_mut().zip(bright).for_each(|(pixel, glow)| {
        let added = glow.max(Vec3::ZERO) * strength;
        let coverage = added.max_element().min(1.);
        *pixel += added.extend((1. - pixel.w) * coverage);
    });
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
